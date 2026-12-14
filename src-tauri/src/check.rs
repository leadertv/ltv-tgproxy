use crate::proxy::{address, Proxy};
use ferogram_connect::{
    faketls_read_exact, send_frame, Connection, FrameKind, Socks5Config, TransportKind,
};
use ring::rand::{SecureRandom, SystemRandom};
use serde::Serialize;
use std::{
    net::{IpAddr, SocketAddr},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{io::AsyncReadExt, net::TcpStream, time::timeout};

fn country(ip: IpAddr) -> String {
    let IpAddr::V4(v) = ip else {
        return String::new();
    };
    let db = include_bytes!("../countries.bin").as_slice();
    let (mut lo, mut hi) = (0, db.len() / 6);
    while lo + 1 < hi {
        let i = (hi + lo) / 2;
        if db[i * 6..i * 6 + 4] <= v.octets()[..] {
            lo = i
        } else {
            hi = i
        }
    }
    String::from_utf8_lossy(&db[lo * 6 + 4..lo * 6 + 6]).into_owned()
}

async fn read_bytes(stream: &mut TcpStream, frame: &FrameKind, buf: &mut [u8]) -> Option<()> {
    match frame {
        FrameKind::FakeTls {
            cipher,
            decoded_pending,
            ..
        } => faketls_read_exact(stream, cipher, decoded_pending, buf)
            .await
            .ok()?,
        FrameKind::Obfuscated { cipher } | FrameKind::PaddedIntermediate { cipher } => {
            stream.read_exact(buf).await.ok()?;
            cipher.lock().await.decrypt(buf);
        }
        FrameKind::Abridged => {
            stream.read_exact(buf).await.ok()?;
        }
        _ => return None,
    }
    Some(())
}

// A single pre-authorization MTProto round trip. No account or permanent key.
async fn handshake(p: &Proxy, addr: SocketAddr) -> Option<()> {
    let endpoint = addr.to_string();
    let (dest, transport, socks) = match p.secret.as_slice() {
        [] => {
            let s = if p.user.is_empty() && p.pass.is_empty() {
                Socks5Config::new(endpoint)
            } else {
                Socks5Config::with_auth(endpoint, &p.user, &p.pass)
            };
            (
                "149.154.167.51:443".to_string(),
                TransportKind::Abridged,
                Some(s),
            )
        }
        raw if raw.len() == 16 => (
            endpoint,
            TransportKind::Obfuscated {
                secret: Some(raw.try_into().ok()?),
            },
            None,
        ),
        [0xdd, key @ ..] => (
            endpoint,
            TransportKind::PaddedIntermediate {
                secret: Some(key.try_into().ok()?),
            },
            None,
        ),
        [0xee, tail @ ..] if tail.len() > 16 => (
            endpoint,
            TransportKind::FakeTls {
                secret: tail[..16].try_into().ok()?,
                domain: std::str::from_utf8(&tail[16..]).ok()?.into(),
            },
            None,
        ),
        _ => return None,
    };
    let (mut socket, frame) =
        Connection::open_stream_pub(&dest, 2, &transport, socks.as_ref(), None)
            .await
            .ok()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    let id = (now.as_secs() << 32) | ((now.subsec_nanos() as u64) << 2);
    let mut msg = [0u8; 40];
    msg[8..16].copy_from_slice(&id.to_le_bytes());
    msg[16..20].copy_from_slice(&20u32.to_le_bytes());
    msg[20..24].copy_from_slice(&0xbe7e8ef1u32.to_le_bytes());
    SystemRandom::new().fill(&mut msg[24..]).ok()?;
    send_frame(&mut socket, &msg, &frame).await.ok()?;
    let mut header = [0; 4];
    let len = if matches!(frame, FrameKind::Obfuscated { .. } | FrameKind::Abridged) {
        read_bytes(&mut socket, &frame, &mut header[..1]).await?;
        if header[0] == 127 {
            read_bytes(&mut socket, &frame, &mut header[..3]).await?
        }
        (u32::from_le_bytes(header) as usize) * 4
    } else {
        read_bytes(&mut socket, &frame, &mut header).await?;
        u32::from_le_bytes(header) as usize
    };
    if !(76..=2048).contains(&len) {
        return None;
    }
    let mut data = vec![0; len];
    read_bytes(&mut socket, &frame, &mut data).await?;
    valid_reply(&data, &msg[24..]).then_some(())
}

fn valid_reply(data: &[u8], nonce: &[u8]) -> bool {
    if data.len() < 76
        || data[..8] != [0; 8]
        || data[20..24] != 0x05162463u32.to_le_bytes()
        || data[24..40] != *nonce
    {
        return false;
    }
    let body = u32::from_le_bytes(data[16..20].try_into().unwrap()) as usize;
    if body < 56
        || body > data.len() - 20
        || data.len() - 20 - body > 15
        || data[56] != 8
        || data[68..72] != 0x1cb5c415u32.to_le_bytes()
    {
        return false;
    }
    let count = u32::from_le_bytes(data[72..76].try_into().unwrap()) as usize;
    (1..=64).contains(&count) && body == 56 + 8 * count
}

#[derive(Clone, Serialize, Debug)]
pub struct ResultRow {
    pub link: String,
    pub ms: Option<u32>,
    pub country: String,
}

pub async fn probe(p: Proxy, seconds: u64, retries: u8) -> ResultRow {
    let mut result = ResultRow {
        link: p.link.clone(),
        ms: None,
        country: String::new(),
    };
    let limit = Duration::from_secs(seconds.clamp(2, 12));
    let Ok(Ok(addr)) = timeout(limit, address(&p.host, p.port)).await else {
        return result;
    };
    result.country = country(addr.ip());
    for _ in 0..=retries.min(2) {
        let start = Instant::now();
        if matches!(timeout(limit, handshake(&p, addr)).await, Ok(Some(()))) {
            result.ms = Some(start.elapsed().as_millis().max(1) as u32);
            break;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_false_positive() {
        let mut reply = [0; 84];
        reply[16] = 64;
        reply[20..24].copy_from_slice(&0x05162463u32.to_le_bytes());
        reply[56] = 8;
        reply[68..72].copy_from_slice(&0x1cb5c415u32.to_le_bytes());
        reply[72] = 1;
        assert!(valid_reply(&reply, &[0; 16]));
        assert!(!valid_reply(&reply, &[1; 16]));
        assert!(!valid_reply(&reply[..81], &[0; 16]));
        assert!(!valid_reply(b"HTTP/1.1 200 OK", &[0; 16]));
    }
    #[tokio::test]
    #[ignore = "Contacts public providers and a small sample of published Telegram proxies"]
    async fn online() {
        use futures_util::{stream, StreamExt};
        let sources = include_str!("../../src/sources.json");
        let urls: Vec<serde_json::Value> = serde_json::from_str(sources).unwrap();
        let mut results = stream::iter(urls)
            .map(|src| async move {
                let list = crate::proxy::source(src["url"].as_str().unwrap().into()).await;
                println!("{} {:?}", src["name"], list.as_ref().map(Vec::len));
                list.unwrap_or_default()
            })
            .buffer_unordered(4);
        let mut samples = vec![];
        while let Some(list) = results.next().await {
            samples.extend(list.into_iter().take(6));
        }
        let mut checked = stream::iter(samples)
            .map(|p| probe(p, 6, 0))
            .buffer_unordered(4);
        let mut count = 0;
        while let Some(r) = checked.next().await {
            if let Some(ms) = r.ms {
                println!("{} {ms} ms", r.country);
                count += 1
            }
        }
        assert!(count > 0);
    }
}

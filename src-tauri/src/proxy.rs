use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    net::{IpAddr, SocketAddr},
    sync::LazyLock,
    time::Duration,
};
use url::Url;

const LIMIT: usize = 4 * 1024 * 1024;
static LINKS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?i)\b(?:tg://|(?:https?://)?(?:t\.me|telegram\.me|telegram\.dog)/)(?:proxy|socks)\?[^\s<>"'\\#|]+"#
).unwrap()
});

#[derive(Clone, Debug, Serialize)]
pub struct Proxy {
    pub host: String,
    pub port: u16,
    pub kind: &'static str,
    pub link: String,
    #[serde(skip)]
    pub secret: Vec<u8>,
    #[serde(skip)]
    pub user: String,
    #[serde(skip)]
    pub pass: String,
}

pub fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let [a, b, c, _] = v.octets();
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_documentation()
                || a == 0
                || a >= 224
                || matches!(
                    (a, b, c),
                    (100, 64..=127, _) | (192, 0, 0) | (192, 88, 99) | (198, 18..=19, _)
                ))
        }
        IpAddr::V6(v) => {
            let s = v.segments();
            (0x2000..=0x3fff).contains(&s[0])
                && s[0] != 0x2002
                && !(s[0] == 0x2001 && (s[1] < 0x200 || s[1] == 0xdb8))
                && s[0] != 0x3fff
        }
    }
}

fn host_name(s: &str) -> Option<String> {
    let s = s.trim_end_matches('.').to_ascii_lowercase();
    let raw = s
        .strip_prefix('[')
        .and_then(|v| v.strip_suffix(']'))
        .unwrap_or(&s);
    if let Ok(ip) = raw.parse::<IpAddr>() {
        return public_ip(ip).then(|| ip.to_string());
    }
    if s.len() > 253
        || !s.contains('.')
        || !s.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
    {
        return None;
    }
    if !s
        .rsplit('.')
        .next()?
        .bytes()
        .any(|c| c.is_ascii_alphabetic())
        || [
            ".lan",
            ".local",
            ".internal",
            ".localhost",
            ".home",
            ".arpa",
            ".localdomain",
        ]
        .iter()
        .any(|f| s.ends_with(f))
    {
        return None;
    }
    match url::Host::parse(&s).ok()? {
        url::Host::Domain(d) if d == s => Some(d),
        _ => None,
    }
}

pub async fn address(host: &str, port: u16) -> Result<SocketAddr, String> {
    let name = host_name(host).ok_or("Недопустимый адрес")?;
    let addresses = tokio::net::lookup_host((name.as_str(), port))
        .await
        .map_err(|_| "Ошибка DNS")?;
    addresses
        .filter(|a| public_ip(a.ip()))
        .min_by_key(SocketAddr::is_ipv6)
        .ok_or("Нет публичного IP".into())
}

fn key(s: &str) -> Option<Vec<u8>> {
    if s.len() > 544 {
        return None;
    }
    let bytes = hex::decode(s).ok().or_else(|| {
        URL_SAFE_NO_PAD
            .decode(
                s.trim_end_matches('=')
                    .replace([' ', '+'], "-")
                    .replace('/', "_"),
            )
            .ok()
    })?;
    match bytes.as_slice() {
        [0xee, ..] if bytes.len() > 17 => {
            host_name(std::str::from_utf8(&bytes[17..]).ok()?)?;
        }
        [0xdd, ..] if bytes.len() == 17 => (),
        _ if bytes.len() == 16 => (),
        _ => return None,
    }
    Some(bytes)
}

impl Proxy {
    fn new(host: &str, port: &str, secret: Option<&str>, user: &str, pass: &str) -> Option<Self> {
        let host = host_name(host)?;
        let port = port.parse::<u16>().ok().filter(|n| *n > 0)?;
        if user.len() > 255
            || pass.len() > 255
            || user.chars().chain(pass.chars()).any(char::is_control)
        {
            return None;
        }
        let (kind, scheme, secret) = if let Some(s) = secret {
            ("MTProto", "proxy", key(s)?)
        } else {
            ("SOCKS5", "socks", vec![])
        };
        let mut u = Url::parse(&format!("https://t.me/{scheme}")).ok()?;
        u.query_pairs_mut()
            .append_pair("server", &host)
            .append_pair("port", &port.to_string());
        if !secret.is_empty() {
            u.query_pairs_mut()
                .append_pair("secret", &hex::encode(&secret));
        } else if !user.is_empty() || !pass.is_empty() {
            u.query_pairs_mut()
                .append_pair("user", user)
                .append_pair("pass", pass);
        }
        Some(Self {
            host,
            port,
            kind,
            link: u.to_string(),
            secret,
            user: user.into(),
            pass: pass.into(),
        })
    }
    pub fn parse(s: &str) -> Option<Self> {
        if s.len() > 2400 {
            return None;
        }
        let (prefix, args) = s.split_once('?')?;
        // A final dot can be part of a SOCKS password, including a canonical
        // link saved in the profile. Do not silently change credentials.
        let args = if args.rsplit('&').next()?.starts_with("pass=") {
            args
        } else {
            args.trim_end_matches(['.', ',', ';', ')', ']'])
        };
        let normalized = prefix.to_ascii_lowercase();
        let scheme = normalized
            .trim_start_matches("https://")
            .trim_start_matches("http://");
        let (site, typ) = scheme.rsplit_once('/')?;
        if !matches!(site, "tg:/" | "t.me" | "telegram.me" | "telegram.dog") {
            return None;
        }
        let mut p = HashMap::new();
        for (k, v) in url::form_urlencoded::parse(args.as_bytes()) {
            if p.insert(k, v).is_some() {
                return None;
            }
        }
        let secret = match typ {
            "proxy" => Some(p.get("secret")?.as_ref()),
            "socks" => None,
            _ => return None,
        };
        Self::new(
            p.get("server")?,
            p.get("port")?,
            secret,
            p.get("user").map_or("", |s| s.as_ref()),
            p.get("pass").map_or("", |s| s.as_ref()),
        )
    }
}

fn extract_json(value: &Value, put: &mut impl FnMut(Proxy)) {
    match value {
        Value::Array(a) => a.iter().for_each(|v| extract_json(v, put)),
        Value::Object(o) => {
            let get = |key: &str| o.get(key).and_then(Value::as_str);
            if let (Some(host), Some(port)) =
                (get("server").or(get("host")).or(get("ip")), o.get("port"))
            {
                let secret = get("secret");
                if secret.is_some() || get("type").is_some_and(|s| s.eq_ignore_ascii_case("socks5"))
                {
                    if let Some(p) = Proxy::new(
                        host,
                        &get("port")
                            .map(String::from)
                            .unwrap_or_else(|| port.to_string()),
                        secret,
                        get("user").unwrap_or(""),
                        get("pass").unwrap_or(""),
                    ) {
                        put(p)
                    }
                }
            }
            o.values().for_each(|v| extract_json(v, put))
        }
        Value::String(s) => extract_links(s, put),
        _ => (),
    }
}
fn extract_links(text: &str, put: &mut impl FnMut(Proxy)) {
    for m in LINKS.find_iter(text) {
        if let Some(p) = Proxy::parse(m.as_str()) {
            put(p)
        }
    }
}

#[tauri::command]
pub fn parse_text(text: String) -> Result<Vec<Proxy>, String> {
    if text.len() > LIMIT {
        return Err("Лимит файла 4 МБ".into());
    }
    let mut result = vec![];
    let mut seen = HashSet::new();
    let mut put = |p: Proxy| {
        if result.len() < 2000 && seen.insert(p.link.clone()) {
            result.push(p)
        }
    };
    let text = text
        .trim_start_matches('\u{feff}')
        .replace("&amp;", "&")
        .replace("&#38;", "&");
    if let Ok(data) = serde_json::from_str::<Value>(&text) {
        extract_json(&data, &mut put)
    } else {
        extract_links(&text, &mut put)
    }
    if result.is_empty() {
        Err("Нет подходящих ссылок".into())
    } else {
        Ok(result)
    }
}

pub async fn source(url: String) -> Result<Vec<Proxy>, String> {
    tokio::time::timeout(Duration::from_secs(18), download(&url))
        .await
        .map_err(|_| "Истекло время ожидания")?
}
async fn download(url: &str) -> Result<Vec<Proxy>, String> {
    let mut u = Url::parse(url).map_err(|_| "Проверь URL")?;
    for _ in 0..4 {
        if u.scheme() != "https"
            || u.port().is_some()
            || !u.username().is_empty()
            || u.password().is_some()
        {
            return Err("Нужна публичная HTTPS-ссылка".into());
        }
        let host = u.host_str().ok_or("Не указан сервер")?;
        let addr = address(host, 443).await?;
        // Never repeat DNS resolution after checking the public destination.
        let client = reqwest::Client::builder()
            .no_proxy()
            .https_only(true)
            .resolve(host, addr)
            .connect_timeout(Duration::from_secs(6))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("LTV-TGProxy/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| "Ошибка HTTP")?;
        // Keep retries within the same overall timeout and pinned public address.
        let mut attempt = 0;
        let mut r = loop {
            attempt += 1;
            match client.get(u.clone()).send().await {
                Ok(r) if attempt < 3 && matches!(r.status().as_u16(), 408 | 500 | 502..=504) => {}
                Ok(r) => break r,
                Err(e) if attempt < 3 && (e.is_connect() || e.is_timeout()) => {}
                Err(_) => return Err("Нет соединения с источником".into()),
            }
            tokio::time::sleep(Duration::from_millis(250 * attempt)).await;
        };
        if r.status().is_redirection() {
            u = u
                .join(
                    r.headers()
                        .get("location")
                        .and_then(|v| v.to_str().ok())
                        .ok_or("Нет ссылки")?,
                )
                .map_err(|_| "Неверная ссылка")?;
            continue;
        }
        if !r.status().is_success() {
            return Err(format!("HTTP {}", r.status()));
        }
        let mut data = vec![];
        while let Some(chunk) = r.chunk().await.map_err(|_| "Ошибка чтения")? {
            if data.len() + chunk.len() > LIMIT {
                return Err("Лимит источника 4 МБ".into());
            }
            data.extend_from_slice(&chunk)
        }
        return parse_text(String::from_utf8_lossy(&data).into_owned());
    }
    Err("Слишком много перенаправлений".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "Downloads the public catalogs without connecting to any proxy"]
    async fn public_catalogs() {
        let sources: Vec<Value> = serde_json::from_str(include_str!("../../src/sources.json")).unwrap();
        let mut unique = HashSet::new();
        let mut failed = vec![];
        for src in sources {
            let name = src["name"].as_str().unwrap();
            match source(src["url"].as_str().unwrap().into()).await {
                Ok(items) => {
                    let before = unique.len();
                    let count = items.len();
                    unique.extend(items.into_iter().map(|p| p.link));
                    println!("{name}: {count} links, {} new", unique.len() - before);
                }
                Err(e) => failed.push(format!("{name}: {e}")),
            }
        }
        println!("{} distinct links", unique.len());
        assert!(failed.is_empty(), "{}", failed.join(", "));
    }

    #[test]
    fn canonical_password_survives_round_trip() {
        let link = "https://t.me/socks?server=node.example&port=1080&user=test&pass=test.";
        let p = Proxy::parse(link).unwrap();
        assert_eq!(p.link, link);
        assert_eq!(p.pass, "test.");
    }

    #[test]
    fn link_with_feed_timestamp() {
        let text = "tg://proxy?server=node.example&port=443&secret=00000000000000000000000000000000|2026-12-19T14:31:32\nhttps://t.me/socks?server=test.example&port=1080&pass=a%7Cb";
        let rows = parse_text(text.into()).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].host, "node.example");
        assert_eq!(rows[1].pass, "a|b");
    }

    #[test]
    fn no_private() {
        for bad in [
            "127.0.0.1",
            "169.254.169.254",
            "10.1.1.1",
            "192.168.10.1",
            "0x7f.0.0.1",
            "[::1]",
            "::ffff:127.0.0.1",
            "foo.local",
            "100.65.1.1",
            "a@b.com",
            "1.1.1.1:80",
            "127.1",
        ] {
            assert!(host_name(bad).is_none(), "{bad}");
        }
    }
    #[test]
    fn links() {
        let text = r#"<a href="tg://proxy?port=443&amp;server=ONE.example&amp;secret=dd00000000000000000000000000000000"></a>
        t.me/proxy?server=one.example&port=443&secret=DD00000000000000000000000000000000
        https://t.me/socks?server=other.example&port=1080&user=a%26b&pass=a%2Bb
        https://t.me/proxy?server=bad.example&port=443&secret=wrong"#;
        let p = parse_text(text.into()).unwrap();
        assert_eq!(p.len(), 2);
        assert_eq!(p[1].user, "a&b");
        assert_eq!(p[1].pass, "a+b");
        assert_eq!(Proxy::parse(&p[0].link).unwrap().link, p[0].link);
    }
    #[test]
    fn json() {
        let p = parse_text(
            r#"[{"server":"one.example","port":443,"secret":"00000000000000000000000000000000"}]"#
                .into(),
        )
        .unwrap();
        assert_eq!(p[0].kind, "MTProto");
    }
}

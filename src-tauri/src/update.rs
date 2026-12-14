use ring::{digest, signature};
use semver::Version;
use serde::Deserialize;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
    process::Command,
    time::Duration,
};

const REPO: &str = "leadertv/ltv-tgproxy";
const MAX_FILE: u64 = 100 * 1024 * 1024;
const NETWORK: &str = "Не удалось связаться с GitHub. Проверь подключение и повтори попытку.";
const INVALID: &str = "Пакет обновления повреждён или не подходит для LTV TGProxy.";
const DISK: &str = "Не удалось записать обновление. Проверь свободное место и права на папку.";

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

fn get(url: &str, seconds: u64) -> Result<impl Read, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .user_agent(concat!("LTV-TGProxy/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_global(Some(Duration::from_secs(seconds)))
        .build()
        .into();
    let response = agent.get(url).call().map_err(|e| match e {
        ureq::Error::StatusCode(403 | 429) => "GitHub ограничил число запросов. Попробуй позже.",
        ureq::Error::StatusCode(404) => "Выпуск пока недоступен на GitHub.",
        _ => NETWORK,
    })?;
    Ok(response.into_body().into_reader())
}

fn latest(repo: &str) -> Result<Release, String> {
    let reader = get(
        &format!("https://api.github.com/repos/{repo}/releases/latest"),
        18,
    )?;
    let release: Release = serde_json::from_reader(reader.take(2 * 1024 * 1024))
        .map_err(|_| "GitHub вернул неполные данные о выпуске.")?;
    if release.draft || release.prerelease {
        return Err("Стабильная версия пока недоступна.".into());
    }
    Ok(release)
}

fn app_version(tag: &str) -> Result<Version, String> {
    let version = Version::parse(tag.strip_prefix('v').ok_or(INVALID)?).map_err(|_| INVALID)?;
    if !version.pre.is_empty() || !version.build.is_empty() {
        return Err(INVALID.into());
    }
    Ok(version)
}

fn asset_name(version: &Version) -> String {
    format!("LTV-TGProxy-{version}-win64-portable.zip")
}

fn asset_size(release: &Release, name: &str) -> Result<u64, String> {
    if !release
        .assets
        .iter()
        .any(|a| a.name == format!("{name}.sig") && a.size == 64)
    {
        return Err("У выпуска нет подписи. Открой страницу релиза на GitHub.".into());
    }
    release
        .assets
        .iter()
        .find(|a| a.name == name && (1..=MAX_FILE).contains(&a.size))
        .map(|a| a.size)
        .ok_or_else(|| INVALID.into())
}

pub fn check() -> Result<Option<String>, String> {
    let release = latest(REPO)?;
    let version = app_version(&release.tag_name)?;
    if version <= Version::parse(env!("CARGO_PKG_VERSION")).unwrap() {
        return Ok(None);
    }
    asset_size(&release, &asset_name(&version))?;
    Ok(Some(version.to_string()))
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

fn verify(name: &str, sha: &[u8], sig: &[u8]) -> Result<(), String> {
    let key = include_str!("../update.pub").trim();
    let bytes = (0..32)
        .map(|i| u8::from_str_radix(&key[i * 2..i * 2 + 2], 16).unwrap())
        .collect::<Vec<_>>();
    let message = format!("{name}\n{}\n", hex(sha));
    signature::UnparsedPublicKey::new(&signature::ED25519, bytes)
        .verify(message.as_bytes(), sig)
        .map_err(|_| "Подпись обновления не прошла проверку. Файлы программы не изменены.".into())
}

fn fetch(version: &Version, size: u64, dest: &Path, progress: impl Fn(u8)) -> Result<(), String> {
    let name = asset_name(version);
    let url = format!("https://github.com/{REPO}/releases/download/v{version}/{name}");
    let mut sig = Vec::new();
    get(&format!("{url}.sig"), 18)?
        .take(65)
        .read_to_end(&mut sig)
        .map_err(|_| NETWORK)?;
    if sig.len() != 64 {
        return Err(INVALID.into());
    }
    let mut input = get(&url, 900)?;
    let mut file = File::create_new(dest).map_err(|_| DISK)?;
    let mut hash = digest::Context::new(&digest::SHA256);
    let mut total = 0;
    let mut last = 0;
    let mut buffer = vec![0; 128 * 1024];
    loop {
        let n = input.read(&mut buffer).map_err(|_| NETWORK)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > size {
            return Err(INVALID.into());
        }
        file.write_all(&buffer[..n]).map_err(|_| DISK)?;
        hash.update(&buffer[..n]);
        let percent = (total * 100 / size) as u8;
        if percent != last {
            progress(percent);
            last = percent;
        }
    }
    if total != size {
        return Err(NETWORK.into());
    }
    file.sync_all().map_err(|_| DISK)?;
    verify(&name, hash.finish().as_ref(), &sig)
}

fn extract(zip_path: &Path, stage: &Path) -> Result<(), String> {
    let mut zip =
        zip::ZipArchive::new(File::open(zip_path).map_err(|_| DISK)?).map_err(|_| INVALID)?;
    let mut source = zip.by_name("LTV TGProxy.exe").map_err(|_| INVALID)?;
    if !source.is_file() || source.size() > MAX_FILE {
        return Err(INVALID.into());
    }
    let mut dest = File::create_new(stage).map_err(|_| DISK)?;
    let len = io::copy(&mut source, &mut dest).map_err(|_| DISK)?;
    dest.sync_all().map_err(|_| DISK)?;
    if len != source.size() {
        return Err(INVALID.into());
    }
    Ok(())
}

pub fn install(expected: &str, progress: impl Fn(u8)) -> Result<(), String> {
    let release = latest(REPO)?;
    let version = app_version(&release.tag_name)?;
    if version.to_string() != expected
        || version <= Version::parse(env!("CARGO_PKG_VERSION")).unwrap()
    {
        return Err("Версия изменилась. Проверь обновления ещё раз.".into());
    }
    let size = asset_size(&release, &asset_name(&version))?;
    let exe = std::env::current_exe().map_err(|_| DISK)?;
    let root = exe.parent().ok_or(DISK)?;
    let temp = tempfile::Builder::new()
        .prefix(".ltv-update-")
        .tempdir_in(root)
        .map_err(|_| DISK)?;
    let archive = temp.path().join("package.zip");
    let stage = temp.path().join("new.exe");
    fetch(&version, size, &archive, progress)?;
    extract(&archive, &stage)?;
    let backup = temp.path().join("backup.exe");
    fs::copy(&exe, &backup).map_err(|_| DISK)?;
    if self_replace::self_replace(&stage).is_err()
        || Command::new(&exe).current_dir(root).spawn().is_err()
    {
        if !exe.exists()
            || !fs::read(&exe)
                .ok()
                .zip(fs::read(&backup).ok())
                .is_some_and(|(a, b)| a == b)
        {
            if fs::copy(&backup, &exe).is_err() {
                return Err(format!(
                    "Не удалось перезапустить. Резервная копия в {}",
                    temp.keep().display()
                ));
            }
        }
        return Err("Обновление не установлено. Проверь права на папку.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn integrity() {
        assert!(app_version("v0.2.0").is_ok());
        for v in ["v0.2.0-beta.1", "v1.0.0/../", "v1.0.0+build"] {
            assert!(app_version(v).is_err())
        }
        assert!(verify("bad.zip", &[0; 32], &[0; 64]).is_err());
    }
    #[test]
    fn signed_release() {
        let name = asset_name(&Version::parse(env!("CARGO_PKG_VERSION")).unwrap());
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../release")
            .join(&name);
        if !path.exists() {
            return;
        }
        let sig = fs::read(path.with_extension("zip.sig")).unwrap();
        let sha = digest::digest(&digest::SHA256, &fs::read(&path).unwrap());
        verify(&name, sha.as_ref(), &sig).unwrap();
        assert!(verify("other", &sha.as_ref()[..], &sig).is_err());
        assert!(verify(&name, &[0; 32], &sig).is_err());
        let dir = tempfile::tempdir().unwrap();
        let stage = dir.path().join("new.exe");
        extract(&path, &stage).unwrap();
        assert!(fs::read(stage).unwrap().starts_with(b"MZ"));
    }
}

use ring::{digest, signature};
use semver::Version;
use serde::Deserialize;
use std::{
    fs::{self, File},
    io::{self, Read, Seek, Write},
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

const ATTEMPTS: u8 = 3;
type RetryNotice<'a> = &'a dyn Fn(u8, u8);

enum RequestError {
    Temporary,
    Stop(&'static str),
}

fn retry<T>(
    notify: RetryNotice<'_>,
    mut operation: impl FnMut() -> Result<T, RequestError>,
) -> Result<T, String> {
    for attempt in 1..=ATTEMPTS {
        match operation() {
            Ok(value) => return Ok(value),
            Err(RequestError::Stop(message)) => return Err(message.into()),
            Err(RequestError::Temporary) if attempt == ATTEMPTS => break,
            Err(RequestError::Temporary) => {
                notify(attempt + 1, ATTEMPTS);
                std::thread::sleep(Duration::from_millis(500 * u64::from(attempt)));
            }
        }
    }
    Err(NETWORK.into())
}

fn request_error(error: ureq::Error) -> RequestError {
    use ureq::Error::*;
    match error {
        StatusCode(403 | 429) => {
            RequestError::Stop("GitHub ограничил число запросов. Попробуй позже.")
        }
        StatusCode(404) => RequestError::Stop("Выпуск пока недоступен на GitHub."),
        StatusCode(408 | 500 | 502..=504)
        | Io(_)
        | Timeout(_)
        | HostNotFound
        | ConnectionFailed
        | BodyStalled => RequestError::Temporary,
        _ => RequestError::Stop(NETWORK),
    }
}

fn get(url: &str, seconds: u64) -> Result<impl Read, RequestError> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .user_agent(concat!("LTV-TGProxy/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_per_read(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(seconds)))
        .build()
        .into();
    let response = agent.get(url).call().map_err(request_error)?;
    Ok(response.into_body().into_reader())
}

fn latest(notify: RetryNotice<'_>) -> Result<Release, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let release: Release = retry(notify, || {
        let reader = get(&url, 18)?;
        serde_json::from_reader(reader.take(2 * 1024 * 1024)).map_err(|e| {
            if e.is_io() || e.is_eof() {
                RequestError::Temporary
            } else {
                RequestError::Stop("GitHub вернул некорректные данные о выпуске.")
            }
        })
    })?;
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

pub fn check(notify: RetryNotice<'_>) -> Result<Option<String>, String> {
    let release = latest(notify)?;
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

fn fetch(
    version: &Version,
    size: u64,
    dest: &Path,
    progress: impl Fn(u8),
    notify: RetryNotice<'_>,
) -> Result<(), String> {
    let name = asset_name(version);
    let url = format!("https://github.com/{REPO}/releases/download/v{version}/{name}");
    let sig = retry(notify, || {
        let mut bytes = Vec::new();
        get(&format!("{url}.sig"), 18)?
            .take(65)
            .read_to_end(&mut bytes)
            .map_err(|_| RequestError::Temporary)?;
        Ok(bytes)
    })?;
    if sig.len() != 64 {
        return Err(INVALID.into());
    }
    let mut file = File::create_new(dest).map_err(|_| DISK)?;
    let sha = retry(notify, || {
        let input = get(&url, 900)?;
        download(input, &mut file, size, &progress)
    })?;
    file.sync_all().map_err(|_| DISK)?;
    verify(&name, sha.as_ref(), &sig)
}

fn download(
    mut input: impl Read,
    file: &mut File,
    size: u64,
    progress: impl Fn(u8),
) -> Result<digest::Digest, RequestError> {
    // A disconnected transfer may have left a partial ZIP. Reuse only the open handle.
    file.set_len(0)
        .and_then(|_| file.rewind())
        .map_err(|_| RequestError::Stop(DISK))?;
    let mut hash = digest::Context::new(&digest::SHA256);
    let mut total = 0;
    let mut last = 0;
    let mut buffer = vec![0; 128 * 1024];
    loop {
        let n = input
            .read(&mut buffer)
            .map_err(|_| RequestError::Temporary)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > size {
            return Err(RequestError::Stop(INVALID));
        }
        file.write_all(&buffer[..n])
            .map_err(|_| RequestError::Stop(DISK))?;
        hash.update(&buffer[..n]);
        let percent = (total * 100 / size) as u8;
        if percent != last {
            progress(percent);
            last = percent;
        }
    }
    if total != size {
        return Err(RequestError::Temporary);
    }
    Ok(hash.finish())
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

// The updater spawns the replacement before exiting. Wait for its process to
// release the single-instance lock before initializing the new Tauri window.
pub fn wait_for_previous() {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
    };
    let Some(pid) = std::env::args_os().nth(1).and_then(|s| {
        s.to_str()?.strip_prefix("--after-update=")?.parse::<u32>().ok()
    }) else { return };
    if pid == std::process::id() { return; }
    // SYNCHRONIZE only, no access to the other process's memory.
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !process.is_null() {
            WaitForSingleObject(process, 30_000);
            CloseHandle(process);
        }
    }
}

pub fn install(
    expected: &str,
    progress: impl Fn(u8),
    notify: RetryNotice<'_>,
) -> Result<(), String> {
    let release = latest(notify)?;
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
    fetch(&version, size, &archive, progress, notify)?;
    extract(&archive, &stage)?;
    let backup = temp.path().join("backup.exe");
    fs::copy(&exe, &backup).map_err(|_| DISK)?;
    if self_replace::self_replace(&stage).is_err()
        || Command::new(&exe).current_dir(root)
            .arg(format!("--after-update={}", std::process::id())).spawn().is_err()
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
    fn interrupted_zip_restarts_cleanly() {
        let mut file = tempfile::tempfile().unwrap();
        let mut attempt = 0;
        let sha = retry(&|n, limit| assert_eq!((n, limit), (2, 3)), || {
            attempt += 1;
            let bytes: &[u8] = if attempt == 1 { b"old" } else { b"final" };
            download(bytes, &mut file, 5, |_| {})
        })
        .unwrap();
        assert_eq!(attempt, 2);
        assert_eq!(
            sha.as_ref(),
            digest::digest(&digest::SHA256, b"final").as_ref()
        );
        file.rewind().unwrap();
        let mut data = Vec::new();
        file.read_to_end(&mut data).unwrap();
        assert_eq!(data, b"final");
    }

    #[test]
    fn only_temporary_errors_retry_and_attempts_are_bounded() {
        let mut calls = 0;
        let result = retry::<()>(&|_, _| {}, || {
            calls += 1;
            Err(request_error(ureq::Error::StatusCode(503)))
        });
        assert_eq!(calls, ATTEMPTS);
        assert_eq!(result.unwrap_err(), NETWORK);
        for code in [403, 404, 429] {
            assert!(retry::<()>(&|_, _| panic!("Unexpected retry"), || {
                Err(request_error(ureq::Error::StatusCode(code)))
            })
            .is_err());
        }
        let mut file = tempfile::tempfile().unwrap();
        let result = retry(&|_, _| panic!("Unexpected retry"), || {
            download(&b"oversize"[..], &mut file, 4, |_| {})
        });
        assert_eq!(result.unwrap_err(), INVALID);
    }

    #[test]
    #[ignore = "Downloads the latest public Windows ZIP and verifies its signature without installing it"]
    fn published_update() {
        let notice = |n, total| eprintln!("GitHub attempt {n}/{total}");
        let release = latest(&notice).unwrap();
        let version = app_version(&release.tag_name).unwrap();
        let size = asset_size(&release, &asset_name(&version)).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("package.zip");
        fetch(&version, size, &path, |_| {}, &notice).unwrap();
        extract(&path, &dir.path().join("app.exe")).unwrap();
        eprintln!("Verified v{version} ({size} bytes)");
    }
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

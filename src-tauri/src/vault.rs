//! Device-bound profile encryption and password-protected portable backups.
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::{
    aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM},
    pbkdf2,
    rand::{SecureRandom, SystemRandom},
};
use rusqlite::{types::Value, Connection, OptionalExtension, TransactionBehavior};
use std::{num::NonZeroU32, sync::Mutex};
use zeroize::Zeroizing;

const PROFILE: &[u8] = b"LTV TGProxy profile v1";
const BACKUP: &str = "LTV-TGProxy-Backup-1.";
const MAX: usize = 32 * 1024 * 1024;
const LOCKED: &str = "Не удалось открыть защищённый профиль. Данные не перезаписаны.";
const DISK: &str = "Ошибка записи профиля. Проверь свободное место и права доступа.";
const INVALID: &str = "Неверный пароль или повреждённая резервная копия.";
const PROTECT: &str = "Не удалось защитить данные на этом устройстве.";

fn random<const N: usize>() -> Result<[u8; N], &'static str> {
    let mut bytes = [0; N];
    SystemRandom::new().fill(&mut bytes).map_err(|_| PROTECT)?;
    Ok(bytes)
}

fn key(bytes: &[u8]) -> Result<LessSafeKey, &'static str> {
    UnboundKey::new(&AES_256_GCM, bytes)
        .map(LessSafeKey::new)
        .map_err(|_| PROTECT)
}

fn seal(key: &LessSafeKey, label: &[u8], data: &[u8]) -> Result<Vec<u8>, &'static str> {
    let nonce = random::<12>()?;
    let mut blob = Vec::with_capacity(12 + data.len() + 16);
    blob.extend_from_slice(&nonce);
    blob.extend_from_slice(data);
    let tag = key
        .seal_in_place_separate_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(label),
            &mut blob[12..],
        )
        .map_err(|_| PROTECT)?;
    blob.extend_from_slice(tag.as_ref());
    Ok(blob)
}

fn open(key: &LessSafeKey, label: &[u8], mut blob: Vec<u8>) -> Result<String, &'static str> {
    if !(28..=MAX + 28).contains(&blob.len()) {
        return Err(INVALID);
    }
    let nonce = Nonce::try_assume_unique_for_key(&blob[..12]).map_err(|_| INVALID)?;
    let data = key
        .open_in_place(nonce, Aad::from(label), &mut blob[12..])
        .map_err(|_| INVALID)?;
    std::str::from_utf8(data)
        .map(str::to_owned)
        .map_err(|_| INVALID)
}

pub struct Db(Mutex<Profile>);

struct Profile {
    db: Connection,
    // Saving is disabled until load (including any migration) succeeds.
    key: Option<LessSafeKey>,
}

impl Db {
    pub fn new(db: Connection) -> rusqlite::Result<Self> {
        db.execute_batch(
            "PRAGMA secure_delete=ON;
            CREATE TABLE IF NOT EXISTS state (id INTEGER PRIMARY KEY,data TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS device_key (id INTEGER PRIMARY KEY,wrapped BLOB NOT NULL);",
        )?;
        Ok(Self(Mutex::new(Profile { db, key: None })))
    }

    fn load(&self) -> Result<Option<String>, &'static str> {
        let mut profile = self.0.lock().map_err(|_| LOCKED)?;
        profile.key = None;
        let tx = profile
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| LOCKED)?;
        let data: Option<Value> = tx
            .query_row("SELECT data FROM state WHERE id=1", [], |r| r.get(0))
            .optional()
            .map_err(|_| LOCKED)?;
        let wrapped: Option<Vec<u8>> = tx
            .query_row("SELECT wrapped FROM device_key WHERE id=1", [], |r| {
                r.get(0)
            })
            .optional()
            .map_err(|_| LOCKED)?;
        let (cipher, plain) = match (wrapped, data) {
            (Some(wrapped), data) => {
                let bytes =
                    Zeroizing::new(super::device::unwrap_key(&wrapped).map_err(|_| LOCKED)?);
                let cipher = key(&bytes).map_err(|_| LOCKED)?;
                let plain = match data {
                    Some(Value::Blob(blob)) => {
                        Some(open(&cipher, PROFILE, blob).map_err(|_| LOCKED)?)
                    }
                    None => None,
                    _ => return Err(LOCKED),
                };
                (cipher, plain)
            }
            (None, data) => {
                let plain = match data {
                    Some(Value::Text(s))
                        if s.len() <= MAX
                            && serde_json::from_str::<serde_json::Value>(&s)
                                .is_ok_and(|v| v.is_object()) =>
                    {
                        Some(s)
                    }
                    None => None,
                    _ => return Err(LOCKED),
                };
                let raw = Zeroizing::new(random::<32>()?);
                let wrapped = super::device::wrap_key(raw.as_ref()).map_err(|_| PROTECT)?;
                // Verify the OS can recover the key before replacing any legacy data.
                let check =
                    Zeroizing::new(super::device::unwrap_key(&wrapped).map_err(|_| PROTECT)?);
                if check.as_slice() != raw.as_slice() {
                    return Err(PROTECT);
                }
                let cipher = key(raw.as_ref())?;
                tx.execute("INSERT INTO device_key VALUES(1,?1)", [wrapped])
                    .map_err(|_| DISK)?;
                if let Some(s) = &plain {
                    let blob = seal(&cipher, PROFILE, s.as_bytes())?;
                    tx.execute("UPDATE state SET data=?1 WHERE id=1", [blob])
                        .map_err(|_| DISK)?;
                }
                // A still-running legacy process must not replace the migrated profile with JSON.
                tx.execute_batch(
                    "CREATE TRIGGER IF NOT EXISTS require_encrypted_state
                    BEFORE INSERT ON state WHEN typeof(NEW.data) != 'blob'
                    BEGIN SELECT RAISE(ABORT, 'Encrypted profile required'); END;",
                )
                .map_err(|_| DISK)?;
                (cipher, plain)
            }
        };
        tx.commit().map_err(|_| DISK)?;
        profile.key = Some(cipher);
        Ok(plain)
    }

    fn save(&self, data: &str) -> Result<(), &'static str> {
        if data.len() > MAX {
            return Err("Слишком большой список");
        }
        let profile = self.0.lock().map_err(|_| LOCKED)?;
        let blob = seal(
            profile.key.as_ref().ok_or(LOCKED)?,
            PROFILE,
            data.as_bytes(),
        )?;
        profile
            .db
            .execute("INSERT OR REPLACE INTO state(id,data) VALUES(1,?1)", [blob])
            .map_err(|_| DISK)?;
        Ok(())
    }
}

#[tauri::command]
pub async fn load_state(db: tauri::State<'_, Db>) -> Result<Option<String>, String> {
    db.load().map_err(str::to_owned)
}

#[tauri::command]
pub async fn save_state(db: tauri::State<'_, Db>, data: String) -> Result<(), String> {
    db.save(&data).map_err(str::to_owned)
}

fn password_key(password: &str, salt: &[u8]) -> Result<LessSafeKey, &'static str> {
    let mut buf = Zeroizing::new([0u8; 32]);
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        NonZeroU32::new(600_000).unwrap(),
        salt,
        password.as_bytes(),
        buf.as_mut(),
    );
    key(buf.as_ref())
}

fn export(password: &str, data: &str) -> Result<String, &'static str> {
    if password.chars().count() < 10 || password.len() > 1024 {
        return Err("Нужен пароль от 10 символов.");
    }
    if data.len() > 12 * 1024 * 1024 {
        return Err("Слишком большая резервная копия.");
    }
    let salt = random::<16>()?;
    let cipher = password_key(password, &salt)?;
    let mut out = salt.to_vec();
    out.extend(seal(&cipher, BACKUP.as_bytes(), data.as_bytes())?);
    Ok(format!("{BACKUP}{}", STANDARD.encode(out)))
}

fn import(password: &str, data: &str) -> Result<String, &'static str> {
    if data.len() > 17 * 1024 * 1024 || password.len() > 1024 {
        return Err(INVALID);
    }
    let bytes = STANDARD
        .decode(data.trim().strip_prefix(BACKUP).ok_or(INVALID)?)
        .map_err(|_| INVALID)?;
    if bytes.len() < 44 {
        return Err(INVALID);
    }
    let cipher = password_key(password, &bytes[..16])?;
    open(&cipher, BACKUP.as_bytes(), bytes[16..].to_vec())
}

#[tauri::command]
pub async fn export_backup(password: String, data: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || export(&Zeroizing::new(password), &data))
        .await
        .map_err(|_| PROTECT)?
        .map_err(str::to_owned)
}

#[tauri::command]
pub async fn import_backup(password: String, data: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || import(&Zeroizing::new(password), &data))
        .await
        .map_err(|_| INVALID)?
        .map_err(str::to_owned)
}

#[tauri::command]
pub fn validate_favorites(links: Vec<String>) -> Result<Vec<super::proxy::Proxy>, String> {
    if links.len() > 4000 {
        return Err("Слишком много избранных ссылок.".into());
    }
    links
        .iter()
        .map(|s| {
            super::proxy::Proxy::parse(s)
                .filter(|p| p.link == *s)
                .ok_or_else(|| "Некорректная ссылка в резервной копии.".to_string())
        })
        .collect()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    const DATA: &str = r#"{"rows":[{"name":"Иван","pass":"private-fixture-password"}]}"#;

    #[test]
    fn migrates_old_profile_and_reads_it_after_restart() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("profile.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE state (id INTEGER PRIMARY KEY, data TEXT NOT NULL)")
            .unwrap();
        conn.execute("INSERT INTO state VALUES(1,?1)", [DATA])
            .unwrap();
        let db = Db::new(conn).unwrap();
        assert!(db.save("{}").is_err());
        assert_eq!(db.load().unwrap().as_deref(), Some(DATA));
        assert!(db
            .0
            .lock()
            .unwrap()
            .db
            .execute("INSERT OR REPLACE INTO state VALUES(1,?1)", [DATA])
            .is_err());
        drop(db);
        assert!(!String::from_utf8_lossy(&std::fs::read(&path).unwrap())
            .contains("private-fixture-password"));
        let db = Db::new(Connection::open(&path).unwrap()).unwrap();
        assert_eq!(db.load().unwrap().as_deref(), Some(DATA));
        db.save("{\"rows\":[]}").unwrap();
        drop(db);
        let db = Db::new(Connection::open(&path).unwrap()).unwrap();
        assert_eq!(db.load().unwrap().as_deref(), Some("{\"rows\":[]}"));
    }

    #[test]
    fn corrupt_state_or_key_cannot_be_overwritten() {
        for statement in [
            "UPDATE state SET data=zeroblob(70)",
            "UPDATE device_key SET wrapped=zeroblob(200)",
        ] {
            let db = Db::new(Connection::open_in_memory().unwrap()).unwrap();
            assert_eq!(db.load().unwrap(), None);
            db.save(DATA).unwrap();
            db.0.lock().unwrap().db.execute(statement, []).unwrap();
            assert!(db.load().is_err());
            assert!(db.save("{}").is_err());
        }
    }

    #[test]
    fn migration_rolls_back_on_error() {
        let db = Db::new(Connection::open_in_memory().unwrap()).unwrap();
        {
            let profile = db.0.lock().unwrap();
            profile
                .db
                .execute("INSERT INTO state VALUES(1,?1)", [DATA])
                .unwrap();
            profile
                .db
                .execute_batch(
                    "CREATE TRIGGER test_fail BEFORE UPDATE ON state
                BEGIN SELECT RAISE(ABORT,'disk error'); END;",
                )
                .unwrap();
        }
        assert!(db.load().is_err());
        assert!(db.save("{}").is_err());
        let profile = db.0.lock().unwrap();
        assert_eq!(
            profile
                .db
                .query_row("SELECT data FROM state", [], |r| r.get::<_, String>(0))
                .unwrap(),
            DATA
        );
        assert_eq!(
            profile
                .db
                .query_row("SELECT COUNT(*) FROM device_key", [], |r| r
                    .get::<_, u32>(0))
                .unwrap(),
            0
        );
    }

    #[test]
    fn password_backup_round_trip_rejects_tampering() {
        let pass = "Проверка 12345";
        assert!(export("short", DATA).is_err());
        let file = export(pass, DATA).unwrap();
        assert_ne!(file, export(pass, DATA).unwrap());
        assert!(!file.contains("private-fixture-password"));
        assert_eq!(import(pass, &file).unwrap(), DATA);
        assert!(import("wrong password", &file).is_err());
        let mut bytes = STANDARD.decode(file.strip_prefix(BACKUP).unwrap()).unwrap();
        bytes[30] ^= 1;
        assert!(import(pass, &format!("{BACKUP}{}", STANDARD.encode(bytes))).is_err());
        assert!(import(pass, "not a backup").is_err());
        assert!(
            validate_favorites(vec!["https://t.me/socks?server=127.0.0.1&port=80".into()]).is_err()
        );
    }
}

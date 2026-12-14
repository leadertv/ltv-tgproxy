mod check;
mod proxy;
#[cfg(windows)]
mod update;

use futures_util::{stream, StreamExt};
use rusqlite::{Connection, OptionalExtension};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use tauri::{Emitter, Manager};
use tauri_plugin_opener::OpenerExt;

struct Db(Mutex<Connection>);
struct Jobs(tokio::sync::watch::Sender<u32>);
static INSTALLING: AtomicBool = AtomicBool::new(false);

#[tauri::command]
fn load_state(db: tauri::State<Db>) -> Result<Option<String>, String> {
    db.0.lock()
        .unwrap()
        .query_row("SELECT data FROM state WHERE id=1", [], |row| row.get(0))
        .optional()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn save_state(db: tauri::State<Db>, data: String) -> Result<(), String> {
    if data.len() > 32 * 1024 * 1024 {
        return Err("Слишком большой список".into());
    }
    db.0.lock()
        .unwrap()
        .execute("INSERT OR REPLACE INTO state(id,data) VALUES(1,?1)", [data])
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn cancel(jobs: tauri::State<Jobs>) {
    jobs.0.send_modify(|v| *v = v.wrapping_add(1))
}

#[tauri::command]
async fn scan(
    app: tauri::AppHandle,
    jobs: tauri::State<'_, Jobs>,
    links: Vec<String>,
    parallel: usize,
    seconds: u64,
    retries: u8,
    run: u32,
) -> Result<(), String> {
    let mut stop = jobs.0.subscribe();
    let mut checked = stream::iter(
        links
            .into_iter()
            .take(4000)
            .filter_map(|s| proxy::Proxy::parse(&s)),
    )
    .map(|p| check::probe(p, seconds, retries))
    .buffer_unordered(parallel.clamp(1, 16));
    loop {
        tokio::select! {
            _=stop.changed()=>break,
            row=checked.next()=>match row{
                None=>break,
                Some(row)=>app.emit("checked",(run,row)).map_err(|e|e.to_string())?
            }
        }
    }
    Ok(())
}

#[tauri::command]
fn external(app: tauri::AppHandle, target: String) -> Result<(), String> {
    let url = match target.as_str() {
        "site" => "https://leadertv.ru/".to_owned(),
        "boosty" => "https://boosty.to/leadertv".to_owned(),
        "repo" => "https://github.com/leadertv/ltv-tgproxy".to_owned(),
        "release" => "https://github.com/leadertv/ltv-tgproxy/releases/latest".to_owned(),
        "geo" => "https://db-ip.com/".to_owned(),
        _ => proxy::Proxy::parse(&target)
            .ok_or("Недопустимая ссылка")?
            .link
            .replacen("https://t.me/", "tg://", 1),
    };
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|_| "Не удалось открыть ссылку. Проверь приложение или скопируй ссылку.".into())
}

#[tauri::command]
async fn check_update(_app: tauri::AppHandle) -> Result<Option<String>, String> {
    #[cfg(windows)]
    return tauri::async_runtime::spawn_blocking(move || {
        update::check(&|attempt, total| {
            let _ = _app.emit("update-retry", (attempt, total));
        })
    })
        .await
        .map_err(|e| e.to_string())?;
    #[cfg(not(windows))]
    {
        let v = reqwest::Client::builder()
            .user_agent("LTV-TGProxy")
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .map_err(|e| e.to_string())?
            .get("https://api.github.com/repos/leadertv/ltv-tgproxy/releases/latest")
            .send()
            .await
            .map_err(|_| "GitHub недоступен")?
            .error_for_status()
            .map_err(|_| "Релиз не найден")?
            .text()
            .await
            .map_err(|_| "Ответ не получен")?;
        let data: serde_json::Value =
            serde_json::from_str(&v).map_err(|_| "Неверный ответ GitHub")?;
        let ver = semver::Version::parse(
            data["tag_name"]
                .as_str()
                .unwrap_or("")
                .trim_start_matches('v'),
        )
        .map_err(|_| "Неверный номер версии")?;
        Ok(
            (ver > semver::Version::parse(env!("CARGO_PKG_VERSION")).unwrap())
                .then(|| ver.to_string()),
        )
    }
}

#[tauri::command]
async fn install_update(app: tauri::AppHandle, expected: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        if INSTALLING.swap(true, Ordering::SeqCst) {
            return Err("Установка уже идёт".into());
        }
        let a = app.clone();
        let result = tauri::async_runtime::spawn_blocking(move || {
            update::install(
                &expected,
                |n| { let _ = a.emit("download", n); },
                &|attempt, total| { let _ = a.emit("update-retry", (attempt, total)); },
            )
        })
        .await
        .map_err(|e| e.to_string())
        .and_then(|v| v);
        INSTALLING.store(false, Ordering::SeqCst);
        if result.is_ok() {
            app.exit(0)
        }
        result
    }
    #[cfg(not(windows))]
    {
        let _ = (&expected, &INSTALLING, Ordering::SeqCst);
        external(app, "release".into())
    }
}

#[cfg(windows)]
fn show(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init()).plugin(tauri_plugin_fs::init()).plugin(tauri_plugin_opener::init())
        .setup(|app|{
            let dir=app.path().app_local_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let conn=Connection::open(dir.join("tgproxy.sqlite3"))?;
            conn.execute_batch("PRAGMA secure_delete=ON; CREATE TABLE IF NOT EXISTS state (id INTEGER PRIMARY KEY,data TEXT NOT NULL)")?;
            app.manage(Db(Mutex::new(conn)));
            app.manage(Jobs(tokio::sync::watch::channel(0).0));
            #[cfg(windows)]
            {
                use tauri::{tray::{TrayIconBuilder,TrayIconEvent,MouseButtonState,MouseButton},menu::MenuBuilder};
                let menu=MenuBuilder::new(app).text("show","Открыть LTV TGProxy").text("quit","Выйти").build()?;
                TrayIconBuilder::new().icon(app.default_window_icon().unwrap().clone()).tooltip("LTV TGProxy").menu(&menu)
                    .show_menu_on_left_click(false)
                    .on_menu_event(|app,event|if event.id()=="show"{show(app)}else if event.id()=="quit"&&!INSTALLING.load(Ordering::SeqCst){app.exit(0)})
                    .on_tray_icon_event(|icon,event|if matches!(event,TrayIconEvent::Click{button:MouseButton::Left,button_state:MouseButtonState::Up,..}){show(icon.app_handle())}).build(app)?;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![load_state,save_state,cancel,scan,external,check_update,install_update,proxy::parse_text,proxy::source])
        .run(tauri::generate_context!()).expect("LTV TGProxy");
}

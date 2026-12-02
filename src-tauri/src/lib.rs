mod bridge;
mod db;
mod downloader;
mod engine;
mod jobs;
mod media;
mod resolver;

use std::sync::Arc;
use std::time::Duration;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, WindowEvent};
use tauri_plugin_dialog::DialogExt;

type Jobs<'a> = tauri::State<'a, Arc<jobs::Jobs>>;

/// One keep-alive client for Analyze (probe, oEmbed, page tags), so repeat lookups skip the TLS handshake.
fn analyze_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(5))
            .build()
            .expect("http client")
    })
}

/// Analyze, fastest answer first:
/// 1. a direct file is known from one HTTP probe (no yt-dlp);
/// 2. a video page gets its title, thumbnail and ready-made choices from oEmbed / Open Graph tags
///    (`formatsPending`: the UI then asks `media_formats` for the exact list);
/// 3. anything else waits for yt-dlp.
#[tauri::command]
async fn resolve_url(
    app: tauri::AppHandle,
    url: String,
    headers: Option<resolver::Headers>,
) -> Result<resolver::MediaInfo, String> {
    let headers = headers.unwrap_or_default();
    let link = resolver::validate_url(&url)?.to_string();
    headers.validate()?;
    if !link.to_ascii_lowercase().starts_with("http") {
        return resolver::resolve(&app, &link, &headers).await;
    }
    let client = analyze_client();
    // video sites with oEmbed are never direct files: skip the probe
    let probed = if media::known_media_site(&link) {
        None
    } else {
        tokio::time::timeout(Duration::from_secs(3), engine::probe(client, &link, &headers, &[])).await.ok()
    };
    if let Some(Ok(p)) = &probed {
        if !p.html {
            return Ok(file_info(&link, p));
        }
    }
    if let Ok(Some(q)) = tokio::time::timeout(Duration::from_millis(1500), media::quick_info(client, &link, &headers)).await {
        return Ok(resolver::MediaInfo {
            title: q.title,
            url: link,
            kind: resolver::Kind::Media,
            formats: resolver::quick_formats(),
            resumable: None,
            thumbnail: q.thumbnail,
            formats_pending: true,
            duration: None,
            presets: Vec::new(),
        });
    }
    let info = resolver::resolve(&app, &link, &headers).await?;
    // yt-dlp found no media: a file after all (the probe above has its name, size and ranges)
    if info.kind == resolver::Kind::File {
        match probed {
            Some(Ok(p)) => return Ok(file_info(&link, &p)),
            Some(Err(engine::Error::Expired)) => return Err("Link expired (the server answered 403 / 410)".into()),
            _ => {} // the engine probes again when the download starts
        }
    }
    Ok(info)
}

fn file_info(link: &str, p: &engine::Probe) -> resolver::MediaInfo {
    let mut info = resolver::file_info(link, p.filename.clone(), p.total);
    info.resumable = Some(p.ranged);
    info
}

/// Stage 2 of Analyze: the exact format list with sizes (`yt-dlp -J`, cached for the download step).
#[tauri::command]
async fn media_formats(app: tauri::AppHandle, url: String, headers: Option<resolver::Headers>) -> Result<resolver::MediaInfo, String> {
    resolver::resolve(&app, &url, &headers.unwrap_or_default()).await
}

#[tauri::command]
fn add_download(jobs: Jobs, req: jobs::AddRequest) -> Result<db::Download, String> {
    jobs.add(req)
}

#[tauri::command]
async fn pause_download(jobs: Jobs<'_>, id: i64) -> Result<(), String> {
    jobs.pause(id).await
}

#[tauri::command]
fn resume_download(jobs: Jobs, id: i64) -> Result<(), String> {
    jobs.resume(id)
}

#[tauri::command]
fn retry_download(jobs: Jobs, id: i64) -> Result<(), String> {
    jobs.retry(id)
}

#[tauri::command]
async fn cancel_download(jobs: Jobs<'_>, id: i64) -> Result<(), String> {
    jobs.cancel(id).await
}

#[tauri::command]
async fn delete_download(jobs: Jobs<'_>, id: i64, with_file: bool) -> Result<(), String> {
    jobs.delete(id, with_file).await
}

#[tauri::command]
async fn pause_all(jobs: Jobs<'_>) -> Result<(), String> {
    jobs.pause_all().await
}

#[tauri::command]
fn resume_all(jobs: Jobs) -> Result<(), String> {
    jobs.resume_all()
}

#[tauri::command]
fn refresh_url(jobs: Jobs, id: i64, url: String) -> Result<(), String> {
    jobs.refresh_url(id, &url)
}

/// Every failed attempt, retry and fallback of a download: [unix time, message], oldest first.
#[tauri::command]
fn download_log(jobs: Jobs, id: i64) -> Result<Vec<(i64, String)>, String> {
    jobs.log(id)
}

#[tauri::command]
fn download_chunks(jobs: Jobs, id: i64) -> Result<Vec<jobs::ChunkInfo>, String> {
    jobs.chunks(id)
}

/// Open the finished file with its default app. Paths come from the database, never from the UI.
#[tauri::command]
fn open_file(jobs: Jobs, id: i64) -> Result<(), String> {
    let (path, is_file) = jobs.path_of(id)?;
    if !is_file || !path.is_file() {
        return Err("File not found: it was moved or deleted".into());
    }
    os_open(&path, false)
}

/// Show the file selected in its folder (or just the folder while not done).
#[tauri::command]
fn show_in_folder(jobs: Jobs, id: i64) -> Result<(), String> {
    let (path, is_file) = jobs.path_of(id)?;
    if is_file && path.is_file() {
        return os_open(&path, true);
    }
    let dir = if is_file { path.parent().map(|p| p.to_path_buf()).unwrap_or(path) } else { path };
    if !dir.is_dir() {
        return Err("Folder not found".into());
    }
    os_open(&dir, false)
}

fn os_open(path: &std::path::Path, select: bool) -> Result<(), String> {
    use std::process::Command;
    #[cfg(windows)]
    let mut cmd = {
        let mut c = Command::new("explorer");
        if select {
            c.arg(format!("/select,{}", path.display()));
        } else {
            c.arg(path);
        }
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        if select {
            c.arg("-R");
        }
        c.arg(path);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(if select { path.parent().unwrap_or(path) } else { path });
        c
    };
    // explorer's exit code is meaningless (often 1 on success), so only a spawn failure is an error
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Tray icon: Show / Pause all / Resume all / Quit. Left click shows the window.
fn tray(app: &AppHandle) -> tauri::Result<()> {
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "show", "Show SDM", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "pause_all", "Pause all", true, None::<&str>)?,
            &MenuItem::with_id(app, "resume_all", "Resume all", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?,
        ],
    )?;
    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("SDM")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| {
            let jobs = app.state::<Arc<jobs::Jobs>>().inner().clone();
            match e.id().as_ref() {
                "show" => show_main(app),
                "pause_all" => {
                    tauri::async_runtime::spawn(async move { jobs.pause_all().await });
                }
                "resume_all" => {
                    let _ = jobs.resume_all();
                }
                "quit" => app.exit(0),
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

#[tauri::command]
fn list_downloads(jobs: Jobs) -> Result<Vec<db::Download>, String> {
    jobs.list()
}

#[tauri::command]
fn get_settings(jobs: Jobs) -> Result<jobs::Settings, String> {
    jobs.settings()
}

#[tauri::command]
fn set_setting(jobs: Jobs, key: String, value: serde_json::Value) -> Result<(), String> {
    jobs.set_setting(&key, value)
}

/// Native folder picker, starting at the current folder when it exists.
#[tauri::command]
async fn pick_folder(app: tauri::AppHandle, current: Option<String>) -> Option<String> {
    let mut dialog = app.dialog().file().set_title("Download folder");
    if let Some(dir) = current.filter(|d| std::path::Path::new(d).is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    let picked = tauri::async_runtime::spawn_blocking(move || dialog.blocking_pick_folder()).await.ok()??;
    picked.into_path().ok().map(|p| p.to_string_lossy().into())
}

/// One-time move from the app's old name (SDL, `com.sdl.app`): copy the database, move the part
/// folders (`<id>.sdl` -> `<id>.sdm`) so paused downloads resume. The old database stays as a backup.
fn migrate_from_sdl(data: &std::path::Path) -> std::io::Result<()> {
    let old = data.with_file_name("com.sdl.app");
    if data.join("sdm.db").exists() || !old.join("sdl.db").exists() {
        return Ok(());
    }
    for ext in ["-wal", "-shm"] {
        let from = old.join(format!("sdl.db{ext}"));
        if from.exists() {
            std::fs::copy(from, data.join(format!("sdm.db{ext}")))?;
        }
    }
    // database last: its presence marks the migration as done
    std::fs::copy(old.join("sdl.db"), data.join("sdm.db"))?;
    if let Ok(dirs) = std::fs::read_dir(old.join("temp")) {
        std::fs::create_dir_all(data.join("temp"))?;
        for d in dirs.flatten() {
            let name = d.file_name().to_string_lossy().replace(".sdl", ".sdm");
            std::fs::rename(d.path(), data.join("temp").join(name))?;
        }
    }
    Ok(())
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data)?;
            if let Err(e) = migrate_from_sdl(&data) {
                eprintln!("Could not copy data from the old SDL folder: {e}");
            }
            let jobs = jobs::Jobs::new(app.handle().clone(), db::Db::open(&data.join("sdm.db"))?, data.join("temp"));
            jobs.start()?;
            app.manage(jobs);
            // local bridge: extension -> app (127.0.0.1 only)
            bridge::start(app.handle().clone());
            tray(app.handle())?;
            Ok(())
        })
        // close button hides to the tray; Quit in the tray menu exits
        .on_window_event(|w, e| {
            if let WindowEvent::CloseRequested { api, .. } = e {
                api.prevent_close();
                let _ = w.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            resolve_url,
            media_formats,
            add_download,
            pause_download,
            resume_download,
            retry_download,
            cancel_download,
            delete_download,
            pause_all,
            resume_all,
            refresh_url,
            download_chunks,
            download_log,
            open_file,
            show_in_folder,
            list_downloads,
            get_settings,
            set_setting,
            pick_folder
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    #[test]
    fn migrates_old_sdl_data() {
        let root = std::env::temp_dir().join(format!("sdm-migrate-{}", std::process::id()));
        let (old, new) = (root.join("com.sdl.app"), root.join("com.sdm.app"));
        std::fs::create_dir_all(old.join("temp/7.sdl")).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(old.join("sdl.db"), b"db").unwrap();
        std::fs::write(old.join("temp/7.sdl/part-00"), b"p").unwrap();
        super::migrate_from_sdl(&new).unwrap();
        assert_eq!(std::fs::read(new.join("sdm.db")).unwrap(), b"db");
        assert!(new.join("temp/7.sdm/part-00").exists());
        assert!(old.join("sdl.db").exists(), "old database kept as backup");
        super::migrate_from_sdl(&new).unwrap(); // second run is a no-op
        std::fs::remove_dir_all(root).unwrap();
    }
}

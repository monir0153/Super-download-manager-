//! Job manager (implementation-plan §3.4): owns every download, runs one queue with `max_active`
//! slots shared by all engines, writes each state change to SQLite and tells the UI.
//!
//! Events: `job-updated` (a download row, on every status change), `job-removed` (id),
//! `jobs-progress` (one batch per second for running jobs, with the chunk list).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::Notify;

use crate::db::{Db, Download, New, Part};
use crate::downloader::{self, Update};
use crate::engine::{self, Error, UNKNOWN_END};
use crate::media;
use crate::resolver::{self, Headers, Kind};

const DEFAULT_CONNECTIONS: u64 = 8;
pub const CATEGORIES: [&str; 6] = ["Video", "Music", "Documents", "Compressed", "Programs", "Other"];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddRequest {
    pub url: String,
    pub kind: Kind,
    pub format_id: String,
    /// Defaults to the `dir` setting.
    pub dir: Option<String>,
    /// Name the browser chose (extension downloads); otherwise the server's.
    pub filename: Option<String>,
    #[serde(default)]
    pub headers: Headers,
    /// 1–32; defaults to the `connections` setting.
    pub connections: Option<u64>,
    pub category: Option<String>,
    /// Add paused instead of queued.
    #[serde(default)]
    pub paused: bool,
}

/// A chunk of a download that isn't running: its range and the bytes in its part file.
#[derive(Serialize)]
pub struct ChunkInfo {
    idx: u32,
    start: u64,
    end: Option<u64>,
    done: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub dir: String,
    pub connections: u64,
    pub max_active: usize,
    /// Retry failed downloads by themselves, without limit (errors a retry can't fix still fail).
    pub auto_retry: bool,
    /// UI state (theme, pane sizes, last tab), owned by the frontend.
    pub ui: serde_json::Value,
}

/// One entry of the `jobs-progress` batch.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    id: i64,
    /// downloading | processing | merging | retrying
    status: &'static str,
    percent: f64,
    done: u64,
    total: Option<u64>,
    speed: String,
    eta: String,
    /// Plain files on the SDL engine.
    chunks: Vec<ChunkProgress>,
    /// Media on the SDL engine: one entry per stream (video, audio).
    parts: Vec<PartProgress>,
    /// Media on yt-dlp (HLS / DASH): fragment (index, count).
    fragments: Option<(u64, u64)>,
    retry: Option<RetryInfo>,
}

#[derive(Serialize)]
struct PartProgress {
    label: String,
    total: Option<u64>,
    done: u64,
    chunks: Vec<ChunkProgress>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RetryInfo {
    /// How many attempts failed so far.
    attempt: u32,
    in_secs: u64,
    error: String,
}

#[derive(Serialize)]
struct ChunkProgress {
    idx: u32,
    start: u64,
    /// None while the size is unknown (single connection, no Content-Length).
    end: Option<u64>,
    done: u64,
    /// bytes/s
    speed: u64,
}

#[derive(Default)]
struct SidecarLive {
    percent: f64,
    speed: String,
    eta: String,
    processing: bool,
    fragments: Option<(u64, u64)>,
}

struct Retry {
    attempt: u32,
    until: Instant,
    error: String,
}

/// What a running job is doing right now, read by the 1 s progress tick.
#[derive(Default)]
struct Live {
    /// SDL engine runs: ("", engine) for a plain file, one per stream ("Video 2160p", "Audio") for media.
    parts: Mutex<Vec<(String, Arc<engine::Live>)>>,
    /// yt-dlp / aria2 runs.
    sidecar: Mutex<SidecarLive>,
    /// ffmpeg is joining the media streams.
    joining: AtomicBool,
    /// Waiting before the next attempt.
    retry: Mutex<Option<Retry>>,
}

impl Live {
    fn reset(&self) {
        self.parts.lock().unwrap().clear();
        *self.sidecar.lock().unwrap() = SidecarLive::default();
        self.joining.store(false, Relaxed);
    }
}

struct Running {
    stop: Arc<Notify>,
    /// Resolves to true when the job ended because it was stopped.
    handle: tauri::async_runtime::JoinHandle<bool>,
    live: Arc<Live>,
}

/// Errors another attempt can't fix: they fail at once instead of retrying.
const FATAL: [&str; 13] = [
    "only http",
    "absolute path",
    "not enough free space",
    "no space left",
    "(os error 112)",
    "access is denied",
    "permission denied",
    "video unavailable",
    "private video",
    "sign in to confirm",
    "http 404",
    "error 404",
    "unsupported url",
];

fn retryable(e: &Error) -> bool {
    match e {
        // plain-file 403 / 410: the link needs refreshing by hand (media links refresh themselves)
        Error::Stopped | Error::Expired => false,
        Error::Other(m) => {
            let m = m.to_lowercase();
            !FATAL.iter().any(|f| m.contains(f))
        }
    }
}

/// 2 s, 4 s, 8 s … 60 s
fn retry_delay(step: u32) -> Duration {
    Duration::from_secs(2u64.saturating_pow(step.clamp(1, 6)).min(60))
}

pub struct Jobs {
    app: AppHandle,
    db: Db,
    temp_root: PathBuf,
    running: Mutex<HashMap<i64, Running>>,
}

fn file_name(path: &str) -> Option<String> {
    Path::new(path).file_name().map(|n| n.to_string_lossy().into())
}

fn human(n: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < units.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 { format!("{n} B") } else { format!("{v:.1} {}", units[u]) }
}

fn clock(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02}") }
}

impl Jobs {
    pub fn new(app: AppHandle, db: Db, temp_root: PathBuf) -> Arc<Self> {
        Arc::new(Jobs { app, db, temp_root, running: Mutex::new(HashMap::new()) })
    }

    /// Restore on launch: interrupted downloads are queued again; then fill the slots.
    pub fn start(self: &Arc<Self>) -> Result<(), String> {
        self.db.restore()?;
        self.schedule();
        self.spawn_ticker();
        Ok(())
    }

    fn running(&self) -> std::sync::MutexGuard<'_, HashMap<i64, Running>> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn row(&self, id: i64) -> Result<Download, String> {
        self.db.get(id)?.ok_or_else(|| format!("No download {id}"))
    }

    fn emit_row(&self, id: i64) {
        if let Ok(Some(d)) = self.db.get(id) {
            let _ = self.app.emit("job-updated", d);
        }
    }

    fn temp_dir(&self, id: i64) -> PathBuf {
        self.temp_root.join(format!("{id}.sdl"))
    }

    // ---- settings -------------------------------------------------------------------------

    pub fn settings(&self) -> Result<Settings, String> {
        let dir = match self.db.setting("dir").and_then(|v| v.as_str().map(String::from)) {
            Some(d) => d,
            None => self.app.path().download_dir().map_err(|e| e.to_string())?.join("SDL").to_string_lossy().into(),
        };
        let connections = self.db.setting("connections").and_then(|v| v.as_u64()).unwrap_or(DEFAULT_CONNECTIONS);
        let ui = self.db.setting("ui").unwrap_or_else(|| serde_json::json!({}));
        Ok(Settings { dir, connections, max_active: self.db.max_active(), auto_retry: self.auto_retry(), ui })
    }

    fn auto_retry(&self) -> bool {
        self.db.setting("autoRetry").and_then(|v| v.as_bool()).unwrap_or(true)
    }

    pub fn set_setting(self: &Arc<Self>, key: &str, value: serde_json::Value) -> Result<(), String> {
        match key {
            "dir" => {
                let dir = value.as_str().filter(|d| Path::new(d).is_absolute()).ok_or("Download folder must be an absolute path")?;
                self.db.set_setting(key, &dir.into())
            }
            "connections" => {
                let n = value.as_u64().filter(|n| (1..=32).contains(n)).ok_or("Connections must be 1–32")?;
                self.db.set_setting(key, &n.into())
            }
            "maxActive" => {
                let n = value.as_i64().filter(|n| (1..=100).contains(n)).ok_or("Max active must be 1–100")?;
                self.db.set_max_active(n)?;
                self.schedule();
                Ok(())
            }
            "autoRetry" => {
                let on = value.as_bool().ok_or("Auto-retry must be true or false")?;
                self.db.set_setting(key, &on.into())
            }
            "ui" => {
                if !value.is_object() || value.to_string().len() > 8192 {
                    return Err("UI settings must be a small JSON object".into());
                }
                self.db.set_setting(key, &value)
            }
            _ => Err(format!("Unknown setting {key}")),
        }
    }

    // ---- commands -------------------------------------------------------------------------

    pub fn list(&self) -> Result<Vec<Download>, String> {
        self.db.list()
    }

    /// Routing (implementation-plan §3.0): media -> yt-dlp, http(s) files -> SDL engine, FTP / SFTP -> aria2.
    pub fn add(self: &Arc<Self>, req: AddRequest) -> Result<Download, String> {
        let url = resolver::validate_url(&req.url)?;
        req.headers.validate()?;
        let settings = self.settings()?;
        let connections = req.connections.unwrap_or(settings.connections);
        if !(1..=32).contains(&connections) {
            return Err("Connections must be 1–32".into());
        }
        let category = req.category.as_deref().filter(|c| CATEGORIES.contains(c));
        let dir = req.dir.unwrap_or(settings.dir);
        downloader::prepare_dir(&dir)?;
        let http = url.to_ascii_lowercase().starts_with("http");
        let engine = match req.kind {
            Kind::Media => "ytdlp",
            Kind::File if http => "sdl",
            Kind::File => "aria2",
        };
        let filename = req.filename.as_deref().filter(|_| engine == "sdl").map(engine::sanitize_filename);
        let row = self.db.insert(New {
            url,
            engine,
            format_id: &req.format_id,
            dir: &dir,
            filename: filename.as_deref(),
            connections: connections as i64,
            headers: &req.headers,
            category,
            paused: req.paused,
        })?;
        self.schedule();
        self.row(row.id)
    }

    pub async fn pause(self: &Arc<Self>, id: i64) -> Result<(), String> {
        match self.row(id)?.status.as_str() {
            "active" | "merging" => {
                if self.stop(id).await == Some(true) {
                    self.db.set_status(id, "paused", None)?;
                }
            }
            "queued" => self.db.set_status(id, "paused", None)?,
            _ => return Ok(()),
        }
        self.emit_row(id);
        Ok(())
    }

    /// Paused or failed -> queued. For the SDL engine the part files are kept, so it continues.
    pub fn resume(self: &Arc<Self>, id: i64) -> Result<(), String> {
        if matches!(self.row(id)?.status.as_str(), "paused" | "failed") {
            self.db.set_status(id, "queued", None)?;
            self.emit_row(id);
            self.schedule();
        }
        Ok(())
    }

    pub fn retry(self: &Arc<Self>, id: i64) -> Result<(), String> {
        if self.row(id)?.status == "failed" {
            self.resume(id)?;
        }
        Ok(())
    }

    pub async fn pause_all(self: &Arc<Self>) -> Result<(), String> {
        for d in self.db.list()? {
            if matches!(d.status.as_str(), "active" | "merging" | "queued") {
                self.pause(d.id).await?;
            }
        }
        Ok(())
    }

    pub fn resume_all(self: &Arc<Self>) -> Result<(), String> {
        for d in self.db.list()? {
            if d.status == "paused" {
                self.resume(d.id)?;
            }
        }
        Ok(())
    }

    /// New link for a failed or paused download (expired links). The engine keeps the part files
    /// only if the server reports the same size and validator.
    pub fn refresh_url(self: &Arc<Self>, id: i64, url: &str) -> Result<(), String> {
        let url = resolver::validate_url(url)?;
        if !matches!(self.row(id)?.status.as_str(), "failed" | "paused") {
            return Err("Pause the download before changing its link".into());
        }
        self.db.set_url(id, url)?;
        self.resume(id)
    }

    /// Chunk table with part file sizes, for the Chunks tab of a download that isn't running.
    pub fn chunks(&self, id: i64) -> Result<Vec<ChunkInfo>, String> {
        if self.row(id)?.engine != "sdl" {
            return Ok(Vec::new());
        }
        let temp = self.temp_dir(id);
        Ok(self
            .db
            .chunks(id, 0)?
            .into_iter()
            .map(|r| {
                let on_disk = std::fs::metadata(engine::part_path(&temp, r.idx)).map_or(0, |m| m.len());
                let end = (r.end != UNKNOWN_END).then_some(r.end);
                ChunkInfo { idx: r.idx, start: r.start, end, done: end.map_or(on_disk, |_| on_disk.min(r.len())) }
            })
            .collect())
    }

    /// Every failed attempt, retry and fallback, oldest first: (unix time, message).
    pub fn log(&self, id: i64) -> Result<Vec<(i64, String)>, String> {
        self.db.events(id)
    }

    /// The finished file, or the folder while the download isn't done.
    pub fn path_of(&self, id: i64) -> Result<(PathBuf, bool), String> {
        let row = self.row(id)?;
        match row.filename.as_deref().filter(|_| row.status == "done") {
            Some(f) => Ok((Path::new(&row.dir).join(f), true)),
            None => Ok((PathBuf::from(&row.dir), false)),
        }
    }

    /// Stop and throw away the partial data; the row stays as failed "Canceled" (retry starts over).
    pub async fn cancel(self: &Arc<Self>, id: i64) -> Result<(), String> {
        if self.row(id)?.status == "done" || self.stop(id).await == Some(false) {
            return Ok(());
        }
        self.remove_partial(&self.row(id)?);
        self.db.clear_chunks(id)?;
        self.db.set_progress(id, 0)?;
        self.db.set_status(id, "failed", Some("Canceled"))?;
        self.emit_row(id);
        Ok(())
    }

    pub async fn delete(self: &Arc<Self>, id: i64, with_file: bool) -> Result<(), String> {
        self.row(id)?;
        self.stop(id).await;
        let row = self.row(id)?;
        if row.status == "done" {
            if let Some(f) = row.filename.as_deref().filter(|_| with_file) {
                let _ = std::fs::remove_file(Path::new(&row.dir).join(f));
            }
        } else {
            self.remove_partial(&row);
        }
        self.db.delete(id)?;
        let _ = self.app.emit("job-removed", id);
        Ok(())
    }

    /// The part folder (plain files, media streams). Sidecars: their `.part` / `.ytdl` files, and an
    /// aria2 file with its control file.
    fn remove_partial(&self, row: &Download) {
        let _ = std::fs::remove_dir_all(self.temp_dir(row.id));
        if row.engine == "sdl" {
            return;
        }
        let Some(f) = &row.filename else { return };
        let base = Path::new(&row.dir).join(f);
        let with = |ext: &str| PathBuf::from(format!("{}{ext}", base.display()));
        let _ = std::fs::remove_file(with(".part"));
        let _ = std::fs::remove_file(with(".ytdl"));
        if with(".aria2").exists() {
            let _ = std::fs::remove_file(with(".aria2"));
            let _ = std::fs::remove_file(&base);
        }
    }

    // ---- queue ----------------------------------------------------------------------------

    /// Ask a running job to stop and wait until it has. Some(true) = it stopped, Some(false) = it
    /// finished on its own first, None = it wasn't running.
    async fn stop(&self, id: i64) -> Option<bool> {
        let r = self.running().remove(&id)?;
        r.stop.notify_one();
        Some(r.handle.await.unwrap_or(true))
    }

    fn schedule(self: &Arc<Self>) {
        let max = self.db.max_active();
        let mut running = self.running();
        if running.len() >= max {
            return;
        }
        let Ok(queued) = self.db.queued() else { return };
        for row in queued {
            if running.len() >= max {
                break;
            }
            if !running.contains_key(&row.id) {
                self.launch(row, &mut running);
            }
        }
    }

    /// Called with the `running` lock held, so the task can't finish before it is registered.
    fn launch(self: &Arc<Self>, row: Download, running: &mut HashMap<i64, Running>) {
        let id = row.id;
        let _ = self.db.set_status(id, "active", None);
        self.emit_row(id);
        let stop = Arc::new(Notify::new());
        let live = Arc::new(Live::default());
        let (this, stop2, live2) = (self.clone(), stop.clone(), live.clone());
        let handle = tauri::async_runtime::spawn(async move { this.work(row, stop2, live2).await });
        running.insert(id, Running { stop, handle, live });
    }

    /// Run the download; when it fails with an error a retry can fix, wait (2 s … 60 s) and run it
    /// again, without limit. Each run resumes from the part files. Pause / Remove end the wait.
    async fn work(self: Arc<Self>, row: Download, stop: Arc<Notify>, live: Arc<Live>) -> bool {
        let id = row.id;
        let (mut failures, mut step) = (0u32, 0u32);
        let result = loop {
            let cur = self.db.get(id).ok().flatten().unwrap_or_else(|| row.clone());
            let started = Instant::now();
            let e = match self.run_once(&cur, &live, &stop).await {
                Err(e) if !matches!(e, Error::Stopped) => e,
                r => break r,
            };
            failures += 1;
            self.event(id, &format!("Attempt {failures} failed: {e}"));
            if !retryable(&e) || !self.auto_retry() {
                break Err(e);
            }
            // a run that got going before failing starts the backoff over
            step = if started.elapsed() >= Duration::from_secs(60) { 1 } else { step + 1 };
            let wait = retry_delay(step);
            self.event(id, &format!("Retrying in {} s", wait.as_secs()));
            live.reset();
            *live.retry.lock().unwrap() = Some(Retry { attempt: failures, until: Instant::now() + wait, error: e.to_string() });
            let stopped = tokio::select! {
                _ = tokio::time::sleep(wait) => false,
                _ = stop.notified() => true,
            };
            *live.retry.lock().unwrap() = None;
            if stopped {
                break Err(Error::Stopped);
            }
        };
        // unregister before writing the final status, so a retry can't race this task
        self.running().remove(&id);
        let stopped = matches!(result, Err(Error::Stopped));
        let saved = match result {
            Ok(path) => {
                if path.is_file() {
                    if let Some(name) = file_name(&path.to_string_lossy()) {
                        let _ = self.db.set_filename(id, &name);
                    }
                }
                if let Ok(Some(t)) = self.db.get(id).map(|d| d.and_then(|d| d.total_bytes)) {
                    let _ = self.db.set_progress(id, t as u64);
                }
                self.db.set_status(id, "done", None)
            }
            Err(Error::Stopped) => Ok(()),
            Err(e) => self.db.set_status(id, "failed", Some(&e.to_string())),
        };
        if let Err(e) = saved {
            eprintln!("job {id}: {e}");
        }
        if !stopped {
            self.emit_row(id);
        }
        self.schedule();
        stopped
    }

    fn event(&self, id: i64, msg: &str) {
        if let Err(e) = self.db.add_event(id, msg) {
            eprintln!("job {id}: {e}");
        }
    }

    async fn run_once(&self, row: &Download, live: &Live, stop: &Notify) -> Result<PathBuf, Error> {
        match row.engine.as_str() {
            "sdl" => {
                let l = Arc::new(engine::Live::default());
                *live.parts.lock().unwrap() = vec![(String::new(), l.clone())];
                self.run_engine(row, &l, stop).await
            }
            // mp3 needs yt-dlp's audio conversion
            "ytdlp" if !row.format_id.as_deref().unwrap_or("").starts_with("mp3:") => self.run_media(row, live, stop).await,
            _ => self.run_sidecar(row, live, stop).await,
        }
    }

    async fn run_engine(&self, row: &Download, live: &engine::Live, stop: &Notify) -> Result<PathBuf, Error> {
        let id = row.id;
        let chunks = self.db.chunks(id, 0)?;
        let saved = match (row.resumable, row.total_bytes) {
            (Some(true), Some(total)) if !chunks.is_empty() => {
                Some(engine::Saved { total: total as u64, validator: row.validator.clone(), chunks })
            }
            _ => None,
        };
        let job = engine::Job {
            url: row.url.clone(),
            headers: row.headers.clone(),
            extra_headers: Vec::new(),
            dir: PathBuf::from(&row.dir),
            temp: self.temp_dir(id),
            filename: row.filename.clone(),
            config: engine::Config {
                connections: row.connections.unwrap_or(DEFAULT_CONNECTIONS as i64) as usize,
                min_chunk: engine::MIN_CHUNK,
                retries: engine::RETRIES,
                max_request: None,
            },
            saved,
        };
        let on = |e: engine::Event| {
            let r = match e {
                engine::Event::Probed { total, filename, resumable, validator } => {
                    let r = self.db.set_probe(id, total, &filename, resumable, validator.as_deref());
                    self.emit_row(id);
                    r
                }
                engine::Event::Chunks(table) => self.db.set_chunks(id, 0, &table),
                engine::Event::Merging => {
                    let r = self.db.set_status(id, "merging", None);
                    self.emit_row(id);
                    r
                }
            };
            if let Err(e) = r {
                eprintln!("job {id}: {e}");
            }
        };
        engine::run(job, live, &on, stop).await
    }

    async fn run_sidecar(&self, row: &Download, live: &Live, stop: &Notify) -> Result<PathBuf, Error> {
        let live = &live.sidecar;
        let req = downloader::Request {
            url: row.url.clone(),
            kind: if row.engine == "ytdlp" { Kind::Media } else { Kind::File },
            format_id: row.format_id.clone().unwrap_or_default(),
            dir: row.dir.clone(),
            headers: row.headers.clone(),
        };
        let on = |u: Update| match u {
            Update::Progress { percent, speed, eta, fragments } => {
                *live.lock().unwrap() = SidecarLive { percent, speed, eta, processing: false, fragments };
            }
            Update::Processing => {
                let mut l = live.lock().unwrap();
                l.processing = true;
                l.percent = 100.0;
            }
            Update::Saved(path) => {
                if let Some(name) = file_name(&path) {
                    let _ = self.db.set_filename(row.id, &name);
                }
            }
            Update::Error(_) => {}
        };
        downloader::run(&self.app, &req, stop, &on).await.map(PathBuf::from)
    }

    /// The streams of the chosen format, from yt-dlp's `-J` (cached 10 min unless `fresh`).
    async fn media_plan(&self, row: &Download, fresh: bool) -> Result<media::Plan, String> {
        let format = row.format_id.as_deref().unwrap_or("bestvideo*+bestaudio/best");
        // Analyze ran yt-dlp a moment ago: pick the streams from that, no second run
        if let Some(v) = resolver::cached_json(&row.url).filter(|_| !fresh).and_then(|v| media::select(&v, format)) {
            return media::pick_streams(&v);
        }
        let v = resolver::ytdlp_json(&self.app, &row.url, &row.headers, Some(format), fresh).await?;
        media::pick_streams(&v)
    }

    /// Media the IDM way: every stream (video, audio) on the chunk engine at once, then ffmpeg joins
    /// them. Anything yt-dlp must download itself (HLS / DASH, live, setup errors) falls back to it.
    async fn run_media(&self, row: &Download, live: &Live, stop: &Notify) -> Result<PathBuf, Error> {
        let id = row.id;
        let plan = tokio::select! {
            p = self.media_plan(row, false) => p,
            _ = stop.notified() => return Err(Error::Stopped),
        };
        let plan = match plan {
            Ok(p) => p,
            Err(why) => {
                self.event(id, &format!("Downloading with yt-dlp ({why})"));
                return self.run_sidecar(row, live, stop).await;
            }
        };
        if row.filename.as_deref() != Some(plan.filename.as_str()) {
            let _ = self.db.set_filename(id, &plan.filename);
            self.emit_row(id);
        }
        let lives: Vec<Arc<engine::Live>> = plan.streams.iter().map(|_| Default::default()).collect();
        *live.parts.lock().unwrap() = plan.streams.iter().map(|s| s.label.clone()).zip(lives.iter().cloned()).collect();
        let stops: Vec<Notify> = plan.streams.iter().map(|_| Notify::new()).collect();
        let all = futures_util::future::join_all(plan.streams.iter().enumerate().map(|(p, s)| {
            let (lives, stops) = (&lives, &stops);
            async move {
                let r = self.run_stream(row, p as u32, s, &lives[p], &stops[p]).await;
                // one stream failed: stop the others too (they keep their part files)
                if r.is_err() {
                    stops.iter().for_each(Notify::notify_one);
                }
                r
            }
        }));
        tokio::pin!(all);
        let results = tokio::select! {
            r = &mut all => r,
            _ = stop.notified() => {
                stops.iter().for_each(Notify::notify_one);
                all.await
            }
        };
        let mut files = Vec::new();
        let mut stopped = false;
        for r in results {
            match r {
                Ok(f) => files.push(f),
                Err(Error::Stopped) => stopped = true,
                Err(e) => return Err(e),
            }
        }
        if stopped {
            return Err(Error::Stopped);
        }
        live.joining.store(true, Relaxed);
        let _ = self.db.set_status(id, "merging", None);
        self.emit_row(id);
        let out = media::join(&self.app, &files, Path::new(&row.dir), &plan.filename).await?;
        let _ = std::fs::remove_dir_all(self.temp_dir(id));
        Ok(out)
    }

    /// One media stream to `<temp>/<id>.sdl/stream<p>.<ext>`. Resumes from its part files; when the
    /// link expires (403) a fresh one comes from yt-dlp and the download continues if the size matches.
    async fn run_stream(&self, row: &Download, p: u32, s: &media::Stream, live: &engine::Live, stop: &Notify) -> Result<PathBuf, Error> {
        let id = row.id;
        let base = self.temp_dir(id);
        let name = format!("stream{p}.{}", s.ext);
        let out = base.join(&name);
        let known = self.db.part(id, p)?.filter(|k| k.format_id == s.format_id);
        // finished on an earlier attempt
        if let (Ok(m), Some(t)) = (std::fs::metadata(&out), known.as_ref().and_then(|k| k.total)) {
            if m.len() == t {
                return Ok(out);
            }
        }
        let _ = std::fs::remove_file(&out);
        if known.is_none() {
            self.db.set_chunks(id, p, &[])?;
        }
        let mut url = s.url.clone();
        let mut refreshes = 0;
        loop {
            let chunks = self.db.chunks(id, p)?;
            let saved = self.db.part(id, p)?.filter(|k| k.format_id == s.format_id && !chunks.is_empty()).and_then(|k| {
                Some(engine::Saved { total: k.total?, validator: k.validator, chunks: chunks.clone() })
            });
            let job = engine::Job {
                url: url.clone(),
                headers: row.headers.clone(),
                extra_headers: s.headers.clone(),
                dir: base.clone(),
                temp: base.join(format!("p{p}")),
                filename: Some(name.clone()),
                config: engine::Config {
                    connections: row.connections.unwrap_or(DEFAULT_CONNECTIONS as i64) as usize,
                    min_chunk: engine::MIN_CHUNK,
                    retries: engine::RETRIES,
                    max_request: Some(media::MAX_REQUEST),
                },
                saved,
            };
            let on = |e: engine::Event| {
                let r = match e {
                    engine::Event::Probed { total, validator, .. } => {
                        self.db.set_part(id, p, &Part { format_id: s.format_id.clone(), total, validator })
                    }
                    engine::Event::Chunks(t) => self.db.set_chunks(id, p, &t),
                    engine::Event::Merging => Ok(()),
                };
                if let Err(e) = r {
                    eprintln!("job {id}: {e}");
                }
            };
            match engine::run(job, live, &on, stop).await {
                Err(Error::Expired) if refreshes < 3 => {
                    refreshes += 1;
                    self.event(id, &format!("{} link expired; asking yt-dlp for a fresh one", s.label));
                    let plan = self.media_plan(row, true).await?;
                    let fresh = plan.streams.into_iter().find(|f| f.format_id == s.format_id && f.filesize == s.filesize);
                    url = fresh.ok_or_else(|| format!("{} changed on the server", s.label))?.url;
                }
                r => return r,
            }
        }
    }

    // ---- progress -------------------------------------------------------------------------

    /// One `jobs-progress` event per second with every running job; chunk speed = bytes since the last tick.
    fn spawn_ticker(self: &Arc<Self>) {
        let this = self.clone();
        tauri::async_runtime::spawn(async move {
            let mut prev: HashMap<(i64, usize, u32), u64> = HashMap::new();
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            loop {
                tick.tick().await;
                let lives: Vec<(i64, Arc<Live>)> = this.running().iter().map(|(id, r)| (*id, r.live.clone())).collect();
                let mut seen = HashMap::new();
                let batch: Vec<Progress> = lives
                    .into_iter()
                    .map(|(id, live)| {
                        let p = progress(id, &live, &prev, &mut seen);
                        if p.done > 0 {
                            let _ = this.db.set_progress(id, p.done);
                        }
                        p
                    })
                    .collect();
                prev = seen;
                if let Some(tray) = this.app.tray_by_id("main") {
                    let _ = tray.set_tooltip(Some(format!("SDL — {} active", batch.len())));
                }
                if !batch.is_empty() {
                    let _ = this.app.emit("jobs-progress", &batch);
                }
            }
        });
    }
}

type Seen = HashMap<(i64, usize, u32), u64>;

/// Chunks of one engine run; speed = bytes since the last tick. Returns (chunks, done, total, speed).
fn chunk_progress(id: i64, part: usize, l: &engine::Live, prev: &Seen, seen: &mut Seen) -> (Vec<ChunkProgress>, u64, Option<u64>, u64) {
    let snap = l.snapshot();
    let streamed = snap.iter().any(|(r, _)| r.end == UNKNOWN_END);
    // the chunk table tiles the file, so the sizes add up to the total
    let total = (!streamed && !snap.is_empty()).then(|| snap.iter().map(|(r, _)| r.len()).sum::<u64>());
    let (mut done, mut speed) = (0, 0);
    let chunks = snap
        .iter()
        .map(|&(r, d)| {
            let s = d.saturating_sub(*prev.get(&(id, part, r.idx)).unwrap_or(&d));
            seen.insert((id, part, r.idx), d);
            done += d;
            speed += s;
            ChunkProgress { idx: r.idx, start: r.start, end: (r.end != UNKNOWN_END).then_some(r.end), done: d, speed: s }
        })
        .collect();
    (chunks, done, total, speed)
}

fn progress(id: i64, live: &Live, prev: &Seen, seen: &mut Seen) -> Progress {
    let retry = live.retry.lock().unwrap().as_ref().map(|r| RetryInfo {
        attempt: r.attempt,
        in_secs: r.until.saturating_duration_since(Instant::now()).as_secs_f64().ceil() as u64,
        error: r.error.clone(),
    });
    let parts = live.parts.lock().unwrap().clone();
    let mut p = Progress {
        id,
        status: if retry.is_some() { "retrying" } else { "downloading" },
        percent: 0.0,
        done: 0,
        total: None,
        speed: String::new(),
        eta: String::new(),
        chunks: Vec::new(),
        parts: Vec::new(),
        fragments: None,
        retry,
    };
    if parts.is_empty() {
        let l = live.sidecar.lock().unwrap();
        if p.retry.is_none() && l.processing {
            p.status = "processing";
        }
        p.percent = l.percent;
        p.speed = l.speed.clone();
        p.eta = l.eta.clone();
        p.fragments = l.fragments;
        return p;
    }
    let (mut speed, mut all_known) = (0, true);
    let mut total = 0;
    for (i, (label, l)) in parts.iter().enumerate() {
        let (chunks, done, t, s) = chunk_progress(id, i, l, prev, seen);
        p.done += done;
        speed += s;
        all_known &= t.is_some();
        total += t.unwrap_or(0);
        if p.retry.is_none() && l.merging.load(Relaxed) && label.is_empty() {
            p.status = "merging";
        }
        if label.is_empty() {
            p.chunks = chunks;
        } else {
            p.parts.push(PartProgress { label: label.clone(), total: t, done, chunks });
        }
    }
    if p.retry.is_none() && live.joining.load(Relaxed) {
        p.status = "merging";
    }
    p.total = all_known.then_some(total);
    p.percent = p.total.filter(|t| *t > 0).map_or(0.0, |t| p.done as f64 * 100.0 / t as f64);
    p.speed = format!("{}/s", human(speed));
    if let Some(t) = p.total.filter(|_| speed > 0) {
        p.eta = clock(t.saturating_sub(p.done) / speed);
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_classification() {
        let other = |m: &str| Error::Other(m.into());
        for m in [
            "ERROR: unable to download video data: HTTP Error 403: Forbidden",
            "ERROR: [download] Got error: The read operation timed out",
            "Connection closed early",
            "yt-dlp failed: fragment 12 not found",
            "part-00 is short: 4040 of 5000 bytes",
        ] {
            assert!(retryable(&other(m)), "{m}");
        }
        for m in [
            "Only http, https, ftp and sftp URLs are supported",
            "Download folder must be an absolute path",
            "Not enough free space to merge: need 5 bytes, 1 free",
            "Can't write part file: There is not enough space on the disk. (os error 112)",
            "Can't write part file: Access is denied. (os error 5)",
            "ERROR: [youtube] abc: Video unavailable",
            "ERROR: [youtube] abc: Private video. Sign in if you've been granted access",
            "ERROR: [youtube] abc: Sign in to confirm you're not a bot",
            "Server answered HTTP 404 Not Found",
            "ERROR: Unsupported URL: https://example.com",
        ] {
            assert!(!retryable(&other(m)), "{m}");
        }
        assert!(!retryable(&Error::Expired), "plain-file 403 / 410 needs Refresh URL");
        assert!(!retryable(&Error::Stopped));
    }

    #[test]
    fn retry_backoff_doubles_to_a_minute() {
        let secs: Vec<u64> = (1..=8).map(|n| retry_delay(n).as_secs()).collect();
        assert_eq!(secs, [2, 4, 8, 16, 32, 60, 60, 60]);
        assert_eq!(retry_delay(0).as_secs(), 2);
    }

    #[test]
    fn formats_speed_and_eta() {
        assert_eq!(human(512), "512 B");
        assert_eq!(human(3 * 1024 * 1024 / 2), "1.5 MB");
        assert_eq!(clock(65), "01:05");
        assert_eq!(clock(3725), "1:02:05");
    }
}

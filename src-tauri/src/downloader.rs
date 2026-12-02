use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri_plugin_shell::{
    process::{CommandChild, CommandEvent},
    ShellExt,
};
use tokio::sync::Notify;

use crate::engine::Error;
use crate::resolver::{self, Headers, Kind};

/// One sidecar job: yt-dlp for media, aria2 for FTP / SFTP.
pub struct Request {
    pub url: String,
    pub kind: Kind,
    pub format_id: String,
    pub dir: String,
    pub headers: Headers,
}

/// Bundled sidecars sit next to the app executable (dev and installed builds alike).
fn sidecar_dir() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    exe.parent().map(|p| p.to_path_buf()).ok_or_else(|| "no exe dir".into())
}

/// The folder comes from the UI's picker; it must be absolute and is created if missing.
pub fn prepare_dir(dir: &str) -> Result<PathBuf, String> {
    let dir = Path::new(dir);
    if !dir.is_absolute() {
        return Err("Download folder must be an absolute path".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("Can't use folder {}: {e}", dir.display()))?;
    Ok(dir.to_path_buf())
}

/// What one line of engine output means.
pub enum Update {
    /// `fragments`: (index, count) when yt-dlp downloads a fragmented stream (HLS / DASH).
    Progress { percent: f64, speed: String, eta: String, fragments: Option<(u64, u64)> },
    Processing,
    /// Output file (last one wins: yt-dlp names format files first, then the merged file).
    Saved(String),
    Error(String),
}

fn ytdlp_args(req: &Request, url: &str, dir: &Path) -> Result<Vec<String>, String> {
    let template = dir.join("%(title)s.%(ext)s");
    let mp3_kbps = req.format_id.strip_prefix("mp3:").filter(|k| k.parse::<u16>().is_ok());
    let format = if mp3_kbps.is_some() { "bestaudio/best" } else { req.format_id.as_str() };
    let mut a: Vec<String> = [
        "-f", format,
        "--newline",
        "--no-playlist",
        "--concurrent-fragments", "16",
        // YouTube fragments fail with 403 / timeouts now and then: keep retrying with backoff
        "--retries", "infinite",
        "--fragment-retries", "infinite",
        "--retry-sleep", "http:exp=1:30",
        "--retry-sleep", "fragment:exp=1:30",
        "--socket-timeout", "30",
        "--merge-output-format", "mp4",
        "--progress-template", "download:SDM|%(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s|%(progress.fragment_index)s|%(progress.fragment_count)s",
        "--progress-template", "postprocess:SDMPP|%(progress.postprocessor)s",
    ]
    .map(String::from)
    .to_vec();
    if let Some(kbps) = mp3_kbps {
        a.extend(["-x".into(), "--audio-format".into(), "mp3".into(), "--audio-quality".into(), format!("{kbps}K")]);
    }
    a.extend(["-o".into(), template.to_string_lossy().into()]);
    a.extend(["--ffmpeg-location".into(), sidecar_dir()?.to_string_lossy().into()]);
    a.extend(req.headers.ytdlp_args());
    a.extend(["--".into(), url.into()]);
    Ok(a)
}

// SDM| 42.3%|  2.00MiB/s|00:03|12|240   |   SDMPP|Merger   |   ERROR: ...   (fragments "NA" when not fragmented)
fn parse_ytdlp(line: &str) -> Option<Update> {
    let mut parts = line.split('|');
    match parts.next()? {
        "SDM" => Some(Update::Progress {
            percent: parts.next()?.trim().trim_end_matches('%').parse().unwrap_or(0.0),
            speed: parts.next().unwrap_or("").trim().into(),
            eta: parts.next().unwrap_or("").trim().into(),
            fragments: parts.next().and_then(|i| i.trim().parse().ok()).zip(parts.next().and_then(|n| n.trim().parse().ok())),
        }),
        "SDMPP" => Some(Update::Processing),
        l if l.starts_with("ERROR:") => Some(Update::Error(l.into())),
        l => ytdlp_file(l).map(|f| Update::Saved(f.into())),
    }
}

// [download] Destination: C:\x\a.f137.mp4   |   [Merger] Merging formats into "C:\x\a.mp4"
// [ExtractAudio] Destination: C:\x\a.mp3     |   [download] C:\x\a.mp4 has already been downloaded
fn ytdlp_file(line: &str) -> Option<&str> {
    line.strip_prefix("[download] Destination: ")
        .or_else(|| line.strip_prefix("[ExtractAudio] Destination: "))
        .or_else(|| line.strip_prefix("[Merger] Merging formats into ").map(|f| f.trim_matches('"')))
        .or_else(|| line.strip_prefix("[download] ")?.strip_suffix(" has already been downloaded"))
}

fn aria2_args(req: &Request, url: &str, dir: &Path) -> Vec<String> {
    let mut a: Vec<String> = [
        "--max-connection-per-server=16",
        "--split=16",
        "--min-split-size=1M",
        "--file-allocation=none",
        "--auto-file-renaming=true",
        "--content-disposition-default-utf8=true",
        "--summary-interval=1",
        "--console-log-level=notice",
        "--download-result=hide",
        "--enable-color=false",
    ]
    .map(String::from)
    .to_vec();
    a.push(format!("--dir={}", dir.to_string_lossy()));
    a.extend(req.headers.aria2_args());
    a.extend(["--".into(), url.into()]);
    a
}

// [#97f71e 5.5MiB/10MiB(55%) CN:7 DL:3.4MiB ETA:1s]
// 10/31 13:05:51 [NOTICE] Download complete: C:/.../10Mb.dat
// 10/31 13:05:46 [ERROR] CUID#7 - Download aborted. URI=...
fn parse_aria2(line: &str) -> Option<Update> {
    if let Some(stats) = line.strip_prefix("[#").and_then(|l| l.strip_suffix(']')) {
        let mut percent = 0.0;
        let (mut speed, mut eta) = (String::new(), String::new());
        for tok in stats.split_whitespace().skip(1) {
            if let Some(v) = tok.strip_prefix("DL:") {
                speed = format!("{v}/s");
            } else if let Some(v) = tok.strip_prefix("ETA:") {
                eta = v.into();
            } else if let Some((_, p)) = tok.split_once('(') {
                percent = p.trim_end_matches(")").trim_end_matches('%').parse().unwrap_or(0.0);
            }
        }
        return Some(Update::Progress { percent, speed, eta, fragments: None });
    }
    if let Some((_, path)) = line.split_once("[NOTICE] Download complete: ") {
        return Some(Update::Saved(path.trim().into()));
    }
    if let Some((_, msg)) = line.split_once("[ERROR] ") {
        return Some(Update::Error(msg.trim().into()));
    }
    if line.starts_with("Exception:") || line.contains("errorCode=") {
        return Some(Update::Error(line.trim().into()));
    }
    None
}

/// Kill the sidecar and its children (yt-dlp runs ffmpeg; the PyInstaller exe runs a second process).
fn kill_tree(child: CommandChild) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let pid = child.pid().to_string();
        let killed = std::process::Command::new("taskkill")
            .args(["/PID", &pid, "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .is_ok_and(|s| s.success());
        if killed {
            return;
        }
    }
    let _ = child.kill();
}

/// Media: yt-dlp with parallel fragments. FTP / SFTP: aria2 (resumes via .aria2 control file).
/// Pause = `stop`: the process is killed; running it again with the same args continues the files.
/// Returns the saved path.
pub async fn run(app: &tauri::AppHandle, req: &Request, stop: &Notify, on: &(dyn Fn(Update) + Send + Sync)) -> Result<String, Error> {
    let r = run_once(app, req, stop, on).await;
    // Same as resolver::ytdlp_json: forwarded browser cookies / user agent can leave YouTube with no
    // usable formats. Public media downloads fine without them, so retry once.
    if let Err(Error::Other(m)) = &r {
        if req.kind == Kind::Media && !req.headers.is_empty() && m.contains("Requested format is not available") {
            let plain = Request { url: req.url.clone(), kind: req.kind, format_id: req.format_id.clone(), dir: req.dir.clone(), headers: Headers::default() };
            return run_once(app, &plain, stop, on).await;
        }
    }
    r
}

async fn run_once(app: &tauri::AppHandle, req: &Request, stop: &Notify, on: &(dyn Fn(Update) + Send + Sync)) -> Result<String, Error> {
    let url = resolver::validate_url(&req.url)?;
    req.headers.validate()?;
    let dir = prepare_dir(&req.dir)?;

    let (sidecar, cmd, args, parse): (&str, _, Vec<String>, fn(&str) -> Option<Update>) = match req.kind {
        Kind::Media => ("yt-dlp", resolver::ytdlp(app)?, ytdlp_args(req, url, &dir)?, parse_ytdlp),
        Kind::File => ("aria2c", app.shell().sidecar("aria2c").map_err(|e| e.to_string())?, aria2_args(req, url, &dir), parse_aria2),
    };
    let (mut rx, child) = cmd.args(args).spawn().map_err(|e| e.to_string())?;

    let mut child = Some(child);
    let mut errors: Vec<String> = Vec::new();
    let mut last_line = String::new();
    let mut saved = dir.to_string_lossy().to_string();
    loop {
        let ev = tokio::select! {
            ev = rx.recv() => ev,
            _ = stop.notified() => {
                if let Some(c) = child.take() {
                    kill_tree(c);
                }
                // wait until the process is gone, so a resume never runs two on the same files
                let _ = tokio::time::timeout(Duration::from_secs(5), async { while rx.recv().await.is_some() {} }).await;
                return Err(Error::Stopped);
            }
        };
        let Some(ev) = ev else { break };
        let bytes = match ev {
            CommandEvent::Stdout(b) | CommandEvent::Stderr(b) => b,
            CommandEvent::Terminated(p) => {
                if p.code == Some(0) {
                    return Ok(saved);
                }
                let msg = if errors.is_empty() { format!("{sidecar} failed: {last_line}") } else { errors.join("\n") };
                return Err(Error::Other(msg));
            }
            _ => continue,
        };
        // aria2 separates its live readout with \r
        for line in String::from_utf8_lossy(&bytes).split(['\r', '\n']).map(str::trim).filter(|l| !l.is_empty()) {
            last_line = line.to_string();
            match parse(line) {
                // aria2 reports C:/x/y; components() rebuilds it with native separators
                Some(Update::Saved(path)) => {
                    saved = Path::new(&path).components().collect::<PathBuf>().to_string_lossy().into();
                    on(Update::Saved(saved.clone()));
                }
                Some(Update::Error(msg)) => errors.push(msg),
                Some(u) => on(u),
                None => {}
            }
        }
    }
    Err(Error::Other(format!("{sidecar} exited unexpectedly")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_aria2_readout() {
        let Some(Update::Progress { percent, speed, eta, .. }) = parse_aria2("[#97f71e 5.5MiB/10MiB(55%) CN:7 DL:3.4MiB ETA:1s]") else {
            panic!("no progress")
        };
        assert_eq!((percent, speed.as_str(), eta.as_str()), (55.0, "3.4MiB/s", "1s"));
        assert!(matches!(parse_aria2("[#97f71e 0B/0B CN:1 DL:0B]"), Some(Update::Progress { percent, .. }) if percent == 0.0));
        assert!(matches!(parse_aria2("10/31 13:05:51 [NOTICE] Download complete: C:/x/10Mb.dat"), Some(Update::Saved(p)) if p == "C:/x/10Mb.dat"));
        assert!(matches!(parse_aria2("10/31 13:05:46 [ERROR] CUID#7 - Download aborted."), Some(Update::Error(_))));
        assert!(parse_aria2("FILE: C:/x/10Mb.dat").is_none());
    }

    #[test]
    fn parses_ytdlp_template() {
        assert!(matches!(parse_ytdlp("SDM| 42.3%|  2.00MiB/s|00:03|NA|NA"), Some(Update::Progress { percent, fragments: None, .. }) if percent == 42.3));
        assert!(matches!(parse_ytdlp("SDM| 5.0%|  1.00MiB/s|01:00|12|240"), Some(Update::Progress { fragments: Some((12, 240)), .. })));
        assert!(matches!(parse_ytdlp("SDMPP|Merger"), Some(Update::Processing)));
        assert!(matches!(parse_ytdlp("ERROR: Unsupported URL"), Some(Update::Error(_))));
        assert!(matches!(parse_ytdlp("[download] Destination: C:\\x\\a.f137.mp4"), Some(Update::Saved(p)) if p == "C:\\x\\a.f137.mp4"));
        assert!(matches!(parse_ytdlp("[Merger] Merging formats into \"C:\\x\\a.mp4\""), Some(Update::Saved(p)) if p == "C:\\x\\a.mp4"));
        assert!(matches!(parse_ytdlp("[download] C:\\x\\a.mp4 has already been downloaded"), Some(Update::Saved(p)) if p == "C:\\x\\a.mp4"));
        assert!(parse_ytdlp("[youtube] abc: Downloading webpage").is_none());
    }

    #[test]
    fn validates_inputs() {
        assert!(resolver::validate_url("ftp://ftp.gnu.org/gnu/hello.tar.gz").is_ok());
        assert!(resolver::validate_url("--exec calc").is_err());
        assert!(resolver::validate_url("file:///C:/Windows/win.ini").is_err());
        assert!(resolver::validate_url("https://a.b/x y").is_err());
        let bad = Headers { cookie: Some("a=b\r\nX-Evil: 1".into()), ..Default::default() };
        assert!(bad.validate().is_err());
        assert_eq!(resolver::url_basename("https://store1.gofile.io/download/web/abc/My%20File.zip?x=1"), "My%20File.zip");
        assert_eq!(resolver::url_basename("https://example.com/"), "download");
        assert!(prepare_dir("relative/dir").is_err());
    }

    #[test]
    fn mp3_bitrate_args() {
        let req = |f: &str| Request {
            url: "https://a.b/v".into(),
            kind: Kind::Media,
            format_id: f.into(),
            dir: String::new(),
            headers: Headers::default(),
        };
        let a = ytdlp_args(&req("mp3:128"), "https://a.b/v", Path::new("C:/x")).unwrap();
        assert!(a.windows(2).any(|w| w == ["-f", "bestaudio/best"]));
        assert!(a.windows(2).any(|w| w == ["--audio-quality", "128K"]));
        let v = ytdlp_args(&req("137+bestaudio"), "https://a.b/v", Path::new("C:/x")).unwrap();
        assert!(v.windows(2).any(|w| w == ["-f", "137+bestaudio"]));
        assert!(!v.iter().any(|s| s == "-x"));
    }
}

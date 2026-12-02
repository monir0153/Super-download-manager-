use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri_plugin_shell::ShellExt;

/// yt-dlp's folder build (`yt-dlp_win.zip`, bundled as the `yt-dlp/` resource): it starts in ~0.7 s,
/// where the single-file exe unpacks itself on every run (2–5 s). The path is fixed, never from input.
pub fn ytdlp(app: &tauri::AppHandle) -> Result<tauri_plugin_shell::process::Command, String> {
    use tauri::Manager;
    let exe = app.path().resource_dir().map_err(|e| e.to_string())?.join("yt-dlp").join("yt-dlp.exe");
    if !exe.is_file() {
        return Err(format!("yt-dlp is missing: {}", exe.display()));
    }
    Ok(app.shell().command(exe))
}

/// `-J` results live this long; stream URLs in them expire after hours, so 10 min is safe.
const JSON_TTL: Duration = Duration::from_secs(600);

type JsonCache = Mutex<HashMap<(String, String), (Instant, Arc<Value>)>>;

fn json_cache() -> &'static JsonCache {
    static CACHE: std::sync::OnceLock<JsonCache> = std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// `yt-dlp -J [-f format] <url>`, cached per (url, format) for 10 minutes. `fresh` skips the cache
/// (stream URLs expired). Err is yt-dlp's error text.
pub async fn ytdlp_json(app: &tauri::AppHandle, url: &str, headers: &Headers, format: Option<&str>, fresh: bool) -> Result<Arc<Value>, String> {
    let key = (url.to_string(), format.unwrap_or("").to_string());
    {
        let mut cache = json_cache().lock().unwrap_or_else(|e| e.into_inner());
        cache.retain(|_, (at, _)| at.elapsed() < JSON_TTL);
        if let Some((_, v)) = cache.get(&key).filter(|_| !fresh) {
            return Ok(v.clone());
        }
    }
    let first = run_json(app, url, headers, format).await;
    // The browser's cookies / user agent can make YouTube answer with no usable formats (a login-only
    // client set that needs a JS runtime), which yt-dlp reports as "Requested format is not available".
    // Public media doesn't need them: retry once without, keep the first error if that fails too.
    let usable = |r: &Result<Value, String>| r.as_ref().is_ok_and(has_media);
    let retry = !usable(&first) && !headers.is_empty() && !first.as_ref().is_err_and(|e| e.contains("Unsupported URL"));
    let result = if retry {
        match run_json(app, url, &Headers::default(), format).await {
            r if usable(&r) => r,
            _ => first,
        }
    } else {
        first
    };
    let v = Arc::new(result?);
    json_cache().lock().unwrap_or_else(|e| e.into_inner()).insert(key, (Instant::now(), v.clone()));
    Ok(v)
}

/// One `yt-dlp -J` run. Without `format` yt-dlp must not pick formats itself: its default selector
/// fails the whole run when it matches nothing, and SDM picks from the JSON afterwards.
async fn run_json(app: &tauri::AppHandle, url: &str, headers: &Headers, format: Option<&str>) -> Result<Value, String> {
    let mut args = vec!["-J".to_string(), "--no-playlist".into()];
    match format {
        Some(f) => args.extend(["-f".into(), f.into(), "--merge-output-format".into(), "mp4".into()]),
        None => args.push("--ignore-no-formats-error".into()),
    }
    args.extend(headers.ytdlp_args());
    args.extend(["--".into(), url.into()]);
    let out = ytdlp(app)?.args(args).output().await.map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(error_from_stderr(&String::from_utf8_lossy(&out.stderr)));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())
}

/// A `-J` result with something to download: a stream, or a direct file (storyboards don't count).
fn has_media(v: &Value) -> bool {
    let coded = |f: &Value| ["vcodec", "acodec"].iter().any(|k| f[k].as_str().is_some_and(|c| c != "none"));
    v["formats"].as_array().is_some_and(|a| a.iter().any(coded))
        || v["requested_formats"].as_array().is_some_and(|a| !a.is_empty())
        || v["url"].is_string()
}

/// A readable message for the cases people hit, instead of yt-dlp's raw text. Display only: retry
/// decisions in jobs.rs match on the raw text.
pub fn friendly_error(raw: &str) -> String {
    let has = |needles: &[&str]| needles.iter().any(|n| raw.contains(n));
    let msg = if has(&["Private video"]) {
        "This video is private."
    } else if has(&["confirm your age", "age-restricted", "inappropriate for some users"]) {
        "This video is age-restricted. Sign in to YouTube in your browser, then send it again from the extension."
    } else if has(&["not a bot"]) {
        "YouTube wants to verify you're not a bot. Open the video in your browser, sign in, then try again."
    } else if has(&["members-only", "Join this channel"]) {
        "This video is for channel members only."
    } else if has(&["live event will begin", "Premieres in"]) {
        "This live stream or premiere hasn't started yet."
    } else if has(&["Requested format is not available", "No video formats found"]) {
        "YouTube returned no downloadable formats for this video. Try again in a moment."
    } else if has(&["Video unavailable", "not available", "has been removed", "account associated with this video"]) {
        "This video is unavailable (removed, or blocked in your country)."
    } else {
        return raw.to_string();
    };
    msg.into()
}

/// Which engine downloads it: yt-dlp for site media; files go to the SDM engine (http/https) or aria2 (ftp/sftp).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Media,
    File,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Format {
    pub format_id: String,
    pub label: String,
    pub ext: String,
    pub filesize: Option<u64>,
    /// `filesize` is an estimate (yt-dlp's `filesize_approx`, or duration × bitrate for MP3).
    #[serde(default)]
    pub approx: bool,
}

/// Field names match `MediaInfo` in src/types.ts (camelCase); `Format` keeps snake_case (`format_id`).
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct MediaInfo {
    pub title: String,
    pub url: String,
    pub kind: Kind,
    pub formats: Vec<Format>,
    /// Plain http(s) files: the server answers ranges (chunks + resume). None = not probed.
    #[serde(default)]
    pub resumable: Option<bool>,
    /// Media pages: preview image (https only).
    #[serde(default)]
    pub thumbnail: Option<String>,
    /// Quick result (title + ready-made choices); the exact format list comes from `media_formats`.
    #[serde(default)]
    pub formats_pending: bool,
    /// Seconds (media from yt-dlp only).
    #[serde(default)]
    pub duration: Option<f64>,
    /// The quick choices with their sizes, so the Add dialog can fill them in once yt-dlp answers.
    #[serde(default)]
    pub presets: Vec<Format>,
}

/// Choices that need no format list: yt-dlp picks the streams when the download starts.
pub fn quick_formats() -> Vec<Format> {
    let f = |id: &str, label: &str, ext: &str| Format { format_id: id.into(), label: label.into(), ext: ext.into(), filesize: None, approx: false };
    vec![
        f("bestvideo*+bestaudio/best", "Best quality", "mp4"),
        f("bv*[height<=1080]+ba/b", "1080p", "mp4"),
        f("bv*[height<=720]+ba/b", "720p", "mp4"),
        f("mp3:320", "Audio 320kbps", "mp3"),
    ]
}

/// A `-J` result for this page that's still fresh (from Analyze), without running yt-dlp.
pub fn cached_json(url: &str) -> Option<Arc<Value>> {
    let cache = json_cache().lock().unwrap_or_else(|e| e.into_inner());
    cache.get(&(url.to_string(), String::new())).filter(|(at, _)| at.elapsed() < JSON_TTL).map(|(_, v)| v.clone())
}

/// Browser context forwarded by the extension so authenticated links (cookies, referer checks) work.
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Headers {
    pub referrer: Option<String>,
    pub user_agent: Option<String>,
    pub cookie: Option<String>,
}

impl Headers {
    pub fn is_empty(&self) -> bool {
        self.referrer.is_none() && self.user_agent.is_none() && self.cookie.is_none()
    }

    /// Header values become process arguments: reject control characters (CR/LF injection).
    pub fn validate(&self) -> Result<(), String> {
        let ok = |v: &Option<String>| v.as_deref().map_or(true, |s| s.len() <= 16 * 1024 && !s.chars().any(char::is_control));
        if ok(&self.referrer) && ok(&self.user_agent) && ok(&self.cookie) {
            Ok(())
        } else {
            Err("Invalid request headers".into())
        }
    }

    pub fn ytdlp_args(&self) -> Vec<String> {
        let mut a = Vec::new();
        if let Some(r) = &self.referrer {
            a.extend(["--referer".into(), r.clone()]);
        }
        if let Some(u) = &self.user_agent {
            a.extend(["--user-agent".into(), u.clone()]);
        }
        if let Some(c) = &self.cookie {
            a.extend(["--add-header".into(), format!("Cookie:{c}")]);
        }
        a
    }

    pub fn aria2_args(&self) -> Vec<String> {
        let mut a = Vec::new();
        if let Some(r) = &self.referrer {
            a.push(format!("--referer={r}"));
        }
        if let Some(u) = &self.user_agent {
            a.push(format!("--user-agent={u}"));
        }
        if let Some(c) = &self.cookie {
            a.push(format!("--header=Cookie: {c}"));
        }
        a
    }
}

/// Only network URLs reach the engines; anything else (file paths, "-" prefixed option
/// strings, other schemes) is rejected. URLs can arrive from the browser bridge.
pub fn validate_url(url: &str) -> Result<&str, String> {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    let scheme_ok = ["http://", "https://", "ftp://", "sftp://"].iter().any(|s| lower.starts_with(s));
    if scheme_ok && !url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        Ok(url)
    } else {
        Err("Only http, https, ftp and sftp URLs are supported".into())
    }
}

fn is_http(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Keep yt-dlp's `ERROR:` lines; fall back to the last stderr line.
pub fn error_from_stderr(stderr: &str) -> String {
    let errors: Vec<&str> = stderr.lines().filter(|l| l.starts_with("ERROR:")).collect();
    if !errors.is_empty() {
        return errors.join("\n");
    }
    stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("yt-dlp failed").to_string()
}

/// Last path segment of the URL, minus query/fragment.
pub fn url_basename(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url).trim_end_matches('/');
    let name = path.rsplit('/').next().unwrap_or("");
    let host_only = path.matches('/').count() <= 2; // "scheme://host"
    if name.is_empty() || host_only { "download".into() } else { name.into() }
}

pub fn file_info(url: &str, name: String, filesize: Option<u64>) -> MediaInfo {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_string()).unwrap_or_default();
    MediaInfo {
        title: name,
        url: url.to_string(),
        kind: Kind::File,
        formats: vec![Format { format_id: "file".into(), label: "Original file".into(), ext, filesize, approx: false }],
        resumable: None,
        thumbnail: None,
        formats_pending: false,
        duration: None,
        presets: Vec::new(),
    }
}

/// yt-dlp -J <url> -> pick useful formats. Plain files and URLs yt-dlp doesn't know
/// become a single "file" entry (SDM engine for http/https, aria2 for ftp/sftp).
pub async fn resolve(app: &tauri::AppHandle, url: &str, headers: &Headers) -> Result<MediaInfo, String> {
    let url = validate_url(url)?;
    headers.validate()?;
    if !is_http(url) {
        return Ok(file_info(url, url_basename(url), None));
    }

    let v = match ytdlp_json(app, url, headers, None, false).await {
        Ok(v) => v,
        Err(e) if e.contains("Unsupported URL") => return Ok(file_info(url, url_basename(url), None)),
        Err(e) => return Err(friendly_error(&e)),
    };
    if v["extractor"] == "generic" && v["direct"] == true {
        let name = v["webpage_url_basename"].as_str().map(str::to_string).unwrap_or_else(|| url_basename(url));
        return Ok(file_info(url, name, v["filesize"].as_u64()));
    }
    if !has_media(&v) {
        return Err(friendly_error("Requested format is not available"));
    }
    let title = v["title"].as_str().unwrap_or("video").to_string();
    let thumbnail = v["thumbnail"].as_str().filter(|t| t.starts_with("https://")).map(String::from);

    let mut formats = vec![Format {
        format_id: "bestvideo*+bestaudio/best".into(),
        label: "Best quality".into(),
        ext: "mp4".into(),
        filesize: None,
        approx: false,
    }];

    formats.extend(video_rows(&v));

    // "mp3:<kbps>": downloader fetches best audio and converts to mp3 at that bitrate
    for kbps in [320, 128] {
        formats.push(Format {
            format_id: format!("mp3:{kbps}"),
            label: format!("Audio {kbps}kbps"),
            ext: "mp3".into(),
            filesize: None,
            approx: false,
        });
    }

    // sizes from the same stream selection the download uses, so they match what really downloads
    let sized = |mut f: Format| {
        if let Some((n, approx)) = crate::media::spec_size(&v, &f.format_id) {
            f.filesize = Some(n);
            f.approx = approx;
        }
        f
    };
    let formats = formats.into_iter().map(sized).collect();
    let presets = quick_formats().into_iter().map(sized).collect();
    let duration = v["duration"].as_f64();
    Ok(MediaInfo { title, url: url.to_string(), kind: Kind::Media, formats, resumable: None, thumbnail, formats_pending: false, duration, presets })
}

/// One row per height, highest first, from a `-J` result: the best mp4 of that height, or any other
/// container (webm) when the height has no mp4. A video with no video rows at all gets its audio-only
/// formats instead, so the list is never empty because of a container choice.
fn video_rows(v: &Value) -> Vec<Format> {
    let has = |f: &Value, k: &str| f[k].as_str().is_some_and(|c| c != "none");
    // yt-dlp lists formats worst -> best; walk best-first, an mp4 wins over the other containers
    let mut best: std::collections::HashMap<u64, &Value> = Default::default();
    for f in v["formats"].as_array().into_iter().flatten().rev() {
        let Some(height) = f["height"].as_u64().filter(|_| has(f, "vcodec")) else { continue };
        match best.get(&height) {
            Some(b) if b["ext"] == "mp4" || f["ext"] != "mp4" => {}
            _ => {
                best.insert(height, f);
            }
        }
    }
    let mut rows: Vec<_> = best.into_iter().collect();
    rows.sort_by_key(|(h, _)| std::cmp::Reverse(*h));
    let mut out: Vec<Format> = rows
        .into_iter()
        .map(|(height, f)| {
            let id = f["format_id"].as_str().unwrap_or_default();
            // video-only format -> merge with best audio
            let format_id = if has(f, "acodec") { id.to_string() } else { format!("{id}+bestaudio") };
            Format { format_id, label: format!("{height}p"), ext: f["ext"].as_str().unwrap_or("mp4").into(), filesize: None, approx: false }
        })
        .collect();
    if out.is_empty() {
        let mut seen = HashSet::new();
        for f in v["formats"].as_array().into_iter().flatten().rev() {
            let (Some(id), Some(ext)) = (f["format_id"].as_str(), f["ext"].as_str()) else { continue };
            if has(f, "acodec") && !has(f, "vcodec") && seen.insert(ext) {
                let label = f["abr"].as_f64().map_or("Audio".to_string(), |b| format!("Audio {}kbps", b.round()));
                out.push(Format { format_id: id.into(), label, ext: ext.into(), filesize: None, approx: false });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The UI reads these exact keys; a snake_case `formats_pending` silently hid stage 2.
    #[test]
    fn media_info_keys_match_the_ui() {
        let mut info = file_info("https://a.b/f.zip", "f.zip".into(), Some(5));
        info.formats_pending = true;
        info.duration = Some(1.0);
        let v = serde_json::to_value(&info).unwrap();
        for key in ["title", "url", "kind", "formats", "resumable", "thumbnail", "formatsPending", "duration", "presets"] {
            assert!(v.get(key).is_some(), "missing {key}: {v}");
        }
        assert_eq!(v["formats"][0]["format_id"], "file");
        assert_eq!(v["formats"][0]["approx"], false);
    }

    #[test]
    fn video_rows_prefer_mp4_per_height_and_keep_webm_only_heights() {
        let f = |id: &str, ext: &str, h: Option<u64>, v: &str, a: &str| serde_json::json!({"format_id": id, "ext": ext, "height": h, "vcodec": v, "acodec": a});
        // worst -> best, like yt-dlp
        let v = serde_json::json!({"formats": [
            f("140", "m4a", None, "none", "mp4a"),
            f("18", "mp4", Some(360), "avc1", "mp4a"),
            f("243", "webm", Some(360), "vp9", "none"),
            f("136", "mp4", Some(720), "avc1", "none"),
            f("247", "webm", Some(720), "vp9", "none"),
            f("137", "mp4", Some(1080), "avc1", "none"),
            f("248", "webm", Some(1080), "vp9", "none"),
            f("399", "mp4", Some(1080), "av01", "none"),
            f("313", "webm", Some(2160), "vp9", "none"),
        ]});
        let rows: Vec<_> = video_rows(&v).into_iter().map(|r| (r.label, r.format_id, r.ext)).collect();
        let want = |l: &str, id: &str, e: &str| (l.to_string(), id.to_string(), e.to_string());
        // 1080p keeps the best mp4 (399, listed last); 2160p exists only as webm and stays
        assert_eq!(rows, vec![want("2160p", "313+bestaudio", "webm"), want("1080p", "399+bestaudio", "mp4"), want("720p", "136+bestaudio", "mp4"), want("360p", "18", "mp4")]);
    }

    fn sample(name: &str) -> Value {
        let text = match name {
            "mp4" => include_str!("testdata/yt_with_mp4.json"),
            _ => include_str!("testdata/yt_no_mp4.json"),
        };
        serde_json::from_str(text).unwrap()
    }

    /// Trimmed real `yt-dlp -J` of a YouTube video (storyboard, m4a/webm audio, mp4 and webm video).
    #[test]
    fn real_sample_with_mp4_lists_mp4_rows() {
        let v = sample("mp4");
        assert!(has_media(&v));
        let rows = video_rows(&v);
        assert!(!rows.is_empty() && rows.iter().all(|r| r.ext == "mp4" || r.label == "2160p"));
        assert!(rows.windows(2).all(|w| w[0].label.trim_end_matches('p').parse::<u32>().unwrap() > w[1].label.trim_end_matches('p').parse::<u32>().unwrap()));
    }

    /// Same video with every mp4 format removed: webm rows and their sizes must still be offered.
    #[test]
    fn sample_without_mp4_still_lists_webm_rows() {
        let v = sample("nomp4");
        assert!(has_media(&v));
        let rows = video_rows(&v);
        assert!(!rows.is_empty(), "no mp4 must not mean no rows");
        assert!(rows.iter().all(|r| r.ext == "webm" && r.format_id.ends_with("+bestaudio")));
        assert!(crate::media::spec_size(&v, &rows[0].format_id).is_some(), "size from the same selection");
        assert!(crate::media::select(&v, &rows[0].format_id).is_some());
    }

    #[test]
    fn audio_only_video_lists_audio_rows() {
        let mut v = sample("nomp4");
        v["formats"].as_array_mut().unwrap().retain(|f| f["vcodec"] == "none");
        let rows = video_rows(&v);
        assert!(!rows.is_empty() && rows.iter().all(|r| r.label.starts_with("Audio")));
    }

    #[test]
    fn storyboards_alone_are_not_media() {
        let v = serde_json::json!({"formats": [{"format_id": "sb0", "ext": "mhtml", "vcodec": "none", "acodec": "none"}]});
        assert!(!has_media(&v));
    }

    #[test]
    fn friendly_errors() {
        let raw = "ERROR: [youtube] fjSoL0ySPdw: Requested format is not available. Use --list-formats for a list of available formats";
        assert!(friendly_error(raw).starts_with("YouTube returned no downloadable formats"));
        assert_eq!(friendly_error("ERROR: [youtube] x: Private video. Sign in if you've been granted access"), "This video is private.");
        assert!(friendly_error("ERROR: [youtube] x: Sign in to confirm your age. This video may be inappropriate").contains("age-restricted"));
        assert!(friendly_error("ERROR: [youtube] x: Video unavailable").contains("unavailable"));
        assert_eq!(friendly_error("ERROR: something odd"), "ERROR: something odd");
    }
}

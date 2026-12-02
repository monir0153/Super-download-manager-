//! Media pages through the SDM chunk engine, the way IDM does it: yt-dlp only says which stream
//! URLs make up the chosen format (video + audio), the engine downloads each one in chunks, and
//! ffmpeg joins them without re-encoding.

use std::path::{Path, PathBuf};

use reqwest::Client;
use serde_json::{json, Value};
use tauri_plugin_shell::ShellExt;

use crate::engine::{self, sanitize_filename, unique_path};
use crate::resolver::{validate_url, Headers};

/// googlevideo slows down large ranges; yt-dlp asks for 10 MB at a time too (`http_chunk_size`).
pub const MAX_REQUEST: u64 = 10 << 20;

#[derive(Debug)]
pub struct Stream {
    pub format_id: String,
    pub url: String,
    pub ext: String,
    /// "Video 2160p", "Audio"
    pub label: String,
    pub filesize: Option<u64>,
    /// Headers yt-dlp says the stream needs (User-Agent, Accept …).
    pub headers: Vec<(String, String)>,
}

#[derive(Debug)]
pub struct Plan {
    /// Final file name: "<title>.<ext>".
    pub filename: String,
    pub streams: Vec<Stream>,
}

/// Streams of a `yt-dlp -J -f <format>` result. Err (with the reason) when it isn't a set of plain
/// HTTP files: HLS / DASH, a live stream, or a format without a direct URL. Those stay on yt-dlp.
pub fn pick_streams(v: &Value) -> Result<Plan, String> {
    if v["is_live"] == true {
        return Err("live stream".into());
    }
    let formats: Vec<&Value> = match v["requested_formats"].as_array() {
        Some(a) if !a.is_empty() => a.iter().collect(),
        _ => vec![v],
    };
    let streams = formats.into_iter().map(stream).collect::<Result<Vec<_>, _>>()?;
    let title = v["title"].as_str().unwrap_or("video");
    let ext = v["ext"].as_str().unwrap_or(&streams[0].ext);
    Ok(Plan { filename: sanitize_filename(&format!("{title}.{ext}")), streams })
}

fn stream(f: &Value) -> Result<Stream, String> {
    let id = f["format_id"].as_str().unwrap_or("?");
    let proto = f["protocol"].as_str().unwrap_or("");
    if proto != "https" && proto != "http" {
        return Err(format!("format {id} is {proto}"));
    }
    let url = f["url"].as_str().filter(|u| validate_url(u).is_ok()).ok_or_else(|| format!("format {id} has no direct URL"))?;
    let has = |k: &str| f[k].as_str().is_some_and(|c| c != "none");
    let label = match (has("vcodec"), f["height"].as_u64()) {
        (true, Some(h)) => format!("Video {h}p"),
        (true, None) => "Video".into(),
        _ if has("acodec") => "Audio".into(),
        _ => format!("Format {id}"),
    };
    let headers = f["http_headers"]
        .as_object()
        .map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
        .unwrap_or_default();
    Ok(Stream {
        format_id: id.into(),
        url: url.into(),
        ext: f["ext"].as_str().unwrap_or("bin").into(),
        label,
        filesize: f["filesize"].as_u64(),
        headers,
    })
}

/// The streams yt-dlp would pick for the format choices SDM offers, taken from an Analyze `-J`
/// result (every format, no `-f`), so the download needn't run yt-dlp again. None for any other
/// choice: then yt-dlp resolves it with `-f`. yt-dlp lists formats worst to best.
pub fn select(v: &Value, spec: &str) -> Option<Value> {
    let formats = v["formats"].as_array()?;
    let has = |f: &Value, k: &str| f[k].as_str().is_some_and(|c| c != "none");
    let best_audio = || formats.iter().rev().find(|f| has(f, "acodec") && !has(f, "vcodec"));
    let best_video = |max: Option<u64>| {
        formats.iter().rev().find(|f| has(f, "vcodec") && max.map_or(true, |m| f["height"].as_u64().is_some_and(|h| h <= m)))
    };
    let by_id = |id: &str| formats.iter().find(|f| f["format_id"] == id);
    let picked: Vec<&Value> = match spec {
        "bestvideo*+bestaudio/best" => vec![best_video(None)?, best_audio()?],
        s if s.starts_with("bv*[height<=") && s.ends_with("]+ba/b") => {
            let h = s["bv*[height<=".len()..s.len() - "]+ba/b".len()].parse().ok()?;
            vec![best_video(Some(h))?, best_audio()?]
        }
        s => match s.split_once('+') {
            Some((id, "bestaudio")) => vec![by_id(id)?, best_audio()?],
            None if !s.contains(['[', '/', '*']) => vec![by_id(s)?],
            _ => return None,
        },
    };
    let mut out = match picked.as_slice() {
        [one] => (*one).clone(),
        many => json!({ "requested_formats": many, "ext": "mp4" }),
    };
    out["title"] = v["title"].clone();
    out["is_live"] = v["is_live"].clone();
    Some(out)
}

/// Bytes a download of `spec` fetches, and whether that's an estimate: the selected streams'
/// sizes added up (`filesize`, else `filesize_approx`), or duration × bitrate for MP3.
/// None when a stream's size is unknown or the choice isn't one SDM can select itself.
pub fn spec_size(v: &Value, spec: &str) -> Option<(u64, bool)> {
    if let Some(kbps) = spec.strip_prefix("mp3:") {
        let kbps: f64 = kbps.parse().ok()?;
        return Some(((v["duration"].as_f64()? * kbps * 1000.0 / 8.0) as u64, true));
    }
    let sel = select(v, spec)?;
    let streams: Vec<&Value> = match sel["requested_formats"].as_array() {
        Some(a) => a.iter().collect(),
        None => vec![&sel],
    };
    streams.iter().try_fold((0, false), |(n, approx), f| match (f["filesize"].as_u64(), f["filesize_approx"].as_u64()) {
        (Some(s), _) => Some((n + s, approx)),
        (None, Some(s)) => Some((n + s, true)),
        _ => None,
    })
}

/// Stage 1 of Analyze: what a media page is, in well under a second.
pub struct Quick {
    pub title: String,
    pub thumbnail: Option<String>,
}

fn https(v: Option<&str>) -> Option<String> {
    v.filter(|t| t.starts_with("https://")).map(String::from)
}

/// Sites whose links are media pages, never direct files.
pub fn known_media_site(url: &str) -> bool {
    reqwest::Url::parse(url).ok().is_some_and(|u| oembed_endpoint(&u).is_some())
}

/// oEmbed endpoints of providers yt-dlp downloads from.
fn oembed_endpoint(url: &reqwest::Url) -> Option<&'static str> {
    match url.host_str()?.trim_start_matches("www.").trim_start_matches("m.") {
        "youtube.com" | "youtu.be" | "music.youtube.com" => Some("https://www.youtube.com/oembed"),
        "vimeo.com" | "player.vimeo.com" => Some("https://vimeo.com/api/oembed.json"),
        "dailymotion.com" | "dai.ly" => Some("https://www.dailymotion.com/services/oembed"),
        _ => None,
    }
}

/// Title and thumbnail of a media page: oEmbed where the site has it, else the page's Open Graph
/// tags (first 64 KB). None when it doesn't look like a video page: Analyze then waits for yt-dlp.
pub async fn quick_info(client: &Client, url: &str, headers: &Headers) -> Option<Quick> {
    let parsed = reqwest::Url::parse(url).ok()?;
    if let Some(ep) = oembed_endpoint(&parsed) {
        let api = reqwest::Url::parse_with_params(ep, &[("url", url), ("format", "json")]).ok()?;
        let body = client.get(api).send().await.ok()?.error_for_status().ok()?.bytes().await.ok()?;
        let v: Value = serde_json::from_slice(&body).ok()?;
        return Some(Quick { title: v["title"].as_str()?.into(), thumbnail: https(v["thumbnail_url"].as_str()) });
    }
    let mut resp = engine::request(client, url, headers, &[]).send().await.ok()?.error_for_status().ok()?;
    let mut html = Vec::new();
    while html.len() < 64 * 1024 {
        match resp.chunk().await.ok()? {
            Some(b) => html.extend_from_slice(&b),
            None => break,
        }
    }
    page_info(&String::from_utf8_lossy(&html))
}

/// A page counts as media when it declares a video (`og:video*`, `og:type` video.*).
fn page_info(html: &str) -> Option<Quick> {
    let video = ["og:video", "og:video:url", "og:video:secure_url"].iter().any(|p| meta(html, p).is_some())
        || meta(html, "og:type").is_some_and(|t| t.starts_with("video"));
    if !video {
        return None;
    }
    let title = meta(html, "og:title").or_else(|| title_tag(html)).filter(|t| !t.is_empty())?;
    Some(Quick { title, thumbnail: https(meta(html, "og:image").as_deref()) })
}

/// `<meta property|name="prop" content="…">`, attributes in any order, either quote.
fn meta(html: &str, prop: &str) -> Option<String> {
    // ASCII lowercasing keeps byte offsets, so `lower` and `html` slice the same
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find("<meta") {
        let start = from + i;
        let end = start + lower[start..].find('>')?;
        let (tag, ltag) = (&html[start..end], &lower[start..end]);
        let key = attr(ltag, tag, "property").or_else(|| attr(ltag, tag, "name"));
        if key.is_some_and(|k| k.eq_ignore_ascii_case(prop)) {
            return attr(ltag, tag, "content").map(|c| decode(&c));
        }
        from = end;
    }
    None
}

fn attr(ltag: &str, tag: &str, name: &str) -> Option<String> {
    for q in ['"', '\''] {
        let pat = format!("{name}={q}");
        let mut from = 0;
        while let Some(i) = ltag[from..].find(&pat) {
            let at = from + i;
            // whole attribute name, not the end of a longer one (itemprop=, og:name=)
            if ltag[..at].ends_with(char::is_whitespace) {
                let v = at + pat.len();
                return tag[v..].find(q).map(|e| tag[v..v + e].to_string());
            }
            from = at + pat.len();
        }
    }
    None
}

fn title_tag(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let open = lower.find("<title")?;
    let start = open + lower[open..].find('>')? + 1;
    let end = start + lower[start..].find("</title")?;
    Some(decode(html[start..end].trim()))
}

fn decode(s: &str) -> String {
    s.replace("&quot;", "\"").replace("&#39;", "'").replace("&#x27;", "'").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// One stream: move it into place. Several: ffmpeg `-c copy` into the final container.
pub async fn join(app: &tauri::AppHandle, inputs: &[PathBuf], dir: &Path, filename: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Can't use folder {}: {e}", dir.display()))?;
    if let [one] = inputs {
        let dest = unique_path(dir, filename);
        if std::fs::rename(one, &dest).is_err() {
            // other drive than the temp folder
            std::fs::copy(one, &dest).map_err(|e| format!("Can't move the file: {e}"))?;
            let _ = std::fs::remove_file(one);
        }
        return Ok(dest);
    }
    let ext = filename.rsplit_once('.').map_or("mp4", |(_, e)| e);
    // ffmpeg picks the container from the extension, so the temp name keeps it
    let tmp = dir.join(format!("{filename}.sdm-tmp.{ext}"));
    let out = app.shell().sidecar("ffmpeg").map_err(|e| e.to_string())?.args(join_args(inputs, &tmp)).output().await.map_err(|e| e.to_string())?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&tmp);
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("ffmpeg could not join the streams: {}", err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("unknown error")));
    }
    let dest = unique_path(dir, filename);
    std::fs::rename(&tmp, &dest).map_err(|e| format!("Can't rename {}: {e}", tmp.display()))?;
    Ok(dest)
}

/// Every stream of every input, copied as is.
fn join_args(inputs: &[PathBuf], out: &Path) -> Vec<String> {
    let mut args: Vec<String> = ["-y", "-hide_banner", "-loglevel", "error"].map(String::from).to_vec();
    for i in inputs {
        args.extend(["-i".into(), i.to_string_lossy().into()]);
    }
    for n in 0..inputs.len() {
        args.extend(["-map".into(), n.to_string()]);
    }
    args.extend(["-c".into(), "copy".into(), out.to_string_lossy().into()]);
    args
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fmt(id: &str, proto: &str, vcodec: &str, acodec: &str, height: Option<u64>, ext: &str) -> Value {
        json!({
            "format_id": id, "protocol": proto, "vcodec": vcodec, "acodec": acodec, "height": height, "ext": ext,
            "url": format!("https://rr1---sn-x.googlevideo.com/videoplayback?itag={id}"),
            "filesize": 1000, "http_headers": { "User-Agent": "UA/1", "Accept": "*/*" }
        })
    }

    #[test]
    fn picks_video_and_audio_streams() {
        let v = json!({
            "title": "My: Video?", "ext": "mp4", "is_live": false,
            "requested_formats": [fmt("401", "https", "av01", "none", Some(2160), "mp4"), fmt("251", "https", "none", "opus", None, "webm")]
        });
        let p = pick_streams(&v).unwrap();
        assert_eq!(p.filename, "My_ Video_.mp4");
        let labels: Vec<_> = p.streams.iter().map(|s| (s.format_id.as_str(), s.label.as_str(), s.ext.as_str())).collect();
        assert_eq!(labels, [("401", "Video 2160p", "mp4"), ("251", "Audio", "webm")]);
        assert!(p.streams[0].url.contains("itag=401"));
        assert!(p.streams[0].headers.contains(&("User-Agent".into(), "UA/1".into())));
        assert_eq!(p.streams[1].filesize, Some(1000));
    }

    #[test]
    fn selects_streams_from_the_analyze_json() {
        let v = json!({
            "title": "T", "is_live": false,
            "formats": [
                fmt("sb0", "mhtml", "none", "none", None, "mhtml"),
                fmt("140", "https", "none", "mp4a", None, "m4a"),
                fmt("251", "https", "none", "opus", None, "webm"),
                fmt("18", "https", "avc1", "mp4a", Some(360), "mp4"),
                fmt("136", "https", "avc1", "none", Some(720), "mp4"),
                fmt("137", "https", "avc1", "none", Some(1080), "mp4"),
                fmt("401", "https", "av01", "none", Some(2160), "mp4"),
            ]
        });
        let ids = |spec: &str| {
            let p = pick_streams(&select(&v, spec).unwrap()).unwrap();
            (p.filename, p.streams.into_iter().map(|s| s.format_id).collect::<Vec<_>>())
        };
        assert_eq!(ids("bestvideo*+bestaudio/best"), ("T.mp4".into(), vec!["401".to_string(), "251".into()]));
        assert_eq!(ids("bv*[height<=1080]+ba/b").1, ["137", "251"]);
        assert_eq!(ids("bv*[height<=720]+ba/b").1, ["136", "251"]);
        assert_eq!(ids("137+bestaudio").1, ["137", "251"]);
        assert_eq!(ids("18"), ("T.mp4".into(), vec!["18".to_string()]));
        // anything else goes to yt-dlp -f
        assert!(select(&v, "bv[fps>30]+ba").is_none());
        assert!(select(&v, "999").is_none());
    }

    #[test]
    fn preset_sizes_match_the_selected_streams() {
        let sized = |id: &str, size: Value, approx: Value| {
            let mut f = fmt(id, "https", if id == "251" { "none" } else { "avc1" }, if id == "251" { "opus" } else { "none" }, None, "mp4");
            f["filesize"] = size;
            f["filesize_approx"] = approx;
            f
        };
        let mut v = json!({ "title": "T", "duration": 212.0, "formats": [
            sized("251", json!(3_000), Value::Null),
            sized("136", Value::Null, json!(20_000)),
            sized("137", json!(50_000), Value::Null),
            sized("401", Value::Null, Value::Null),
        ]});
        v["formats"][1]["height"] = json!(720);
        v["formats"][2]["height"] = json!(1080);
        v["formats"][3]["height"] = json!(2160);
        // video + best audio, exact
        assert_eq!(spec_size(&v, "bv*[height<=1080]+ba/b"), Some((53_000, false)));
        assert_eq!(spec_size(&v, "137+bestaudio"), Some((53_000, false)));
        // one approximate stream makes the sum approximate
        assert_eq!(spec_size(&v, "bv*[height<=720]+ba/b"), Some((23_000, true)));
        // best video has no size at all: unknown, not a guess
        assert_eq!(spec_size(&v, "bestvideo*+bestaudio/best"), None);
        // MP3: duration × kbps / 8
        assert_eq!(spec_size(&v, "mp3:320"), Some((8_480_000, true)));
        assert_eq!(spec_size(&v, "mp3:128"), Some((3_392_000, true)));
        v["duration"] = Value::Null;
        assert_eq!(spec_size(&v, "mp3:320"), None);
    }

    #[test]
    fn reads_video_pages_open_graph_tags() {
        let page = r#"<html><head><title>Fallback &amp; title</title>
            <meta content="https://cdn.x/thumb.jpg" property="og:image">
            <meta property='og:type' content='video.other'>
            <meta itemprop="name" content="wrong"><meta property="og:title" content="Tom &quot;&amp;&quot; Jerry">"#;
        let q = page_info(page).unwrap();
        assert_eq!(q.title, r#"Tom "&" Jerry"#);
        assert_eq!(q.thumbnail.as_deref(), Some("https://cdn.x/thumb.jpg"));

        let no_og_title = r#"<title> Clip &amp; more </title><meta property="og:video" content="https://x/v.mp4"><meta property="og:image" content="http://insecure/i.jpg">"#;
        let q = page_info(no_og_title).unwrap();
        assert_eq!(q.title, "Clip & more");
        assert_eq!(q.thumbnail, None, "http images are not shown");

        assert!(page_info(r#"<title>Blog</title><meta property="og:type" content="article">"#).is_none(), "not a video page");
    }

    #[test]
    fn oembed_providers() {
        let ep = |u: &str| oembed_endpoint(&reqwest::Url::parse(u).unwrap());
        assert_eq!(ep("https://www.youtube.com/watch?v=x"), Some("https://www.youtube.com/oembed"));
        assert_eq!(ep("https://youtu.be/x"), Some("https://www.youtube.com/oembed"));
        assert_eq!(ep("https://m.youtube.com/watch?v=x"), Some("https://www.youtube.com/oembed"));
        assert_eq!(ep("https://vimeo.com/123"), Some("https://vimeo.com/api/oembed.json"));
        assert_eq!(ep("https://example.com/v"), None);
    }

    #[test]
    fn single_format_uses_the_top_level() {
        let mut v = fmt("18", "https", "avc1", "mp4a", Some(360), "mp4");
        v["title"] = json!("Clip");
        let p = pick_streams(&v).unwrap();
        assert_eq!(p.filename, "Clip.mp4");
        assert_eq!(p.streams.len(), 1);
        assert_eq!(p.streams[0].label, "Video 360p");
    }

    #[test]
    fn hls_live_and_missing_urls_stay_on_ytdlp() {
        let mut hls = fmt("96", "m3u8_native", "avc1", "mp4a", Some(1080), "mp4");
        hls["title"] = json!("x");
        assert!(pick_streams(&hls).unwrap_err().contains("m3u8"));

        let live = json!({ "is_live": true, "requested_formats": [fmt("1", "https", "avc1", "none", Some(720), "mp4")] });
        assert_eq!(pick_streams(&live).unwrap_err(), "live stream");

        let mut no_url = fmt("2", "https", "avc1", "none", Some(720), "mp4");
        no_url["url"] = Value::Null;
        let v = json!({ "requested_formats": [no_url] });
        assert!(pick_streams(&v).unwrap_err().contains("no direct URL"));

        let dash = json!({ "requested_formats": [fmt("3", "http_dash_segments", "avc1", "none", Some(720), "mp4"), fmt("4", "https", "none", "opus", None, "webm")] });
        assert!(pick_streams(&dash).is_err(), "one non-HTTP stream sends the whole format to yt-dlp");
    }

    /// The real thing: `cargo test real_youtube -- --ignored --nocapture` (network, bundled sidecars).
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs network and the bundled yt-dlp / ffmpeg"]
    async fn real_youtube_through_chunk_engine() {
        use crate::engine;
        use std::time::Instant;
        let bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("binaries");
        let url = std::env::var("SDM_YT_URL").unwrap_or("https://www.youtube.com/watch?v=jNQXAC9IVRw".into());
        let fmt = std::env::var("SDM_YT_FORMAT").unwrap_or("bv*[height<=480]+ba/b".into());
        let t = Instant::now();
        let out = std::process::Command::new(bin.join("yt-dlp").join("yt-dlp.exe"))
            .args(["-J", "--no-playlist", "-f", &fmt, "--merge-output-format", "mp4", "--", &url])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let plan = pick_streams(&serde_json::from_slice(&out.stdout).unwrap()).unwrap();
        eprintln!("yt-dlp -J -f: {:.1?} -> {} {:?}", t.elapsed(), plan.filename, plan.streams.iter().map(|s| (&s.label, s.filesize)).collect::<Vec<_>>());

        let root = std::env::temp_dir().join(format!("sdm-yt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut files = Vec::new();
        for (p, s) in plan.streams.iter().enumerate() {
            let t = Instant::now();
            let job = engine::Job {
                url: s.url.clone(),
                headers: Default::default(),
                extra_headers: s.headers.clone(),
                dir: root.clone(),
                temp: root.join(format!("p{p}")),
                filename: Some(format!("stream{p}.{}", s.ext)),
                // 256 KiB min chunk so even a short test video splits
                config: engine::Config { connections: 8, min_chunk: 256 << 10, retries: 5, max_request: Some(MAX_REQUEST) },
                saved: None,
            };
            let tables = std::sync::Mutex::new(0usize);
            let on = |e: engine::Event| {
                if let engine::Event::Chunks(t) = e {
                    *tables.lock().unwrap() = t.len();
                }
            };
            let f = engine::run(job, &engine::Live::default(), &on, &tokio::sync::Notify::new()).await.unwrap();
            let size = std::fs::metadata(&f).unwrap().len();
            eprintln!("{}: {size} bytes in {:.1?}, {} chunks", s.label, t.elapsed(), tables.lock().unwrap());
            if let Some(want) = s.filesize {
                assert_eq!(size, want, "{} size", s.label);
            }
            files.push(f);
        }
        let joined = root.join("joined.mp4");
        let st = std::process::Command::new(bin.join("ffmpeg-x86_64-pc-windows-msvc.exe")).args(join_args(&files, &joined)).status().unwrap();
        assert!(st.success());
        eprintln!("joined: {} bytes", std::fs::metadata(&joined).unwrap().len());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Stage-1 Analyze timings on real sites: `cargo test real_analyze -- --ignored --nocapture`.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs network"]
    async fn real_analyze_timings() {
        use std::time::{Duration, Instant};
        let client = Client::builder().connect_timeout(Duration::from_secs(3)).timeout(Duration::from_secs(5)).build().unwrap();
        let h = Headers::default();
        for url in ["https://proof.ovh.net/files/10Mb.dat", "https://www.rust-lang.org/"] {
            for round in ["cold", "warm"] {
                let t = Instant::now();
                let p = engine::probe(&client, url, &h, &[]).await.unwrap();
                let probe = t.elapsed();
                let q = if p.html { quick_info(&client, url, &h).await.map(|q| q.title) } else { None };
                eprintln!("{round} {url}: probe {probe:.0?} (html {}, size {:?}) -> stage 1 {:.0?}, media {q:?}", p.html, p.total, t.elapsed());
            }
        }
        for round in ["cold", "warm"] {
            let t = Instant::now();
            let q = quick_info(&client, "https://www.youtube.com/watch?v=dQw4w9WgXcQ", &h).await.unwrap();
            eprintln!("{round} youtube oEmbed: {:.0?} -> {} / {:?}", t.elapsed(), q.title, q.thumbnail);
        }
    }

    /// Preset sizes on a real video: `cargo test real_sizes -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs network and the bundled yt-dlp"]
    fn real_sizes() {
        let exe = Path::new(env!("CARGO_MANIFEST_DIR")).join("binaries").join("yt-dlp").join("yt-dlp.exe");
        let out = std::process::Command::new(exe).args(["-J", "--no-playlist", "--", "https://www.youtube.com/watch?v=dQw4w9WgXcQ"]).output().unwrap();
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        eprintln!("duration {:?}", v["duration"]);
        for spec in ["bestvideo*+bestaudio/best", "bv*[height<=1080]+ba/b", "bv*[height<=720]+ba/b", "mp3:320"] {
            let picked = select(&v, spec).and_then(|s| pick_streams(&s).ok()).map(|p| p.streams.into_iter().map(|s| (s.format_id, s.filesize)).collect::<Vec<_>>());
            eprintln!("{spec}: {:?} <- {picked:?}", spec_size(&v, spec));
        }
    }
}

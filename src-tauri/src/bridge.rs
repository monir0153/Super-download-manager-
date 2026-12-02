//! Local bridge: browser extension -> app.
//! Listens on 127.0.0.1:17654 only. Accepts POST /add with body
//! {"url": "...", "kind"?: "file", "filename"?, "filesize"?, "referrer"?, "userAgent"?, "cookie"?}.
//! Only requests from browser-extension origins are accepted, so web pages can't push URLs.
//! TODO: replace with Native Messaging + shared-secret token (localhost port is weaker).

use serde::{Deserialize, Serialize};
use std::time::Duration;
use tauri::{Emitter, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::resolver::{self, Headers, Kind};

pub const PORT: u16 = 17654;
const MAX_REQUEST: usize = 64 * 1024; // cookie headers can be large

/// `kind: file` = a browser download the extension intercepted; the UI skips yt-dlp for it.
#[derive(Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Incoming {
    url: String,
    kind: Option<Kind>,
    filename: Option<String>,
    filesize: Option<u64>,
    #[serde(flatten)]
    headers: Headers,
}

pub fn start(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let listener = match TcpListener::bind(("127.0.0.1", PORT)).await {
            Ok(l) => l,
            Err(e) => {
                eprintln!("bridge bind fail: {e}");
                return;
            }
        };
        loop {
            let Ok((sock, _)) = listener.accept().await else { continue };
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let _ = tokio::time::timeout(Duration::from_secs(5), handle(app, sock)).await;
            });
        }
    });
}

struct Request {
    method: String,
    path: String,
    origin: Option<String>,
    body: Vec<u8>,
}

/// Read one HTTP/1.1 request: headers, then Content-Length bytes of body.
async fn read_request(sock: &mut TcpStream) -> Option<Request> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let n = sock.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > MAX_REQUEST {
            return None;
        }
    };

    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut start = lines.next()?.split(' ');
    let method = start.next()?.to_string();
    let path = start.next()?.to_string();
    let mut origin = None;
    let mut len = 0usize;
    for line in lines {
        let Some((k, v)) = line.split_once(':') else { continue };
        match k.trim().to_ascii_lowercase().as_str() {
            "origin" => origin = Some(v.trim().to_string()),
            "content-length" => len = v.trim().parse().ok()?,
            _ => {}
        }
    }
    if header_end + len > MAX_REQUEST {
        return None;
    }
    while buf.len() < header_end + len {
        let n = sock.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let body = buf[header_end..header_end + len].to_vec();
    Some(Request { method, path, origin, body })
}

fn is_extension_origin(origin: &str) -> bool {
    origin.starts_with("chrome-extension://") || origin.starts_with("moz-extension://")
}

async fn respond(sock: &mut TcpStream, status: &str, origin: Option<&str>) {
    let cors = origin
        .map(|o| format!("Access-Control-Allow-Origin: {o}\r\nAccess-Control-Allow-Headers: content-type\r\nAccess-Control-Allow-Methods: POST, OPTIONS\r\nVary: Origin\r\n"))
        .unwrap_or_default();
    let _ = sock
        .write_all(format!("HTTP/1.1 {status}\r\n{cors}Content-Length: 0\r\nConnection: close\r\n\r\n").as_bytes())
        .await;
}

async fn handle(app: tauri::AppHandle, mut sock: TcpStream) {
    let Some(req) = read_request(&mut sock).await else {
        respond(&mut sock, "400 Bad Request", None).await;
        return;
    };
    let origin = req.origin.as_deref().filter(|o| is_extension_origin(o));
    if origin.is_none() {
        eprintln!("bridge: rejected {} {} from origin {:?}", req.method, req.path, req.origin);
        respond(&mut sock, "403 Forbidden", None).await;
        return;
    }
    match (req.method.as_str(), req.path.as_str()) {
        ("OPTIONS", _) => respond(&mut sock, "204 No Content", origin).await,
        ("POST", "/add") => {
            let incoming = serde_json::from_slice::<Incoming>(&req.body)
                .ok()
                .filter(|i| resolver::validate_url(&i.url).is_ok() && i.headers.validate().is_ok());
            let Some(incoming) = incoming else {
                respond(&mut sock, "400 Bad Request", origin).await;
                return;
            };
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
            let _ = app.emit("incoming-url", incoming);
            respond(&mut sock, "204 No Content", origin).await;
        }
        _ => respond(&mut sock, "404 Not Found", origin).await,
    }
}

//! Step 1: probe the link with `Range: bytes=0-0` (implementation-plan §3.1).

use reqwest::header::{CONTENT_DISPOSITION, CONTENT_RANGE, CONTENT_TYPE, COOKIE, ETAG, LAST_MODIFIED, RANGE, REFERER, USER_AGENT};
use reqwest::{Client, RequestBuilder, Response, StatusCode};

use super::Error;
use crate::resolver::{url_basename, Headers};

pub struct Probe {
    /// File size, when the server tells it.
    pub total: Option<u64>,
    /// Server answered `206` with a size: chunks and resume are possible.
    pub ranged: bool,
    pub filename: String,
    /// ETag, else Last-Modified: changes when the file on the server changes.
    pub validator: Option<String>,
    /// The server sent a web page, not a file.
    pub html: bool,
}

/// GET with the browser context the extension forwarded (validated on add) and, for media streams,
/// the headers yt-dlp says the stream needs (`extra`, they win over the browser's).
pub fn request(client: &Client, url: &str, h: &Headers, extra: &[(String, String)]) -> RequestBuilder {
    let has = |k: &str| extra.iter().any(|(n, _)| n.eq_ignore_ascii_case(k));
    let mut r = client.get(url);
    for (k, v) in extra {
        // compressed bodies or a foreign Range would break byte offsets
        if !k.eq_ignore_ascii_case("accept-encoding") && !k.eq_ignore_ascii_case("range") {
            r = r.header(k.as_str(), v.as_str());
        }
    }
    if !has("user-agent") {
        r = r.header(USER_AGENT, h.user_agent.as_deref().unwrap_or(concat!("SDL/", env!("CARGO_PKG_VERSION"))));
    }
    if let Some(v) = h.referrer.as_ref().filter(|_| !has("referer")) {
        r = r.header(REFERER, v);
    }
    if let Some(v) = h.cookie.as_ref().filter(|_| !has("cookie")) {
        r = r.header(COOKIE, v);
    }
    r
}

pub async fn probe(client: &Client, url: &str, headers: &Headers, extra: &[(String, String)]) -> Result<Probe, Error> {
    let resp = request(client, url, headers, extra)
        .header(RANGE, "bytes=0-0")
        .send()
        .await
        .map_err(|e| Error::Other(e.to_string()))?;
    let (ranged, total) = match resp.status() {
        StatusCode::PARTIAL_CONTENT => {
            let total = header(&resp, CONTENT_RANGE).and_then(|v| parse_content_range(&v)).and_then(|(_, t)| t);
            (total.is_some(), total)
        }
        StatusCode::OK => (false, resp.content_length()),
        StatusCode::FORBIDDEN | StatusCode::GONE => return Err(Error::Expired),
        s => return Err(Error::Other(format!("Server answered HTTP {s}"))),
    };
    let validator = header(&resp, ETAG).or_else(|| header(&resp, LAST_MODIFIED));
    let filename = header(&resp, CONTENT_DISPOSITION)
        .and_then(|d| disposition_name(&d))
        .unwrap_or_else(|| percent_decode(&url_basename(resp.url().as_str())));
    let html = header(&resp, CONTENT_TYPE).is_some_and(|t| {
        let t = t.to_ascii_lowercase();
        t.starts_with("text/html") || t.starts_with("application/xhtml")
    });
    Ok(Probe { total, ranged, filename: sanitize_filename(&filename), validator, html })
}

fn header(resp: &Response, name: reqwest::header::HeaderName) -> Option<String> {
    resp.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string)
}

/// First byte of a `206` body, to check the server sent the range we asked for.
pub fn content_range_start(resp: &Response) -> Option<u64> {
    header(resp, CONTENT_RANGE).and_then(|v| parse_content_range(&v)).map(|(s, _)| s)
}

/// "bytes 0-0/1234" -> (0, Some(1234)); "bytes 0-0/*" -> (0, None)
fn parse_content_range(v: &str) -> Option<(u64, Option<u64>)> {
    let (range, total) = v.trim().strip_prefix("bytes ")?.split_once('/')?;
    let start = range.split_once('-')?.0.trim().parse().ok()?;
    Some((start, total.trim().parse().ok()))
}

/// `filename*=UTF-8''na%20me.zip` wins over `filename="name.zip"`.
fn disposition_name(d: &str) -> Option<String> {
    let mut plain = None;
    for part in d.split(';') {
        let Some((k, v)) = part.split_once('=') else { continue };
        let v = v.trim().trim_matches('"');
        match k.trim().to_ascii_lowercase().as_str() {
            "filename*" => return Some(percent_decode(v.rsplit_once('\'').map_or(v, |(_, name)| name))),
            "filename" => plain = Some(v.to_string()),
            _ => {}
        }
    }
    plain.filter(|n| !n.is_empty())
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = b
            .get(i + 1..i + 3)
            .filter(|_| b[i] == b'%')
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into()
}

/// Server-supplied names must not escape the download folder or use characters Windows rejects.
pub fn sanitize_filename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = base.chars().map(|c| if c.is_control() || r#"<>:"|?*"#.contains(c) { '_' } else { c }).collect();
    let clean = clean.trim().trim_matches('.').trim();
    if clean.is_empty() { "download".into() } else { clean.chars().take(200).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_headers() {
        assert_eq!(parse_content_range("bytes 0-0/1234"), Some((0, Some(1234))));
        assert_eq!(parse_content_range("bytes 500-999/*"), Some((500, None)));
        assert_eq!(parse_content_range("garbage"), None);
        assert_eq!(disposition_name(r#"attachment; filename="a b.zip""#).as_deref(), Some("a b.zip"));
        assert_eq!(disposition_name("attachment; filename=x.bin; filename*=UTF-8''na%C3%AFve%20file.zip").as_deref(), Some("naïve file.zip"));
        assert_eq!(disposition_name("inline").as_deref(), None);
        assert_eq!(percent_decode("My%20File.zip"), "My File.zip");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%4"), "%4");
    }

    #[test]
    fn sanitizes_names() {
        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename(r"..\..\Windows\evil.exe"), "evil.exe");
        assert_eq!(sanitize_filename("a:b*c?.txt"), "a_b_c_.txt");
        assert_eq!(sanitize_filename(".."), "download");
        assert_eq!(sanitize_filename("name. "), "name");
    }
}

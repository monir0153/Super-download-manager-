//! SDL chunk engine (implementation-plan §3.1): probe the link, split the file into chunks, download
//! every chunk at the same time into its own part file, re-split when a connection frees up, merge.

mod merge;
mod plan;
mod probe;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use reqwest::{header::RANGE, Client, StatusCode};
use tokio::sync::Notify;
use tokio::task::JoinSet;

use crate::resolver::Headers;
pub use merge::{part_path, unique_path};
pub use plan::{Range, UNKNOWN_END};
pub use probe::{probe, request, sanitize_filename, Probe};

pub const MIN_CHUNK: u64 = 1 << 20;
pub const RETRIES: u32 = 5;

#[derive(Debug)]
pub enum Error {
    /// Pause, cancel or delete stopped the job.
    Stopped,
    /// 403 / 410: the link needs refreshing.
    Expired,
    Other(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Error::Stopped => f.write_str("Stopped"),
            Error::Expired => f.write_str("Link expired"),
            Error::Other(m) => f.write_str(m),
        }
    }
}

impl From<String> for Error {
    fn from(m: String) -> Self {
        Error::Other(m)
    }
}

pub struct Config {
    pub connections: usize,
    pub min_chunk: u64,
    pub retries: u32,
    /// Largest range asked in one request inside a chunk (googlevideo slows down big ranges).
    pub max_request: Option<u64>,
}

/// What the database remembers from the last run, for resume.
pub struct Saved {
    pub total: u64,
    pub validator: Option<String>,
    pub chunks: Vec<Range>,
}

pub struct Job {
    pub url: String,
    pub headers: Headers,
    /// Extra request headers (media streams: yt-dlp's `http_headers`).
    pub extra_headers: Vec<(String, String)>,
    /// Final folder.
    pub dir: PathBuf,
    /// This download's part folder, `<temp>/<id>.sdl`.
    pub temp: PathBuf,
    /// Name picked earlier (browser download, or a previous probe); else the server's name.
    pub filename: Option<String>,
    pub config: Config,
    pub saved: Option<Saved>,
}

/// State changes the job manager writes to the database.
pub enum Event {
    Probed { total: Option<u64>, filename: String, resumable: bool, validator: Option<String> },
    /// The whole chunk table, after the split and after every re-split.
    Chunks(Vec<Range>),
    Merging,
}

/// Read by the job manager's 1 s progress tick.
#[derive(Default)]
pub struct Live {
    chunks: Mutex<Vec<Arc<ChunkLive>>>,
    pub merging: AtomicBool,
}

impl Live {
    /// Each chunk with the bytes it has that count toward the file.
    pub fn snapshot(&self) -> Vec<(Range, u64)> {
        self.chunks.lock().unwrap().iter().map(|c| (c.range(), c.done())).collect()
    }

    fn table(&self) -> Vec<Range> {
        self.chunks.lock().unwrap().iter().map(|c| c.range()).collect()
    }
}

struct ChunkLive {
    idx: u32,
    start: u64,
    /// Shrinks when a re-split hands the tail of this chunk to a new one.
    end: AtomicU64,
    /// Bytes in the part file.
    done: AtomicU64,
}

impl ChunkLive {
    fn new(r: Range, done: u64) -> Arc<Self> {
        Arc::new(ChunkLive { idx: r.idx, start: r.start, end: AtomicU64::new(r.end), done: AtomicU64::new(done) })
    }

    fn range(&self) -> Range {
        Range { idx: self.idx, start: self.start, end: self.end.load(Relaxed) }
    }

    fn done(&self) -> u64 {
        self.done.load(Relaxed).min(self.range().len())
    }

    fn finished(&self) -> bool {
        self.start + self.done.load(Relaxed) > self.end.load(Relaxed)
    }
}

pub fn client() -> Result<Client, Error> {
    Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| Error::Other(e.to_string()))
}

/// 1 s, 2 s, 4 s … 30 s
fn backoff(attempt: u32) -> Duration {
    Duration::from_secs((1u64 << attempt.saturating_sub(1).min(5)).min(30))
}

fn single() -> Range {
    Range { idx: 0, start: 0, end: UNKNOWN_END }
}

fn reset_dir(dir: &Path) -> Result<(), Error> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).map_err(|e| Error::Other(format!("Can't create {}: {e}", dir.display())))
}

pub async fn run(job: Job, live: &Live, on: &(dyn Fn(Event) + Send + Sync), stop: &Notify) -> Result<PathBuf, Error> {
    let client = client()?;
    let p = tokio::select! {
        p = probe::probe(&client, &job.url, &job.headers, &job.extra_headers) => p?,
        _ = stop.notified() => return Err(Error::Stopped),
    };
    let filename = job.filename.as_deref().map(sanitize_filename).filter(|n| n != "download").unwrap_or(p.filename);
    let total = p.total;
    let mut ranged = p.ranged && total.is_some_and(|t| t > 0);

    // resume only if the file on the server is the same one
    let saved = job.saved.as_ref().filter(|s| ranged && Some(s.total) == total && s.validator == p.validator && !s.chunks.is_empty());
    let mut table = match saved {
        Some(s) => {
            std::fs::create_dir_all(&job.temp).map_err(|e| Error::Other(e.to_string()))?;
            s.chunks.clone()
        }
        None => {
            reset_dir(&job.temp)?;
            if ranged { plan::split(total.unwrap_or(0), job.config.connections, job.config.min_chunk) } else { vec![single()] }
        }
    };
    on(Event::Probed { total, filename: filename.clone(), resumable: ranged, validator: p.validator.clone() });
    on(Event::Chunks(table.clone()));

    loop {
        match fetch_all(&client, &job, ranged, &table, live, on, stop).await {
            Ok(t) => {
                table = t;
                break;
            }
            Err(Fetch::NoRange) if ranged => {
                // server sent 200 instead of 206: one connection, from byte 0
                ranged = false;
                reset_dir(&job.temp)?;
                table = vec![single()];
                on(Event::Probed { total, filename: filename.clone(), resumable: false, validator: p.validator.clone() });
                on(Event::Chunks(table.clone()));
            }
            Err(Fetch::NoRange) => return Err(Error::Other("Server ignored the byte range".into())),
            Err(Fetch::Fail(e)) => return Err(e),
        }
    }

    live.merging.store(true, Relaxed);
    on(Event::Merging);
    let (temp, dir) = (job.temp.clone(), job.dir.clone());
    // not stoppable: a half-merged file is worse than waiting for the copy
    tokio::task::spawn_blocking(move || merge::merge(&temp, &table, total, &dir, &filename))
        .await
        .map_err(|e| Error::Other(e.to_string()))?
        .map_err(Error::Other)
}

enum Fetch {
    NoRange,
    Fail(Error),
}

enum ChunkErr {
    Throttled,
    NoRange,
    Fail(Error),
}

type ChunkResult = (Arc<ChunkLive>, u32, Result<(), ChunkErr>);

/// What every request of one download sends.
struct Req {
    url: String,
    headers: Headers,
    extra: Vec<(String, String)>,
    max_request: Option<u64>,
    ranged: bool,
    retries: u32,
}

/// All chunks at once; a freed connection takes a waiting chunk, else half of the biggest running one.
async fn fetch_all(
    client: &Client,
    job: &Job,
    ranged: bool,
    table: &[Range],
    live: &Live,
    on: &(dyn Fn(Event) + Send + Sync),
    stop: &Notify,
) -> Result<Vec<Range>, Fetch> {
    let cfg = &job.config;
    let chunks: Vec<Arc<ChunkLive>> = table
        .iter()
        .map(|r| {
            // resume: a chunk's progress is its part file size
            let done = if ranged { std::fs::metadata(part_path(&job.temp, r.idx)).map_or(0, |m| m.len()) } else { 0 };
            ChunkLive::new(*r, done)
        })
        .collect();
    *live.chunks.lock().unwrap() = chunks.clone();

    let mut pending: VecDeque<(Arc<ChunkLive>, u32)> = chunks.into_iter().filter(|c| !c.finished()).map(|c| (c, 0)).collect();
    let mut max_parallel = if ranged { cfg.connections.clamp(1, 32) } else { 1 };
    let mut next_idx = table.iter().map(|r| r.idx + 1).max().unwrap_or(0);
    let mut active: Vec<Arc<ChunkLive>> = Vec::new();
    let mut set: JoinSet<ChunkResult> = JoinSet::new();
    let fail = |e: Error| Fetch::Fail(e);
    let req = Arc::new(Req {
        url: job.url.clone(),
        headers: job.headers.clone(),
        extra: job.extra_headers.clone(),
        max_request: cfg.max_request,
        ranged,
        retries: cfg.retries,
    });

    loop {
        while set.len() < max_parallel {
            if let Some((c, throttles)) = pending.pop_front() {
                active.push(c.clone());
                let part = part_path(&job.temp, c.idx);
                set.spawn(fetch_chunk(client.clone(), req.clone(), c, part, throttles));
                continue;
            }
            let running: Vec<(Range, u64)> = active.iter().map(|c| (c.range(), c.done.load(Relaxed))).collect();
            let Some((victim, new)) = ranged.then(|| plan::resplit(&running, next_idx, cfg.min_chunk)).flatten() else { break };
            if let Some(v) = active.iter().find(|c| c.idx == victim) {
                v.end.store(new.start - 1, Relaxed);
            }
            // a part file with this number may be left from a crash before the table was saved
            File::create(part_path(&job.temp, new.idx)).map_err(|e| fail(Error::Other(e.to_string())))?;
            let c = ChunkLive::new(new, 0);
            live.chunks.lock().unwrap().push(c.clone());
            next_idx += 1;
            pending.push_back((c, 0));
            on(Event::Chunks(live.table()));
        }
        if set.is_empty() {
            return Ok(live.table());
        }
        let res = tokio::select! {
            _ = stop.notified() => {
                set.shutdown().await;
                return Err(fail(Error::Stopped));
            }
            Some(res) = set.join_next() => res,
        };
        let (c, throttles, r) = match res {
            Ok(x) => x,
            Err(e) => {
                set.shutdown().await;
                return Err(fail(Error::Other(e.to_string())));
            }
        };
        active.retain(|a| a.idx != c.idx);
        let err = match r {
            Ok(()) => continue,
            Err(ChunkErr::Throttled) if throttles < cfg.retries => {
                // 429 / 503: one connection less, this chunk waits for the next free one
                max_parallel = set.len().max(1);
                pending.push_back((c, throttles + 1));
                continue;
            }
            Err(ChunkErr::Throttled) => Fetch::Fail(Error::Other("Server keeps refusing connections (HTTP 429/503)".into())),
            Err(ChunkErr::NoRange) => Fetch::NoRange,
            Err(ChunkErr::Fail(e)) => Fetch::Fail(e),
        };
        set.shutdown().await;
        return Err(err);
    }
}

async fn fetch_chunk(client: Client, req: Arc<Req>, c: Arc<ChunkLive>, part: PathBuf, throttles: u32) -> ChunkResult {
    if throttles > 0 {
        tokio::time::sleep(backoff(throttles)).await;
    }
    let r = fetch_with_retry(&client, &req, &c, &part).await;
    (c, throttles, r)
}

/// Retry with backoff; the attempt count resets whenever bytes arrived.
async fn fetch_with_retry(client: &Client, req: &Req, c: &ChunkLive, part: &Path) -> Result<(), ChunkErr> {
    let ranged = req.ranged;
    let io = |e: std::io::Error| ChunkErr::Fail(Error::Other(format!("Can't write part file: {e}")));
    // shortcut: blocking std::fs writes inside the task (small, page-cache fast); a pause then never
    // leaves a write in flight on another thread. Move to a writer thread if disks prove slow.
    // not append mode: Windows refuses set_len on append-only handles
    let mut file = OpenOptions::new().create(true).write(true).truncate(false).open(part).map_err(io)?;
    let mut attempt = 0;
    loop {
        if !ranged {
            file.set_len(0).map_err(io)?;
            c.done.store(0, Relaxed);
        }
        file.seek(SeekFrom::End(0)).map_err(io)?;
        let before = c.done.load(Relaxed);
        let msg = match fetch_once(client, req, c, &mut file).await {
            // one capped request done, the chunk isn't: ask for the next range
            Ok(()) if ranged && !c.finished() => {
                attempt = 0;
                continue;
            }
            Ok(()) => {
                // drop bytes written past an end that a re-split moved
                let len = c.range().len();
                if file.metadata().map_err(io)?.len() > len {
                    file.set_len(len).map_err(io)?;
                }
                return Ok(());
            }
            Err(Once::Retry(msg)) => msg,
            Err(Once::Stop(e)) => return Err(e),
        };
        attempt = if c.done.load(Relaxed) > before { 1 } else { attempt + 1 };
        if attempt > req.retries {
            return Err(ChunkErr::Fail(Error::Other(msg)));
        }
        tokio::time::sleep(backoff(attempt)).await;
    }
}

enum Once {
    Retry(String),
    Stop(ChunkErr),
}

/// One request: the rest of the chunk, or at most `max_request` bytes of it.
async fn fetch_once(client: &Client, req: &Req, c: &ChunkLive, file: &mut File) -> Result<(), Once> {
    let ranged = req.ranged;
    let pos = c.start + c.done.load(Relaxed);
    let end = c.end.load(Relaxed);
    if ranged && pos > end {
        return Ok(());
    }
    let req_end = match req.max_request {
        Some(m) if ranged => end.min(pos + m.max(1) - 1),
        _ => end,
    };
    let mut r = probe::request(client, &req.url, &req.headers, &req.extra);
    if ranged {
        r = r.header(RANGE, format!("bytes={pos}-{req_end}"));
    }
    let mut resp = r.send().await.map_err(|e| Once::Retry(e.to_string()))?;
    let stop = |e: ChunkErr| Err(Once::Stop(e));
    match resp.status() {
        StatusCode::PARTIAL_CONTENT if ranged => {
            // a wrong range would corrupt the file silently
            if probe::content_range_start(&resp) != Some(pos) {
                return stop(ChunkErr::Fail(Error::Other("Server sent the wrong byte range".into())));
            }
        }
        StatusCode::OK if ranged => return stop(ChunkErr::NoRange),
        StatusCode::OK => {}
        StatusCode::FORBIDDEN | StatusCode::GONE => return stop(ChunkErr::Fail(Error::Expired)),
        StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE => return stop(ChunkErr::Throttled),
        s if s.is_server_error() => return Err(Once::Retry(format!("HTTP {s}"))),
        s => return stop(ChunkErr::Fail(Error::Other(format!("Server answered HTTP {s}")))),
    }
    while let Some(bytes) = resp.chunk().await.map_err(|e| Once::Retry(e.to_string()))? {
        let take = if ranged {
            let left = (c.end.load(Relaxed) + 1).saturating_sub(c.start + c.done.load(Relaxed));
            left.min(bytes.len() as u64) as usize
        } else {
            bytes.len()
        };
        file.write_all(&bytes[..take])
            .map_err(|e| Once::Stop(ChunkErr::Fail(Error::Other(format!("Can't write part file: {e}")))))?;
        c.done.fetch_add(take as u64, Relaxed);
        if ranged && c.finished() {
            return Ok(());
        }
    }
    if !ranged || c.start + c.done.load(Relaxed) > req_end {
        Ok(())
    } else {
        Err(Once::Retry("Connection closed early".into()))
    }
}

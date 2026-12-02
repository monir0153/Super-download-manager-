//! Engine against a local tokio HTTP server that serves ranges (or doesn't).

use std::net::SocketAddr;
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::*;

const KIB: u64 = 1024;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Ranges,
    /// Always 200 with the full body.
    NoRanges,
    /// 206 for the probe only, 200 for every chunk request.
    ProbeOnly,
    Forbidden,
}

#[derive(Clone)]
struct Opts {
    mode: Mode,
    etag: &'static str,
    /// Pause between 32 KiB pieces.
    pace: Duration,
    /// Only requests starting here are paced (None = all).
    slow_start: Option<u64>,
}

impl Default for Opts {
    fn default() -> Self {
        Opts { mode: Mode::Ranges, etag: "\"v1\"", pace: Duration::ZERO, slow_start: None }
    }
}

struct Server {
    url: String,
    /// Range of each request, in arrival order (None = no Range header).
    log: Arc<Mutex<Vec<Option<(u64, Option<u64>)>>>>,
    max_concurrent: Arc<AtomicUsize>,
}

fn body(n: u64) -> Vec<u8> {
    (0..n).map(|i| (i % 251) as u8 ^ (i / 251) as u8).collect()
}

async fn serve(data: Arc<Vec<u8>>, o: Opts) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let (now, max) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (log2, max2) = (log.clone(), max.clone());
    tokio::spawn(async move {
        loop {
            let Ok((sock, _)) = listener.accept().await else { return };
            let (data, o, log, now, max) = (data.clone(), o.clone(), log2.clone(), now.clone(), max2.clone());
            tokio::spawn(async move {
                let n = now.fetch_add(1, Relaxed) + 1;
                max.fetch_max(n, Relaxed);
                let _ = handle(sock, &data, &o, &log).await;
                now.fetch_sub(1, Relaxed);
            });
        }
    });
    Server { url: format!("http://{addr}/files/test.bin"), log, max_concurrent: max }
}

async fn handle(mut sock: TcpStream, data: &[u8], o: &Opts, log: &Mutex<Vec<Option<(u64, Option<u64>)>>>) -> std::io::Result<()> {
    let mut buf = Vec::new();
    let mut piece = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = sock.read(&mut piece).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&piece[..n]);
    }
    let head = String::from_utf8_lossy(&buf).to_ascii_lowercase();
    let range = head.lines().find_map(|l| l.strip_prefix("range: bytes=")).and_then(|r| {
        let (a, b) = r.trim().split_once('-')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()))
    });
    log.lock().unwrap().push(range);

    let len = data.len() as u64;
    let is_probe = range == Some((0, Some(0)));
    let (status, from, to) = match (o.mode, range) {
        (Mode::Forbidden, _) => ("403 Forbidden", 0, 0),
        (Mode::Ranges, Some((a, b))) | (Mode::ProbeOnly, Some((a, b))) if o.mode == Mode::Ranges || is_probe => {
            ("206 Partial Content", a, b.unwrap_or(len - 1).min(len - 1) + 1)
        }
        _ => ("200 OK", 0, len),
    };
    let mut head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nETag: {}\r\nConnection: close\r\n", to - from, o.etag);
    if status.starts_with("206") {
        head += &format!("Content-Range: bytes {from}-{}/{len}\r\n", to - 1);
    }
    sock.write_all(format!("{head}\r\n").as_bytes()).await?;
    let paced = !o.pace.is_zero() && o.slow_start.map_or(true, |s| range.map(|r| r.0) == Some(s));
    for piece in data[from as usize..to as usize].chunks(32 * 1024) {
        sock.write_all(piece).await?;
        if paced {
            tokio::time::sleep(o.pace).await;
        }
    }
    Ok(())
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("sdm-engine-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[derive(Default)]
struct Seen {
    resumable: Vec<bool>,
    tables: Vec<Vec<Range>>,
}

async fn run_job(url: &str, root: &Path, connections: usize, min_chunk: u64, saved: Option<Saved>) -> (Result<PathBuf, Error>, Seen) {
    run_capped(url, root, connections, min_chunk, saved, None).await
}

async fn run_capped(url: &str, root: &Path, connections: usize, min_chunk: u64, saved: Option<Saved>, max_request: Option<u64>) -> (Result<PathBuf, Error>, Seen) {
    let job = Job {
        url: url.into(),
        headers: Headers::default(),
        extra_headers: Vec::new(),
        dir: root.join("out"),
        temp: root.join("1.sdm"),
        filename: None,
        config: Config { connections, min_chunk, retries: 2, max_request },
        saved,
    };
    let seen = Mutex::new(Seen::default());
    let on = |e: Event| {
        let mut s = seen.lock().unwrap();
        match e {
            Event::Probed { resumable, .. } => s.resumable.push(resumable),
            Event::Chunks(t) => s.tables.push(t),
            Event::Merging => {}
        }
    };
    let r = run(job, &Live::default(), &on, &Notify::new()).await;
    (r, seen.into_inner().unwrap())
}

/// Request starts, without the probe.
fn starts(log: &Mutex<Vec<Option<(u64, Option<u64>)>>>) -> Vec<Option<u64>> {
    log.lock().unwrap().iter().skip(1).map(|r| r.map(|(a, _)| a)).collect()
}

/// The first `n` chunk requests, sorted: the ones started together, before any re-split.
fn first_starts(log: &Mutex<Vec<Option<(u64, Option<u64>)>>>, n: usize) -> Vec<Option<u64>> {
    let mut s = starts(log);
    s.truncate(n);
    s.sort();
    s
}

#[tokio::test(flavor = "multi_thread")]
async fn eight_parallel_chunks_merge_to_source() {
    let data = Arc::new(body(1024 * KIB + 77));
    let srv = serve(data.clone(), Opts { pace: Duration::from_millis(15), ..Default::default() }).await;
    let root = scratch("parallel");
    let (r, seen) = run_job(&srv.url, &root, 8, 64 * KIB, None).await;
    let out = r.unwrap();
    assert_eq!(out.file_name().unwrap(), "test.bin");
    assert_eq!(std::fs::read(&out).unwrap(), *data);
    assert_eq!(seen.resumable, [true]);
    assert_eq!(seen.tables[0], plan::split(data.len() as u64, 8, 64 * KIB));
    let want: Vec<_> = seen.tables[0].iter().map(|r| Some(r.start)).collect();
    assert_eq!(first_starts(&srv.log, 8), want);
    assert!(srv.max_concurrent.load(Relaxed) >= 8, "chunks ran together: max {}", srv.max_concurrent.load(Relaxed));
    assert!(!root.join("1.sdm").exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn finished_chunk_takes_half_of_slowest() {
    let data = Arc::new(body(2048 * KIB));
    // chunk 1 (starts at 1 MiB) is slow; chunk 0 finishes first and must split it
    let srv = serve(data.clone(), Opts { pace: Duration::from_millis(25), slow_start: Some(1024 * KIB), ..Default::default() }).await;
    let root = scratch("resplit");
    let (r, seen) = run_job(&srv.url, &root, 2, 64 * KIB, None).await;
    assert_eq!(std::fs::read(r.unwrap()).unwrap(), *data);
    let last = seen.tables.last().unwrap();
    assert!(last.len() > 2, "re-split happened: {last:?}");
    let first_new = seen.tables.iter().find(|t| t.len() == 3).unwrap();
    // chunk 1 shrank, new chunk 2 took its tail
    assert!(first_new[1].end < 2048 * KIB - 1);
    assert_eq!(first_new[2].start, first_new[1].end + 1);
    assert_eq!(first_new[2].end, 2048 * KIB - 1);
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn server_without_ranges_uses_one_connection() {
    let data = Arc::new(body(700 * KIB));
    let srv = serve(data.clone(), Opts { mode: Mode::NoRanges, ..Default::default() }).await;
    let root = scratch("norange");
    let (r, seen) = run_job(&srv.url, &root, 8, 64 * KIB, None).await;
    assert_eq!(std::fs::read(r.unwrap()).unwrap(), *data);
    assert_eq!(seen.resumable, [false]);
    assert_eq!(seen.tables, [vec![single()]]);
    assert_eq!(starts(&srv.log), [None]);
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn falls_back_when_server_sends_200_instead_of_206() {
    let data = Arc::new(body(900 * KIB));
    let srv = serve(data.clone(), Opts { mode: Mode::ProbeOnly, ..Default::default() }).await;
    let root = scratch("fallback");
    let (r, seen) = run_job(&srv.url, &root, 4, 64 * KIB, None).await;
    assert_eq!(std::fs::read(r.unwrap()).unwrap(), *data);
    assert_eq!(seen.resumable, [true, false]);
    assert_eq!(seen.tables.last().unwrap(), &vec![single()]);
    assert_eq!(starts(&srv.log).last().unwrap(), &None, "restart over one connection without Range");
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn resume_continues_each_chunk_from_its_part_size() {
    let data = Arc::new(body(1024 * KIB));
    let srv = serve(data.clone(), Opts { pace: Duration::from_millis(10), ..Default::default() }).await;
    let root = scratch("resume");
    let temp = root.join("1.sdm");
    std::fs::create_dir_all(&temp).unwrap();
    let chunks = plan::split(1024 * KIB, 4, 64 * KIB);
    // part sizes left by a killed run: 0, 100 bytes, complete, 1000 bytes
    let have = [0, 100, 256 * KIB, 1000];
    for (c, n) in chunks.iter().zip(have) {
        std::fs::write(part_path(&temp, c.idx), &data[c.start as usize..(c.start + n) as usize]).unwrap();
    }
    let saved = Saved { total: 1024 * KIB, validator: Some("\"v1\"".into()), chunks: chunks.clone() };
    let (r, _) = run_job(&srv.url, &root, 3, 64 * KIB, Some(saved)).await;
    assert_eq!(std::fs::read(r.unwrap()).unwrap(), *data);
    assert_eq!(first_starts(&srv.log, 3), [Some(0), Some(256 * KIB + 100), Some(768 * KIB + 1000)]);
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn restarts_when_file_changed_on_server() {
    let data = Arc::new(body(512 * KIB));
    let srv = serve(data.clone(), Opts { etag: "\"v2\"", pace: Duration::from_millis(10), ..Default::default() }).await;
    let root = scratch("changed");
    let temp = root.join("1.sdm");
    std::fs::create_dir_all(&temp).unwrap();
    let chunks = plan::split(512 * KIB, 2, 64 * KIB);
    std::fs::write(part_path(&temp, 0), vec![0xEE; 1000]).unwrap(); // stale bytes from the old file
    let saved = Saved { total: 512 * KIB, validator: Some("\"v1\"".into()), chunks };
    let (r, _) = run_job(&srv.url, &root, 2, 64 * KIB, Some(saved)).await;
    assert_eq!(std::fs::read(r.unwrap()).unwrap(), *data);
    assert_eq!(first_starts(&srv.log, 2), [Some(0), Some(256 * KIB)]);
    let _ = std::fs::remove_dir_all(&root);
}

/// Pause (or a killed app) mid-download, then resume from the saved chunk table.
#[tokio::test(flavor = "multi_thread")]
async fn stop_mid_download_then_resume() {
    let data = Arc::new(body(1024 * KIB));
    // 256 KiB chunks at 32 KiB / 40 ms: ~320 ms each, stopped at 120 ms
    let srv = serve(data.clone(), Opts { pace: Duration::from_millis(40), ..Default::default() }).await;
    let root = scratch("stop");
    let job = || Job {
        url: srv.url.clone(),
        headers: Headers::default(),
        extra_headers: Vec::new(),
        dir: root.join("out"),
        temp: root.join("1.sdm"),
        filename: None,
        config: Config { connections: 4, min_chunk: 64 * KIB, retries: 2, max_request: None },
        saved: None,
    };
    let table = Mutex::new(Vec::new());
    let on = |e: Event| {
        if let Event::Chunks(t) = e {
            *table.lock().unwrap() = t;
        }
    };
    let stop = Notify::new();
    let live = Live::default();
    let (r, _) = tokio::join!(run(job(), &live, &on, &stop), async {
        tokio::time::sleep(Duration::from_millis(120)).await;
        stop.notify_one();
    });
    assert!(matches!(r, Err(Error::Stopped)), "{r:?}");
    let had: Vec<(Range, u64)> = live.snapshot();
    assert!(had.iter().any(|(_, d)| *d > 0) && had.iter().all(|(r, d)| *d < r.len()), "stopped mid-way: {had:?}");

    let before = srv.log.lock().unwrap().len();
    let saved = Saved { total: 1024 * KIB, validator: Some("\"v1\"".into()), chunks: table.into_inner().unwrap() };
    let out = run(Job { saved: Some(saved), ..job() }, &Live::default(), &|_| {}, &Notify::new()).await.unwrap();
    assert_eq!(std::fs::read(out).unwrap(), *data);
    // every chunk continued from its part file size, none started over
    let resumed: Vec<u64> = srv.log.lock().unwrap()[before + 1..].iter().take(had.len()).map(|r| r.unwrap().0).collect();
    for (r, d) in &had {
        assert!(resumed.contains(&(r.start + d)), "chunk {} resumed at {}: {resumed:?}", r.idx, r.start + d);
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// googlevideo-style cap: no single request asks for more than `max_request` bytes.
#[tokio::test(flavor = "multi_thread")]
async fn ranges_are_capped_per_request() {
    let data = Arc::new(body(1024 * KIB + 5));
    let srv = serve(data.clone(), Opts::default()).await;
    let root = scratch("capped");
    let (r, _) = run_capped(&srv.url, &root, 2, 64 * KIB, None, Some(100 * KIB)).await;
    assert_eq!(std::fs::read(r.unwrap()).unwrap(), *data);
    let log = srv.log.lock().unwrap().clone();
    assert!(log.len() > 10, "a 1 MiB file over 100 KiB requests: {} requests", log.len());
    for (a, b) in log.into_iter().skip(1).map(Option::unwrap) {
        assert!(b.unwrap() - a < 100 * KIB, "request {a}-{b:?} is over the cap");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn forbidden_means_link_expired() {
    let srv = serve(Arc::new(body(10)), Opts { mode: Mode::Forbidden, ..Default::default() }).await;
    let root = scratch("expired");
    let (r, _) = run_job(&srv.url, &root, 8, 64 * KIB, None).await;
    assert!(matches!(r, Err(Error::Expired)));
    let _ = std::fs::remove_dir_all(&root);
}

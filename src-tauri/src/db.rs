//! SQLite store (implementation-plan §3.5). Part file sizes on disk are the truth for chunk progress,
//! so only chunk boundaries are stored.

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;
use std::path::Path;
use std::sync::Mutex;

use crate::engine::Range;
use crate::resolver::Headers;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS queues (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  max_active INTEGER NOT NULL DEFAULT 3,
  schedule TEXT,
  enabled INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE IF NOT EXISTS downloads (
  id INTEGER PRIMARY KEY,
  url TEXT NOT NULL,
  engine TEXT NOT NULL,
  format_id TEXT,
  dir TEXT NOT NULL,
  filename TEXT,
  total_bytes INTEGER,
  done_bytes INTEGER DEFAULT 0,
  status TEXT NOT NULL,
  error TEXT,
  resumable INTEGER,
  validator TEXT,
  connections INTEGER,
  category TEXT,
  tags TEXT,
  queue_id INTEGER REFERENCES queues(id),
  position INTEGER,
  speed_limit INTEGER,
  headers TEXT,
  gid TEXT,
  added_at INTEGER NOT NULL,
  finished_at INTEGER
);
CREATE TABLE IF NOT EXISTS chunks (
  download_id INTEGER NOT NULL REFERENCES downloads(id) ON DELETE CASCADE,
  idx INTEGER NOT NULL,
  start INTEGER NOT NULL,
  end INTEGER NOT NULL,
  PRIMARY KEY (download_id, idx)
);
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
-- history shown in the Log tab: every failed attempt, retry and fallback, kept across retries and restarts
CREATE TABLE IF NOT EXISTS events (
  download_id INTEGER NOT NULL REFERENCES downloads(id) ON DELETE CASCADE,
  at INTEGER NOT NULL,
  message TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS events_download ON events (download_id);
-- media streams fetched by the chunk engine (video, audio): what was probed, for resume
CREATE TABLE IF NOT EXISTS parts (
  download_id INTEGER NOT NULL REFERENCES downloads(id) ON DELETE CASCADE,
  part INTEGER NOT NULL,
  format_id TEXT NOT NULL,
  total INTEGER,
  validator TEXT,
  PRIMARY KEY (download_id, part)
);
INSERT OR IGNORE INTO queues (id, name, max_active) VALUES (1, 'Main', 3);
";

const COLUMNS: &str = "id, url, engine, format_id, dir, filename, total_bytes, done_bytes, status, error, resumable, validator, connections, headers, added_at, finished_at, category";

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub id: i64,
    pub url: String,
    /// 'sdm' | 'aria2' | 'ytdlp'
    pub engine: String,
    pub format_id: Option<String>,
    pub dir: String,
    pub filename: Option<String>,
    pub total_bytes: Option<i64>,
    pub done_bytes: i64,
    /// queued | active | paused | merging | done | failed
    pub status: String,
    pub error: Option<String>,
    pub resumable: Option<bool>,
    pub validator: Option<String>,
    pub connections: Option<i64>,
    /// Cookies stay in the backend.
    #[serde(skip)]
    pub headers: Headers,
    pub added_at: i64,
    pub finished_at: Option<i64>,
    /// Video | Music | Documents | Compressed | Programs | Other (picked by the UI on add).
    pub category: Option<String>,
}

impl Download {
    fn from_row(r: &Row) -> rusqlite::Result<Self> {
        let headers: Option<String> = r.get(13)?;
        Ok(Download {
            id: r.get(0)?,
            url: r.get(1)?,
            engine: r.get(2)?,
            format_id: r.get(3)?,
            dir: r.get(4)?,
            filename: r.get(5)?,
            total_bytes: r.get(6)?,
            done_bytes: r.get::<_, Option<i64>>(7)?.unwrap_or(0),
            status: r.get(8)?,
            error: r.get(9)?,
            resumable: r.get(10)?,
            validator: r.get(11)?,
            connections: r.get(12)?,
            headers: headers.and_then(|h| serde_json::from_str(&h).ok()).unwrap_or_default(),
            added_at: r.get(14)?,
            finished_at: r.get(15)?,
            category: r.get(16)?,
        })
    }
}

pub struct New<'a> {
    pub url: &'a str,
    pub engine: &'a str,
    pub format_id: &'a str,
    pub dir: &'a str,
    pub filename: Option<&'a str>,
    pub connections: i64,
    pub headers: &'a Headers,
    pub category: Option<&'a str>,
    /// Added paused instead of queued.
    pub paused: bool,
}

pub struct Db(Mutex<Connection>);

/// Chunks of media part `p` are stored with `idx + p * PART_STRIDE` (part 0 = plain files).
const PART_STRIDE: u32 = 1_000_000;

/// What the engine probed for one media stream.
pub struct Part {
    pub format_id: String,
    pub total: Option<u64>,
    pub validator: Option<String>,
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

type Res<T> = Result<T, String>;

fn err(e: rusqlite::Error) -> String {
    format!("Database error: {e}")
}

impl Db {
    pub fn open(path: &Path) -> Res<Db> {
        let c = Connection::open(path).map_err(err)?;
        c.execute_batch("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL;").map_err(err)?;
        c.execute_batch(SCHEMA).map_err(err)?;
        // rows from before the SDL -> SDM rename
        c.execute("UPDATE downloads SET engine = 'sdm' WHERE engine = 'sdl'", []).map_err(err)?;
        Ok(Db(Mutex::new(c)))
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// On launch: downloads that were running when the app died go back to the queue.
    pub fn restore(&self) -> Res<()> {
        self.conn().execute("UPDATE downloads SET status = 'queued' WHERE status IN ('active', 'merging')", []).map_err(err)?;
        Ok(())
    }

    pub fn insert(&self, n: New) -> Res<Download> {
        let id = {
            let c = self.conn();
            let headers = serde_json::to_string(n.headers).map_err(|e| e.to_string())?;
            c.execute(
                "INSERT INTO downloads (url, engine, format_id, dir, filename, connections, headers, status, queue_id, position, added_at, category)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, (SELECT IFNULL(MAX(position), 0) + 1 FROM downloads), ?9, ?10)",
                params![n.url, n.engine, n.format_id, n.dir, n.filename, n.connections, headers, if n.paused { "paused" } else { "queued" }, now(), n.category],
            )
            .map_err(err)?;
            c.last_insert_rowid()
        };
        self.get(id)?.ok_or_else(|| "Insert failed".into())
    }

    pub fn get(&self, id: i64) -> Res<Option<Download>> {
        self.conn()
            .query_row(&format!("SELECT {COLUMNS} FROM downloads WHERE id = ?1"), [id], Download::from_row)
            .optional()
            .map_err(err)
    }

    /// Newest first.
    pub fn list(&self) -> Res<Vec<Download>> {
        self.query(&format!("SELECT {COLUMNS} FROM downloads ORDER BY id DESC"))
    }

    /// Queue order.
    pub fn queued(&self) -> Res<Vec<Download>> {
        self.query(&format!("SELECT {COLUMNS} FROM downloads WHERE status = 'queued' ORDER BY position, id"))
    }

    fn query(&self, sql: &str) -> Res<Vec<Download>> {
        let c = self.conn();
        let mut st = c.prepare(sql).map_err(err)?;
        let rows = st.query_map([], Download::from_row).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    pub fn set_status(&self, id: i64, status: &str, error: Option<&str>) -> Res<()> {
        let finished = (status == "done").then(now);
        self.conn()
            .execute("UPDATE downloads SET status = ?2, error = ?3, finished_at = ?4 WHERE id = ?1", params![id, status, error, finished])
            .map_err(err)?;
        Ok(())
    }

    pub fn set_probe(&self, id: i64, total: Option<u64>, filename: &str, resumable: bool, validator: Option<&str>) -> Res<()> {
        self.conn()
            .execute(
                "UPDATE downloads SET total_bytes = ?2, filename = ?3, resumable = ?4, validator = ?5 WHERE id = ?1",
                params![id, total.map(|t| t as i64), filename, resumable, validator],
            )
            .map_err(err)?;
        Ok(())
    }

    pub fn set_progress(&self, id: i64, done: u64) -> Res<()> {
        self.conn().execute("UPDATE downloads SET done_bytes = ?2 WHERE id = ?1", params![id, done as i64]).map_err(err)?;
        Ok(())
    }

    pub fn set_filename(&self, id: i64, filename: &str) -> Res<()> {
        self.conn().execute("UPDATE downloads SET filename = ?2 WHERE id = ?1", params![id, filename]).map_err(err)?;
        Ok(())
    }

    pub fn set_url(&self, id: i64, url: &str) -> Res<()> {
        self.conn().execute("UPDATE downloads SET url = ?2 WHERE id = ?1", params![id, url]).map_err(err)?;
        Ok(())
    }

    pub fn delete(&self, id: i64) -> Res<()> {
        self.conn().execute("DELETE FROM downloads WHERE id = ?1", [id]).map_err(err)?;
        Ok(())
    }

    pub fn chunks(&self, id: i64, part: u32) -> Res<Vec<Range>> {
        let c = self.conn();
        let base = part * PART_STRIDE;
        let mut st = c
            .prepare("SELECT idx, start, end FROM chunks WHERE download_id = ?1 AND idx >= ?2 AND idx < ?3 ORDER BY idx")
            .map_err(err)?;
        let rows = st
            .query_map(params![id, base, base + PART_STRIDE], |r| {
                Ok(Range { idx: r.get::<_, u32>(0)? - base, start: r.get::<_, i64>(1)? as u64, end: r.get::<_, i64>(2)? as u64 })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    pub fn set_chunks(&self, id: i64, part: u32, chunks: &[Range]) -> Res<()> {
        let base = part * PART_STRIDE;
        let mut c = self.conn();
        let tx = c.transaction().map_err(err)?;
        tx.execute("DELETE FROM chunks WHERE download_id = ?1 AND idx >= ?2 AND idx < ?3", params![id, base, base + PART_STRIDE])
            .map_err(err)?;
        for r in chunks {
            tx.execute(
                "INSERT INTO chunks (download_id, idx, start, end) VALUES (?1, ?2, ?3, ?4)",
                params![id, r.idx + base, r.start as i64, r.end as i64],
            )
            .map_err(err)?;
        }
        tx.commit().map_err(err)
    }

    /// Forget every chunk and media part (cancel: the partial data is gone).
    pub fn clear_chunks(&self, id: i64) -> Res<()> {
        let c = self.conn();
        c.execute("DELETE FROM chunks WHERE download_id = ?1", [id]).map_err(err)?;
        c.execute("DELETE FROM parts WHERE download_id = ?1", [id]).map_err(err)?;
        Ok(())
    }

    pub fn part(&self, id: i64, part: u32) -> Res<Option<Part>> {
        self.conn()
            .query_row("SELECT format_id, total, validator FROM parts WHERE download_id = ?1 AND part = ?2", params![id, part], |r| {
                Ok(Part { format_id: r.get(0)?, total: r.get::<_, Option<i64>>(1)?.map(|t| t as u64), validator: r.get(2)? })
            })
            .optional()
            .map_err(err)
    }

    pub fn set_part(&self, id: i64, part: u32, p: &Part) -> Res<()> {
        self.conn()
            .execute(
                "INSERT INTO parts (download_id, part, format_id, total, validator) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(download_id, part) DO UPDATE SET format_id = excluded.format_id, total = excluded.total, validator = excluded.validator",
                params![id, part, p.format_id, p.total.map(|t| t as i64), p.validator],
            )
            .map_err(err)?;
        Ok(())
    }

    pub fn add_event(&self, id: i64, message: &str) -> Res<()> {
        self.conn().execute("INSERT INTO events (download_id, at, message) VALUES (?1, ?2, ?3)", params![id, now(), message]).map_err(err)?;
        Ok(())
    }

    /// (unix time, message), oldest first.
    pub fn events(&self, id: i64) -> Res<Vec<(i64, String)>> {
        let c = self.conn();
        let mut st = c.prepare("SELECT at, message FROM events WHERE download_id = ?1 ORDER BY rowid").map_err(err)?;
        let rows = st.query_map([id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    pub fn setting(&self, key: &str) -> Option<serde_json::Value> {
        self.conn()
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get::<_, String>(0))
            .optional()
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_str(&v).ok())
    }

    pub fn set_setting(&self, key: &str, value: &serde_json::Value) -> Res<()> {
        self.conn()
            .execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value.to_string()],
            )
            .map_err(err)?;
        Ok(())
    }

    pub fn max_active(&self) -> usize {
        self.conn().query_row("SELECT max_active FROM queues WHERE id = 1", [], |r| r.get::<_, i64>(0)).map_or(3, |n| n.max(1) as usize)
    }

    pub fn set_max_active(&self, n: i64) -> Res<()> {
        self.conn().execute("UPDATE queues SET max_active = ?1 WHERE id = 1", [n]).map_err(err)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_downloads_chunks_and_restores() {
        let path = std::env::temp_dir().join(format!("sdm-db-test-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = Db::open(&path).unwrap();
        assert_eq!(db.max_active(), 3);
        let h = Headers { cookie: Some("s=1".into()), ..Default::default() };
        let d = db
            .insert(New { url: "https://a.b/f.zip", engine: "sdm", format_id: "file", dir: "C:/x", filename: None, connections: 8, headers: &h, category: Some("Compressed"), paused: false })
            .unwrap();
        assert_eq!(d.status, "queued");
        assert_eq!(d.category.as_deref(), Some("Compressed"));
        assert_eq!(d.headers.cookie.as_deref(), Some("s=1"));
        assert!(!serde_json::to_string(&d).unwrap().contains("s=1"), "cookie never sent to the UI");

        let t = [Range { idx: 0, start: 0, end: 9 }, Range { idx: 1, start: 10, end: crate::engine::UNKNOWN_END }];
        db.set_chunks(d.id, 0, &t).unwrap();
        assert_eq!(db.chunks(d.id, 0).unwrap(), t);
        // media part 1 is stored apart from part 0
        let a = [Range { idx: 0, start: 0, end: 99 }];
        db.set_chunks(d.id, 1, &a).unwrap();
        assert_eq!(db.chunks(d.id, 1).unwrap(), a);
        assert_eq!(db.chunks(d.id, 0).unwrap(), t);
        db.set_part(d.id, 1, &Part { format_id: "251".into(), total: Some(100), validator: None }).unwrap();
        assert_eq!(db.part(d.id, 1).unwrap().unwrap().total, Some(100));

        // failures survive the status change of a retry
        db.add_event(d.id, "Attempt 1 failed: HTTP Error 403").unwrap();
        db.set_status(d.id, "queued", None).unwrap();
        assert_eq!(db.events(d.id).unwrap()[0].1, "Attempt 1 failed: HTTP Error 403");

        db.set_status(d.id, "active", None).unwrap();
        drop(db);
        let db = Db::open(&path).unwrap(); // relaunch
        db.restore().unwrap();
        assert_eq!(db.queued().unwrap().len(), 1);

        db.set_setting("connections", &serde_json::json!(4)).unwrap();
        assert_eq!(db.setting("connections"), Some(serde_json::json!(4)));
        db.delete(d.id).unwrap();
        assert!(db.chunks(d.id, 0).unwrap().is_empty(), "chunks cascade");
        assert!(db.events(d.id).unwrap().is_empty(), "events cascade");
        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("db-wal"));
        let _ = std::fs::remove_file(path.with_extension("db-shm"));
    }
}

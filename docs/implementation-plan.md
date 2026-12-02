# SDL (Super Download Manager) — Implementation Plan

Goal: one desktop download manager that takes IDM's engine, queues and browser capture
and FDM's modern UI, torrents and media tools. Source lists: [idm-fdm-features.md](idm-fdm-features.md).

The project is renamed from **VDL** to **SDL — Super Download Manager** (Phase 0, task 1).

Core of the product: an IDM-style chunk engine. Every HTTP/HTTPS file is split into chunks,
each chunk is downloaded to its own part file over its own connection, all chunks start at the
same time, and the parts are merged into the final file when all are done.

Rule for every phase: build our own code only where it is the product (the chunk engine, the UI,
the queue). Reuse aria2, yt-dlp and ffmpeg for everything else.

---

## 1. Where we are (v0.1, still named VDL in code)

Done today:
- Paste URL → `yt-dlp -J` → format list (best, per-resolution, mp3 320/128) → download with progress.
- Plain files, FTP, SFTP → aria2c, 16 connections, resume via `.aria2` control file.
- MV3 extension: ⬇ button on videos, "Download with VDL" context menu, catches browser downloads
  with cookies / referrer / user agent → `127.0.0.1:17654` bridge.
- Save-folder picker (remembered in `localStorage`).

Missing basics: no persistence, no pause / resume / cancel, no queue limit, no settings,
no own chunk engine. Every download is a separate sidecar process; the list is lost on restart.

---

## 2. Combined feature set

What we take, and from where. ✱ = differs from both, explained in the note.

| Area | Take | From |
|---|---|---|
| Engine | Own chunk engine: split into part files, all chunks parallel, dynamic re-split, merge | IDM |
| Engine | Resume per chunk, refresh expired URL, per-chunk progress view | IDM |
| Protocols | HTTP / HTTPS (SDL engine), FTP / SFTP (aria2), HLS / DASH (yt-dlp) | both |
| Protocols | BitTorrent + magnet (aria2) | FDM |
| Capture | Extension: video button, link menu, catch downloads, skip list, min size, Alt to bypass | IDM |
| Capture | "Download all links" / "selected links" | both |
| Input | Clipboard watcher, drag-drop, batch with wildcards, import / export list, CLI | IDM |
| Organize | Categories by file extension with own folder ✱ + free tags | IDM categories + FDM tags |
| Queues | Multiple named queues, each with schedule and concurrency, priority inside queue | IDM queues + FDM priority |
| Speed | Traffic modes (Snail / Low / Medium / High / Unlimited) + per-download limit | FDM modes, IDM per-download |
| Finish | Notification, open file / folder, antivirus scan, shutdown / sleep after queue | both |
| Media | Format pick, playlists, subtitles, audio extract, convert, preview while downloading | FDM + current VDL |
| Security | Site logins in OS credential store | IDM (stored safer) |
| UI | FDM-style flat window + IDM sidebar + IDM chunk bar, dark / light | combined |
| Platform | Windows first; Tauri keeps macOS / Linux open | FDM |

✱ Categories: IDM's extension → folder rules are the useful part; FDM tags are kept as optional
labels. Both are just columns on a download row.

Skipped (see §7): IDM dial-up, IDM site grabber (late optional), FDM remote control (late optional),
ZIP preview (late optional), skins.

---

## 3. Architecture

### 3.0 Which engine downloads what

| URL | Engine |
|---|---|
| `http(s)://` direct file (or yt-dlp says "Unsupported URL" / generic direct) | **SDL chunk engine** |
| Download caught by the browser extension (`kind: file`) | **SDL chunk engine** |
| `http(s)://` page with media (YouTube, Facebook, …), HLS, DASH | yt-dlp |
| `ftp://`, `sftp://` | aria2 |
| `magnet:`, `.torrent` | aria2 |

### 3.1 SDL chunk engine (new `engine/` module, Rust)

Built on `reqwest` (streaming, rustls, SOCKS) + `tokio`.

**Step 1 — Probe**
- `GET` with `Range: bytes=0-0`.
- Read: status `206` and `Content-Range` total → range support and size;
  `Content-Disposition` → file name; `ETag` / `Last-Modified` → validator for resume.
- No `206`, or no size → single connection, one part, not resumable (pause or crash restarts from 0).

**Step 2 — Split**
- `connections` = setting, default 8, range 1–32.
- `chunk_count = min(connections, ceil(size / min_chunk_size))`, `min_chunk_size` default 1 MiB.
- Chunk `i` covers `[start_i, end_i]`, equal sizes, last chunk takes the remainder.

```
file 800 MB, 8 connections
part-00 [  0 – 100 MB)   part-01 [100 – 200 MB)   ...   part-07 [700 – 800 MB)
```

**Step 3 — Download all chunks at the same time**
- One tokio task per chunk, all started together.
- Each task sends `Range: bytes=<start+done>-<end>` and appends to its own part file:

```
<temp dir>/<download id>.sdl/
  part-00
  part-01
  ...
  part-07
```

- A chunk's progress = its part file size, so resume needs no extra bookkeeping beyond the chunk table.
- Shared token bucket across all chunks (and all downloads) for speed limits.
- Max connections per server (setting, default 8) caps the total across downloads to one host.

**Step 4 — Dynamic re-split (IDM behaviour)**
- When a chunk finishes and others are still running, find the chunk with the most bytes left.
- If it has more than `2 × min_chunk_size` left: shrink its end to the middle of its remaining range,
  start a new chunk (new part file) for the second half on the freed connection.
- Shrinking is safe: the running task checks its `end` (atomic) after each write and stops there;
  extra bytes past `end` are truncated before merge.
- Result: all connections stay busy until the last bytes, slow connections don't hold the file.

**Step 5 — Errors and retries**
- Per-chunk retry with backoff (1 s, 2 s, 4 s … max 30 s, N attempts from settings).
- Server returns `200` instead of `206` mid-download → drop to single connection, restart from 0.
- `429` / `503` → lower the connection count for that host and retry.
- `403` / `410` → mark download "Link expired", offer **Refresh URL** (keeps all part files).

**Step 6 — Merge**
- When every chunk is done: check free space ≥ file size, then stream-copy parts in order
  (by start offset) into `<final name>.sdl-tmp`, verify total size, rename to final name,
  delete the `.sdl` folder.
- Optional checksum check after merge (MD5 / SHA-1 / SHA-256).
- Status `merging` is shown in the UI with its own progress.

**Step 7 — Resume after pause, crash or restart**
- Chunk table in SQLite (§3.5) holds `start`, `end` per chunk; `done` = part file size on disk.
- On resume: probe again; if `ETag` / `Last-Modified` / size changed → warn and restart from 0,
  else continue every unfinished chunk from `start + done`.
- Pause = cancel chunk tasks; part files stay.

**Progress events**
- Engine sums bytes per chunk; job manager emits one batched `jobs-progress` event per second
  with total %, speed, ETA and the chunk list (for the chunk bar).

Trade-off of separate part files (chosen to match IDM): merge needs free space for a second copy
and extra time for very large files. A later setting can write all chunks into one preallocated
file at their offsets instead (no merge); the chunk logic stays the same.

### 3.2 aria2 daemon (FTP, SFTP, BitTorrent only)

Start aria2c once, in RPC mode, when the first FTP / SFTP / torrent job needs it:

```
aria2c --enable-rpc --rpc-listen-port=<free port> --rpc-secret=<random per launch>
       --rpc-listen-all=false --continue=true --max-concurrent-downloads=1000
       --file-allocation=none --auto-file-renaming=true
```

| Feature | aria2 RPC |
|---|---|
| Add FTP / SFTP / magnet / torrent | `aria2.addUri`, `aria2.addTorrent` |
| Pause / resume / cancel | `aria2.pause`, `aria2.unpause`, `aria2.remove` |
| Progress | `aria2.tellActive` |
| Speed limits | `aria2.changeGlobalOption`, `aria2.changeOption` |
| Torrent files / peers / seeding | `aria2.getFiles`, `aria2.getPeers`, `select-file`, `seed-ratio`, `seed-time` |

### 3.3 yt-dlp stays per-job (media)

- Keep current `downloader.rs` path for media.
- Pause = kill child; resume = re-run same args (yt-dlp continues `.part` files).
- Speed limit = `--limit-rate`; applies when the job (re)starts.
- Parallel fragments already on (`--concurrent-fragments 16`).

### 3.4 Job manager (new `jobs.rs`)

Single owner of all downloads, all three engines:
- Holds queues, starts jobs when a slot is free, applies limits, retries failures.
- Concurrency counted across all engines together.
- Commands from UI: `add`, `pause`, `resume`, `cancel`, `delete(with_file)`, `retry`, `move`,
  `set_limit`, `refresh_url`.
- Writes every state change to SQLite; UI reads from the job manager, never from engines.

### 3.5 Persistence: SQLite (`rusqlite`, bundled) in app data dir

```sql
CREATE TABLE downloads (
  id INTEGER PRIMARY KEY,
  url TEXT NOT NULL,
  engine TEXT NOT NULL,          -- 'sdl' | 'aria2' | 'ytdlp'
  format_id TEXT,
  dir TEXT NOT NULL,
  filename TEXT,
  total_bytes INTEGER,
  done_bytes INTEGER DEFAULT 0,
  status TEXT NOT NULL,          -- queued|active|paused|merging|done|failed|seeding
  error TEXT,
  resumable INTEGER,             -- server supports Range
  validator TEXT,                -- ETag or Last-Modified at first probe
  connections INTEGER,           -- chunk count wanted for this download
  category TEXT,
  tags TEXT,                     -- JSON array
  queue_id INTEGER REFERENCES queues(id),
  position INTEGER,              -- order inside queue
  speed_limit INTEGER,           -- bytes/s, NULL = none
  headers TEXT,                  -- JSON: referrer, userAgent, cookie
  gid TEXT,                      -- aria2 id while active
  added_at INTEGER NOT NULL,
  finished_at INTEGER
);
CREATE TABLE chunks (            -- SDL engine only
  download_id INTEGER NOT NULL REFERENCES downloads(id) ON DELETE CASCADE,
  idx INTEGER NOT NULL,          -- part file number
  start INTEGER NOT NULL,
  end INTEGER NOT NULL,          -- inclusive; shrinks on re-split
  PRIMARY KEY (download_id, idx)
);
CREATE TABLE queues (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  max_active INTEGER NOT NULL DEFAULT 3,
  schedule TEXT,                 -- JSON: start, stop, days, on_finish
  enabled INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);  -- JSON values
```

Bytes done per chunk are not stored: the part file size on disk is the truth.
On launch: rows with `status='active'` become `queued` and restart.

### 3.6 Crates and Tauri plugins to add (only when the phase needs them)

| Need | Add | Phase |
|---|---|---|
| Chunk engine HTTP | `reqwest` (stream, rustls-tls, socks), `futures-util` | 0 |
| SQLite | `rusqlite` (bundled) | 0 |
| Tray icon | `tauri` feature `tray-icon` | 1 |
| Toasts | `tauri-plugin-notification` | 1 |
| Clipboard watch | `tauri-plugin-clipboard-manager` | 3 |
| One instance, CLI args, magnet links | `tauri-plugin-single-instance`, `tauri-plugin-deep-link` | 3 / 5 |
| Start with Windows | `tauri-plugin-autostart` | 2 |
| Prevent sleep | `windows-sys` (`SetThreadExecutionState`) | 2 |
| Site logins | `keyring` (Windows Credential Manager) | 6 |
| Checksums | `sha2`, `md-5`, `sha1` | 6 |
| App auto-update | `tauri-plugin-updater` | 7 |

---

## 4. UI design (combined)

FDM's flat, single-window layout; IDM's sidebar and per-chunk detail.
Full design system, tokens, components and screens: [ui-design-plan.md](ui-design-plan.md).

```
┌──────────────────────────────────────────────────────────────────────────────┐
│ [+ Add] [▶ Resume] [⏸ Pause] [■ Stop all] [🗑 Delete] │ [Queue ▶/■] [⏰] [⚙] │ 🔍 search │
├──────────────┬───────────────────────────────────────────────────────────────┤
│ STATUS       │ Name                 Size     Progress        Speed   ETA  Status│
│  All      42 │ ubuntu-24.04.iso     5.7 GB  ███████░░ 71%   12 MB/s 2m   Active │
│  Active    3 │ Lecture 12 [1080p]   1.2 GB  ███░░░░░░ 30%   4 MB/s  4m   Active │
│  Queued    5 │ setup.exe            88 MB   ░░░░░░░░░  0%    —      —   Queued │
│  Paused    1 │ report.pdf           2 MB    █████████ 100%   —      —   Done   │
│  Done     31 │ movie.torrent        3.1 GB  █████████ 100%  ↑ 1 MB/s     Seeding│
│  Failed    2 │                                                               │
│ CATEGORIES   │                                                               │
│  Video       │                                                               │
│  Music       │                                                               │
│  Documents   │                                                               │
│  Compressed  │                                                               │
│  Programs    │                                                               │
│ QUEUES       ├───────────────────────────────────────────────────────────────┤
│  Main        │ General │ Chunks │ Files │ Peers │ Log                          │
│  Night       │ ┌ chunk bar: one strip per chunk, filled = downloaded ─────┐ │
│ TAGS         │ │▓▓▓▓▓▓▓░░│▓▓▓▓▓░░░░│▓▓▓▓▓▓▓▓░│▓▓▓░░░░░░│▓▓▓▓░░░░░│...    │ │
│  work        │ └──────────────────────────────────────────────────────────┘ │
│              │ #  Start     End       Done     Speed     Status             │
│              │ 0  0 MB      100 MB    71 MB    1.6 MB/s  receiving          │
│              │ 1  100 MB    200 MB    52 MB    1.4 MB/s  receiving          │
├──────────────┴───────────────────────────────────────────────────────────────┤
│ 🐢 Low ▾ │ ↓ 16.2 MB/s  ↑ 1.0 MB/s │ 3 active · 5 queued │ ⏻ after queue: off  │
└──────────────────────────────────────────────────────────────────────────────┘
```

### 4.1 Main window
- **Toolbar**: Add, Resume, Pause, Stop all, Delete, Start / stop queue, Scheduler, Settings, search.
- **Sidebar** (collapsible): Status counts, Categories, Queues, Tags. Click filters the table.
- **Table**: sortable, resizable columns (Name, Size, Progress, Speed, ETA, Status, Added, Category,
  Queue). Multi-select with Ctrl / Shift. Double-click: open file if done, else details.
  Virtualized rows so 10 000 entries stay smooth.
- **Row context menu**: Open, Open folder, Pause / Resume, Restart, Refresh URL…, Copy URL,
  Move to queue, Priority up / down, Speed limit…, Connections…, Category, Tags, Properties,
  Delete, Delete with file.
- **Details panel** (toggle, bottom):
  - General: URL, folder, size, resumable yes / no, connections.
  - Chunks (SDL engine): chunk bar + table (#, start, end, done, speed, status:
    connecting / receiving / done / retrying / merging) — IDM's "Show details".
  - Files (torrent tree with checkboxes), Peers / Trackers (torrent).
  - Log: engine output tail.
- **Status bar**: traffic mode picker, total ↓ / ↑ speed, active / queued count, after-queue action.
- Dark / light theme, follows Windows setting.

### 4.2 Dialogs and windows
- **Add download**: tabs Single / Batch.
  - Single: URL (auto-filled from clipboard), Analyze → result panel.
  - Batch: many URLs (one per line) or pattern `file[001-200].jpg`, preview list.
- **Add result** (one panel, adapts to type):
  - File: name, size, resumable, connections (default from settings), category (auto from
    extension), folder, queue, "Start now / Add paused / Add to queue".
  - Media: format list (current), subtitles, audio-only, playlist item picker.
  - Torrent: file tree with sizes and checkboxes.
- **Properties**: URL (editable = refresh URL), folder, file name, headers, connections, speed limit, checksum.
- **Queues & Scheduler**: queue list left; right: max active, start / stop time, days, on-finish
  action (nothing / exit / sleep / hibernate / shut down), files in queue with reorder.
- **Settings** (sections): General, Downloads, Engine (connections per download 1–32, min chunk
  size, max connections per server, temp folder, retries), Categories, Speed, Proxy, Browser
  integration, BitTorrent, Site logins, Antivirus, Advanced.
- **Toast** on finish / fail with Open and Open folder.
- **Tray**: icon with progress tooltip; menu Show, Traffic mode, Pause all, Resume all, Quit.
  Close button minimizes to tray (setting).

### 4.3 Frontend approach

The UI grows from one form to sidebar + virtual table + panel + ~6 dialogs with live updates.
Decided (§8 decision 1): **vanilla TS** with a small store and render functions on the existing
Vite setup (`src/store.ts`, `src/table.ts`, `src/details.ts`, `src/dialogs.ts`, `src/ui.ts`).

---

## 5. Phases

Each phase: tasks, then "Done when" checks.

### Phase 0 — Rename, chunk engine, persistence
1. Rename VDL → SDL (Super Download Manager) everywhere:
   `package.json` name, `Cargo.toml` package / lib name (`sdl`, `sdl_lib`), `main.rs` call,
   `tauri.conf.json` `productName` / `identifier` / window title, `index.html` title,
   default folder `Downloads/SDL`, storage keys, extension name ("SDL Connector") and
   messages, README. Do it before first release: changing `identifier` moves the app data folder.
2. Chunk engine (§3.1): probe, split, parallel chunk tasks to part files, merge.
3. Dynamic re-split.
4. Resume from chunk table + part file sizes; validator check.
5. Single-connection fallback; retries; 429 / 503 back-off; 403 / 410 → "Link expired".
6. SQLite schema (§3.5); `db.rs` with load / insert / update.
7. `jobs.rs`: job manager; one queue; global `max_active` (default 3).
8. Commands: add, pause, resume, cancel, delete (with / without file), retry.
9. yt-dlp jobs: pause = kill, resume = re-run. FTP / SFTP stay on aria2 (RPC daemon).
10. Restore on launch; settings table; move save folder there from `localStorage`.
11. Tests: split math, re-split, merge order, resume offsets, 200-instead-of-206 fallback —
    against a local tokio test server that serves ranges (and one that doesn't).

Done when:
- A 1 GB file starts 8 chunks at once; the Log shows 8 parallel ranges.
- When a chunk finishes early, a new chunk takes half of the biggest remaining one.
- Kill the app mid-download, relaunch: each chunk continues from its part file size.
- Final file's SHA-256 matches the source.
- A server without Range support downloads over one connection.
- 10 queued files: only 3 run at a time.

### Phase 1 — New main UI
1. Layout from §4: toolbar, sidebar, virtual table, details panel (General, Chunks, Log), status bar.
2. Add dialog (Single) with the existing analyze flow.
3. Row context menu, multi-select actions, search, sort.
4. Categories: default extension rules (Video, Music, Documents, Compressed, Programs, Other),
   each with folder; auto-assign on add.
5. Toast on finish / fail; tray icon with menu; minimize to tray.
6. Dark / light theme.

Done when: everything from v0.1 works through the new UI, plus filter by status / category,
live chunk bar, and open file / folder from a finished row.

### Phase 2 — Queues, scheduler, speed
1. Multiple named queues, each with `max_active`; reorder; priority up / down.
2. Scheduler loop (every 30 s): start / stop queues by time and day.
3. On-finish actions: exit, sleep, hibernate, shut down (60 s cancellable warning).
4. Prevent sleep while anything is active.
5. Traffic modes → SDL token bucket + aria2 global limit + yt-dlp `--limit-rate`; per-download limit.
6. Retry policy: N retries, delay, per queue.
7. Start with Windows (setting).

Done when: a "Night" queue starts at 02:00, downloads 2 at a time, and shuts down the PC after;
switching to Snail mode cuts speed within 2 s.

### Phase 3 — Capture and input
1. Clipboard watcher (setting): offers URL in a small toast "Download?".
2. Drag-drop URLs, text and `.torrent` files on the window.
3. Batch add: list or `[001-200]` / `[a-z]` pattern.
4. Import / export: plain URL list and JSON.
5. Single instance + CLI: `sdl.exe --add <url> [--dir D] [--queue Q] [--silent]`.
6. Replace localhost bridge with Native Messaging (token auth); keep bridge behind a setting until
   Firefox is tested.
7. Extension: "Download all links" / "Download selected links" with a picker, skip-list, minimum
   size, Alt modifier to bypass, file-type list.

Done when: copying a link offers it, the extension works with no open port, and
`sdl.exe --add URL` adds to a running instance.

### Phase 4 — Media
1. Playlists: list entries (`--flat-playlist -J`), pick items, add each as a job.
2. Subtitles: list languages, `--write-subs --sub-langs`, embed option.
3. Audio extract formats (mp3, m4a, opus) and video container choice.
4. Convert finished file with ffmpeg (preset list: MP4 H.264, MP3, M4A).
5. Preview while downloading: SDL engine option "first chunk first" (chunk 0 gets priority),
   "Preview" opens part-00 in the default player.
6. yt-dlp self-update (`yt-dlp -U`) on a setting / button; show version in Settings.

Done when: a 20-video playlist can be picked and queued; a video downloads with embedded
English subtitles; yt-dlp updates from Settings.

### Phase 5 — BitTorrent
1. Add magnet and `.torrent` via aria2.
2. Files tab: tree with checkboxes (`select-file`) before and during download.
3. Peers / Trackers tabs.
4. Seeding: ratio and time limits, stop seeding action, upload limit in traffic modes.
5. Settings: listen port, DHT, PEX, encryption.
6. Register `magnet:` protocol and `.torrent` file association (installer).

Done when: clicking a magnet link in the browser opens SDL with the file picker and the torrent
seeds until ratio 1.0.

### Phase 6 — Network, safety, polish
1. Proxy: system / HTTP / HTTPS / SOCKS5 for the SDL engine (reqwest) and yt-dlp;
   HTTP / HTTPS only for aria2 (FTP, torrent).
2. Site logins: host pattern → user / password in Windows Credential Manager.
3. Antivirus scan after finish: default Windows Defender
   (`MpCmdRun.exe -Scan -ScanType 3 -File <path>`), custom command allowed.
4. Refresh URL (Properties): swap URL, re-probe, continue chunks if size / validator match;
   for media, re-resolve with yt-dlp.
5. Duplicate handling: ask / rename / overwrite / resume; duplicate URL warning.
6. Checksum field (MD5 / SHA-1 / SHA-256) verified after merge.
7. Localization scaffolding (English first; strings in one file).

Done when: an expired link can be refreshed without losing part files; a password-protected
site works with a saved login; finished files get scanned.

### Phase 7 — Release and optional extras
1. Code signing (avoids SmartScreen warning), installer, `tauri-plugin-updater`.
2. Optional, only if wanted later:
   - Write-in-place mode (one preallocated file, no merge step).
   - Mirrors: several URLs for one file, chunks spread across them.
   - Remote ZIP preview (read central directory with HTTP Range, pick files).
   - Site grabber: crawl a page N levels, filter by type, add results.
   - Remote control: small web UI on LAN with token.

---

## 6. Order and size

| Phase | Depends on | Size |
|---|---|---|
| 0 Rename + chunk engine + DB | — | XL |
| 1 New UI | 0 | L |
| 2 Queues / scheduler / speed | 0, 1 | M |
| 3 Capture / input | 0, 1 | M |
| 4 Media | 0, 1 | M |
| 5 BitTorrent | 0, 1 | M |
| 6 Network / safety | 0, 1 | M |
| 7 Release / extras | all | S–L |

Phases 2–6 are independent of each other after Phase 1 and can run in any order.
Phase 0 can be split: 0a rename + DB + job manager (keeps aria2 for files), 0b chunk engine.

---

## 7. Out of scope

- DRM (Widevine) streams.
- Dial-up / modem features.
- Skins beyond dark / light.
- Upload / FTP explorer (FDM 3 legacy).

---

## 8. Open decisions

1. **Frontend**: vanilla TS vs Svelte for the Phase 1 rewrite. **Decided (2026-12-02): A. Vanilla TS** —
   plain TypeScript + Vite, no framework, no Tailwind, no component library (ui-design-plan §9).
2. **Torrent default**: on by default, or behind a setting (some networks block BitTorrent).
3. **Close button**: minimize to tray or quit by default.
4. **Bridge**: drop the localhost bridge completely once Native Messaging works, or keep it as fallback.
5. **Name clash**: "SDL" is also the well-known Simple DirectMedia Layer library; consider the
   full name "Super Download Manager" in the UI and installer, `sdl` only internally.

---

## 9. Risks

- Merge needs free space for a second copy of the file: check before merging, show a clear error.
- Many parallel connections can get a client throttled or banned: per-server cap, back-off on
  429 / 503, user-set connection count.
- Range bugs corrupt files silently: verify every `206` `Content-Range` matches the requested range,
  verify final size, offer checksums.
- aria2 RPC must stay local and secret-protected: random secret per launch, `--rpc-listen-all=false`.
- Site logins and cookies are secrets: never log them, never pass on a process command line.
- yt-dlp breaks when sites change: self-update (Phase 4) is required, not optional.
- Unsigned builds trigger SmartScreen; plan signing before public release.

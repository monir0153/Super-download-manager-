# IDM vs FDM — Feature & UI Reference

Reference for SDL (Super Download Manager, formerly VDL). Covers Internet Download Manager (IDM, Windows, v6.4x) and
Free Download Manager (FDM, v6.x, cross-platform). Written from product knowledge,
not scraped docs: verify exact limits against current releases before copying them.

---

## 1. Internet Download Manager (IDM)

### 1.1 Download engine
- Dynamic file segmentation: splits a file into parts and downloads them in parallel.
- Segments re-split on the fly: a finished connection takes over half of the slowest remaining part.
- Connections per download: default 8, max 32 (configurable per connection type).
- Connection reuse: no extra connect/login per segment.
- Resume broken downloads after network loss, crash, shutdown or power cut (server must support `Range`).
- Shows "Resume capability: Yes/No" before you pause.
- Refresh download address: give a new URL to an expired link and keep the downloaded data.
- Duplicate file handling: ask / rename with number / overwrite / resume existing.
- Separate temp folder for parts; final file assembled on completion.
- Max simultaneous downloads (global and per queue).
- Max connections per server.

### 1.2 Protocols & network
- HTTP, HTTPS, FTP, MMS.
- Streaming formats: HLS (`.m3u8`), MPEG-DASH, FLV, MP4, WebM; merges audio + video tracks.
- Proxy: use system/browser settings, or manual HTTP / HTTPS / FTP / SOCKS proxy.
- Authentication: Basic, NTLM, Kerberos.
- Site Logins manager: saved username/password per site or URL pattern.
- Cookies and referrer passed from browser.
- Dial-up / VPN: redial on fail, hang up on finish (legacy).

### 1.3 Browser integration
- Extension "IDM Integration Module" for Chrome, Edge, Firefox, Opera, Brave, Vivaldi, etc.
- Auto-captures downloads by file extension list.
- Context menu: "Download with IDM", "Download all links with IDM", "Download FLV video content".
- Key modifiers: hold Alt to skip IDM, hold Insert to force IDM.
- Exception list: sites and addresses IDM must not capture.
- Minimum file size to capture.
- Floating "Download this video" button on HTML5 / embedded video players.
  - Drop-down lists qualities and formats (resolution, container, size).
  - Audio-only and subtitle files where available.
- Floating "Download this audio" button on audio players.
- Browser download panel shows detected media on the page.

### 1.4 Adding downloads
- Add URL dialog (auto-fills URL from clipboard).
- Clipboard monitoring: offers to download copied links.
- Drag and drop links onto the main window or the floating drop target.
- Batch download from a template with wildcards, e.g. `img*.jpg` with `*` = `001`–`200` or `a`–`z`.
- Add batch download from clipboard (many URLs at once).
- Import list: text file of URLs, or IDM `.ef2` export file.
- Export list to text or `.ef2`.
- Command line: `idman /d URL /p path /f filename /q /h /n /a /s`.
  - `/n` silent, `/q` exit after, `/h` hang up, `/a` add to queue only, `/s` start queue.

### 1.5 Organization
- Categories with file-extension rules and own save folder:
  General, Compressed, Documents, Music, Programs, Video. User can add more.
- Status filters: All, Unfinished, Finished, Queues, Grabber projects.
- Per-download description field.
- Sort and search in the download list.
- Delete entry only, or delete entry + file.

### 1.6 Queues & scheduler
- Main download queue, synchronization queue, unlimited custom queues.
- Per queue: start time, stop time, days of week, run once or daily.
- Per queue: number of files downloaded at the same time.
- Periodic synchronization: re-check files on the server and re-download if changed.
- Retry failed downloads N times with interval.
- On queue finish: exit IDM, hang up, shut down, sleep, hibernate, or force processes to terminate.
- Move items between queues; reorder inside a queue.

### 1.7 Speed & completion
- Global speed limiter (on/off from tray and menu).
- Per-download speed limit inside the progress dialog.
- Options on completion: open file, open folder, show completion dialog, shut down PC.
- Antivirus scan after download (any command-line scanner).
- Sound notifications per event (start, complete, fail, queue finished).

### 1.8 Site Grabber (spider)
- Wizard: start page, login, project template.
- Templates: all images, all audio, all video, whole site, custom.
- Filters by file type, size, depth level, same server / other servers.
- Explore links N levels deep; download selected results.
- Save projects; schedule grabber projects to re-run.

### 1.9 Other
- ZIP preview: view archive contents and download only selected files from a remote ZIP.
- Multilingual UI; customizable toolbar (skins / icon sizes).
- Tray icon with active-download count and speed.
- Auto-update check.
- Settings backup via registry export.

### 1.10 IDM UI

**Main window**
- Menu bar: Tasks, File, Downloads, View, Help, Registration.
- Large icon toolbar: Add URL, Resume, Stop, Stop All, Delete, Delete Completed,
  Options, Scheduler, Start Queue, Stop Queue, Grabber, Tell a Friend.
- Left panel (toggleable): category tree.
  - All Downloads → Compressed, Documents, Music, Programs, Video.
  - Unfinished, Finished, Grabber projects, Queues.
- Main list (Windows ListView, sortable columns):
  File Name, Q (queue), Size, Status (% or "Complete"), Time left, Transfer rate,
  Last Try Date, Description, Save To, Referrer.
- Right-click menu on item: Open, Open with, Open folder, Move/Rename, Redownload,
  Resume, Stop, Refresh download address, Remove, Add to queue, Properties.
- Double-click item: properties / open file when finished.

**Download File Info dialog** (shown when a download is caught)
- URL, Category drop-down, Save As path with "…" browser, Description.
- Checkbox "Remember this path for category".
- Buttons: Download Later, Start Download, Cancel.
- Download Later opens queue picker.

**Download progress dialog** (one per active download)
- Tabs: Download status, Speed Limiter, Options on completion.
- Fields: URL, Status, File size, Downloaded (with %), Transfer rate, Time left, Resume capability.
- Main progress bar.
- "Show details >>" expands:
  - Segment bar: one coloured strip per connection showing its range.
  - Table: N., Downloaded, Info (connection status per thread).
- Buttons: Pause, Cancel. Minimise to tray.

**Download complete dialog**
- File path, size. Buttons: Open, Open with…, Open folder, Close.
- Checkbox "Don't show this dialog again".

**Options dialog** (tabs)
- General: browser integration toggles, run at startup, custom key modifiers.
- File types: extensions to capture, sites not to capture, addresses not to capture.
- Save To: folder per category, temp folder.
- Downloads: show progress / complete dialogs, duplicate handling, antivirus.
- Connection: connection type/speed, max connections, max connections per server, exceptions.
- Proxy / Socks.
- Site Logins.
- Dial Up / VPN.
- Sounds.

**Scheduler dialog**
- Left: queue list. Right tabs: Schedule, Files in the queue.
- Start time, stop time, days checkboxes, retries, on-finish action.

**Floating UI**
- "Download this video" button over video players.
- Drop target window (small always-on-top icon).
- Tray icon with balloon notifications.

---

## 2. Free Download Manager (FDM)

### 2.1 Download engine
- Multi-section downloads: splits file and uses several connections.
- Resume broken downloads after network loss or restart.
- Change URL of an existing download (refresh expired link).
- Max simultaneous downloads; max connections per download and per server.
- Download priority: high / normal / low; reorder in queue.
- Restart failed download; auto-retry on error.
- Duplicate detection: warns when URL already in list.
- Prevent system sleep while downloads are active.

### 2.2 Protocols & network
- HTTP, HTTPS, FTP.
- BitTorrent (built-in):
  - `.torrent` files and magnet links.
  - Choose files inside torrent before and during download.
  - Sequential download (play while downloading).
  - DHT, PEX, local peer discovery, protocol encryption.
  - Edit trackers; view peers.
  - Seeding control: share ratio limit, seed time limit, stop seeding.
  - Incoming port setting, UPnP / NAT-PMP.
- Proxy: system, HTTP, HTTPS, SOCKS5 (with auth).
- Cookies passed from browser extension.

### 2.3 Browser integration
- Extensions for Chrome, Firefox, Edge, Opera, Brave, Vivaldi, Yandex.
- Catch downloads automatically; skip by extension, site, or minimum size.
- Context menu: "Download with FDM", "Download all with FDM", "Download selected with FDM".
- Hold Alt (configurable) to skip FDM on a click.

### 2.4 Video / media
- Paste a page URL (YouTube and many sites): FDM lists available formats.
- Choose resolution / format; audio-only option; subtitles where available.
- Playlists: pick items from a list.
- Preview audio and video while still downloading.
- Built-in converter: convert finished media (e.g. to MP4, MP3).

### 2.5 Adding downloads
- "+" Add dialog: URL auto-filled from clipboard.
- Clipboard monitoring.
- Drag and drop links or `.torrent` files onto the window.
- Batch download: paste many URLs, or pattern with ranges.
- Import list of URLs from text file / clipboard; export list.
- Open `.torrent` and magnet links from OS (file / protocol association).

### 2.6 Organization
- Tags (FDM 6 replaces categories): user tags with colour and own save folder.
- Filters: All, Active, Completed, plus tag chips.
- Search box over the list.
- Sort by name, date added, size, status.
- Move downloaded file to another folder from the app.
- Delete entry only or entry + file.

### 2.7 Speed & scheduling
- Traffic modes: Snail, Low, Medium, High (each with user-set limits).
- Per-download speed limit.
- Scheduler: start / stop all downloads at set time and days.
- When done: shut down, sleep, hibernate, or exit.

### 2.8 Completion & safety
- Notifications on finish / error.
- Antivirus check after download (Windows Defender or custom scanner).
- Open file / open folder from list.

### 2.9 Platform & other
- Windows, macOS, Linux, Android.
- Portable version (Windows).
- Light and dark themes; follows system theme.
- 30+ UI languages.
- Run at startup, minimise to tray / menu bar.
- Remote control (web interface in FDM 5; remote control option in FDM 6).
- Legacy FDM 3/5 only: site explorer, HTML spider, FTP explorer, uploads
  (removed in FDM 6).

### 2.10 FDM UI (v6)

**Main window** (single-pane, flat Qt Quick design)
- Top bar:
  - Large "+" button (add download).
  - Search field.
  - Filter tabs: All, Active, Completed; tag chips next to them; "+" to add tag.
  - Hamburger menu: Settings, Import / Export, Shutdown when done, Traffic mode, About, Quit.
- Download list (one row per item):
  - File-type icon / thumbnail.
  - File name.
  - Thin progress bar under name, with % and downloaded / total size.
  - Speed and ETA for active; date for completed.
  - Status text (Downloading, Paused, Completed, Error, Seeding).
  - Hover actions: pause / resume, open folder, more (…) menu.
  - Multi-select with Ctrl / Shift; select all checkbox.
- Right-click / "…" menu: Open, Open folder, Pause, Resume, Restart, Change URL,
  Move to, Priority, Add tag, Speed limit, Delete, Delete with file, Copy link.
- Bottom details panel (toggleable, for selected item):
  - Tabs: General, Files (torrent tree with per-file checkbox and priority),
    Trackers, Peers, Log.
  - General: URL / magnet, save path, size, added date, resume support, connections.
- Status bar: traffic mode selector (snail → high), total down / up speed.

**Add download dialog**
- URL field (auto-filled), save folder picker with recent folders, file name.
- File size and type shown after probe.
- Torrent: file tree with checkboxes, total selected size.
- Video page: format / quality list, audio-only toggle.
- Tag picker.
- Options: start now / add paused / schedule.
- Buttons: Download, Cancel.

**Settings page** (sections)
- General: language, theme, start with OS, tray behaviour, notifications.
- Downloads: default folder, max simultaneous downloads, duplicate handling,
  sleep prevention, delete-file confirmations.
- Connection / Network: traffic mode limits, max connections, proxy.
- BitTorrent: port, DHT / PEX, encryption, seeding limits, associations.
- Browser integration: install extensions, skip lists, minimum size, modifier key.
- Antivirus: enable, scanner path, arguments.
- Advanced: user agent, logs, reset.

**Tray / notifications**
- Tray icon with menu: show, traffic mode, pause all, resume all, quit.
- OS toast on download complete / error.

---

## 3. Side-by-side

| Feature | IDM | FDM |
|---|---|---|
| Price / licence | Paid (trial) | Free |
| Platforms | Windows | Windows, macOS, Linux, Android |
| Multi-connection download | Yes, up to 32, dynamic re-split | Yes |
| Resume | Yes | Yes |
| Refresh expired URL | Yes | Yes (Change URL) |
| HTTP / HTTPS / FTP | Yes | Yes |
| HLS / DASH video | Yes | Yes (via site video support) |
| BitTorrent / magnet | No | Yes |
| Browser extension | Yes | Yes |
| Floating video button on pages | Yes | No (paste URL in app) |
| Media preview while downloading | No | Yes |
| Media converter | No | Yes |
| Categories by extension | Yes | Tags with folders |
| Queues | Multiple named queues | Single queue with priority |
| Scheduler | Per queue, detailed | Global start / stop |
| Speed limiter | Global + per download | Traffic modes + per download |
| Site grabber / spider | Yes | No (removed in v6) |
| ZIP preview | Yes | No |
| Batch / wildcard download | Yes | Yes |
| Clipboard monitoring | Yes | Yes |
| Site logins manager | Yes | No |
| Antivirus after download | Yes | Yes |
| Command line | Yes | Limited |
| Dark theme | No | Yes |
| Remote control | No | Yes |

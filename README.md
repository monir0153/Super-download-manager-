# SDM — Super Download Manager

Desktop download manager for video sites and any file link (HTTP/HTTPS/FTP/SFTP).
Tauri v2 + Rust core (own IDM-style chunk engine) + yt-dlp/ffmpeg/aria2 sidecars + MV3 extension.

![SDM main window, dark theme (design mockup)](docs/images/main-window.png)

![SDM main window, light theme (design mockup)](docs/images/main-window-light.png)

*Main window design mockup, dark and light themes: sidebar filters, download list, chunk view of the selected download.*

## Layout

```
sdm/
├─ index.html, src/            UI (vanilla TS + Vite)
├─ src-tauri/
│  ├─ src/lib.rs               commands, app setup, folder picker
│  ├─ src/resolver.rs          route URL: yt-dlp -J → formats, or plain file
│  ├─ src/jobs.rs              job manager: queue (3 at a time), pause/resume/cancel, progress events
│  ├─ src/db.rs                SQLite (app data dir): downloads, chunks, queues, settings
│  ├─ src/engine/              SDM chunk engine: probe, split, parallel part files, re-split, merge
│  ├─ src/downloader.rs        yt-dlp (media) / aria2c (FTP, SFTP) sidecars
│  ├─ src/bridge.rs            127.0.0.1:17654 ← extension
│  └─ binaries/                yt-dlp/ folder build + ffmpeg + aria2c sidecars
└─ extension/                  MV3: ⬇ on videos, link menu, catch browser downloads
```

## How a URL is handled

- `ftp://`, `sftp://` → aria2 directly.
- `http(s)://` → Analyze probes the link first. A direct file (not HTML) is known in under a second,
  without yt-dlp, and goes to the SDM chunk engine. A video page (oEmbed: YouTube, Vimeo, Dailymotion;
  or Open Graph video tags) shows its title and ready choices at once; yt-dlp's exact format list
  follows. Anything else waits for yt-dlp; pages it doesn't support become "Original file".
- Media with direct streams (YouTube and most sites) downloads through the SDM chunk engine too:
  yt-dlp only resolves the stream URLs, video and audio download in chunks, ffmpeg joins them.
  HLS / DASH, live streams and MP3 conversion stay on yt-dlp.
- Failed downloads retry by themselves (2 s … 1 min apart, no limit) unless a retry can't help
  (private video, 404, disk full …). Every failure is kept in the download's Log.
- Downloads intercepted by the extension (gofile, file hosts, anything) arrive with the page's
  cookies, referrer and user agent, so links that need a browser session work. They go to the SDM engine.

SDM chunk engine: probes with `Range: bytes=0-0`, splits the file into up to 8 chunks (1 MiB minimum),
downloads all of them at once into `<app data>/temp/<id>.sdm/part-NN`, gives a freed connection half
of the biggest remaining chunk, then merges the parts in order. Servers without range support get one
connection. Pause, a crash or a restart continue each chunk from its part file size.

Downloads are kept in SQLite and restored on launch; 3 run at a time, the rest wait in the queue.
Pick the save folder with **Change…**; it's saved in settings (default `Downloads/SDM`).

## Setup

1. Install Rust, Node 18+, Tauri prereqs (https://tauri.app/start/prerequisites/).
2. `npm install`
3. Tools → `src-tauri/binaries/`:
   - `yt-dlp/` — unzip `yt-dlp_win.zip` from https://github.com/yt-dlp/yt-dlp/releases here, so it holds
     `yt-dlp.exe` and `_internal/`. Bundled as a resource folder. Use this build, not the single-file
     `yt-dlp.exe`: that one unpacks itself on every run (2–5 s per start instead of ~0.7 s).
   - `ffmpeg-<triple>.exe` — any static ffmpeg build (sidecar, named with the target triple: `rustc -vV | grep host`)
   - `aria2c-<triple>.exe` — https://github.com/aria2/aria2/releases (sidecar)
4. Icons: `npm run tauri icon logo.svg` (already generated into `src-tauri/icons/`)
5. `npm run tauri dev` — or `npm run tauri build` for installers in `src-tauri/target/release/bundle/`

## Extension

Chrome → `chrome://extensions` → Developer mode → Load unpacked → `extension/`.
After changing extension files, press reload ↻ there and refresh open tabs.

- Hover a video → red ⬇ → URL arrives in app (✓ sent / ✕ app not running).
- Right-click a link, video, audio or image → **Download with SDM**.
- Browser downloads are caught and handed to SDM; if the app isn't running, Chrome downloads normally.
  Click the toolbar icon to turn catching off/on (badge shows OFF).

The bridge only accepts requests from extension origins (`chrome-extension://`, `moz-extension://`),
only http/https/ftp/sftp URLs and header values without control characters, so web pages can't push
URLs into the app.

## Roadmap

Full phased plan (rename to SDM — Super Download Manager, IDM-style chunk engine, IDM + FDM feature set):
[docs/implementation-plan.md](docs/implementation-plan.md).

- [x] Paste URL → formats → download + progress
- [x] Extension → app bridge
- [x] Any file link / FTP / SFTP via aria2, browser download catching, save folder picker
- [x] SQLite queue, pause/resume/cancel, settings
- [x] Own chunk engine (parallel part files, re-split, merge, resume)
- [ ] Native Messaging + token auth (replace localhost port)
- [ ] Playlist, subtitles, convert, scheduler, clipboard watcher
- [ ] yt-dlp auto-update, code signing

DRM streams (Widevine) unsupported. Download only content you have right to.

// DEV ONLY (imported behind `import.meta.env.DEV`, so it is not in production builds).
// - `sdlFake(10000)` in the console, `?fake=10000` in the URL, or Ctrl+Alt+Shift+F: load fake rows
//   (negative ids; ~40 of them tick progress every second) to test the virtual table.
// - Outside Tauri (plain `npm run dev` in a browser) a small simulated backend answers every command,
//   so the UI can be driven without the Rust side.
import { inTauri, setIntercept } from "./api";
import { applyProgress, remove, state, upsert } from "./store";
const MB = 1024 * 1024;
const now = () => Math.floor(Date.now() / 1000);
const sims = new Map();
let nextId = 1;
let fakeId = -1;
let base = "C:\\Users\\you\\Downloads\\SDL";
function plan(total, n) {
    const size = Math.floor(total / n);
    return Array.from({ length: n }, (_, i) => ({ idx: i, start: i * size, end: i === n - 1 ? total - 1 : (i + 1) * size - 1, done: 0, speed: 0 }));
}
function make(id, url, name, total, status, extra = {}) {
    return {
        id, url, engine: "sdl", formatId: "file", dir: base, filename: name, totalBytes: total, doneBytes: 0, status, error: null,
        resumable: total ? true : null, validator: null, connections: 8, addedAt: now() - Math.abs(id) * 60, finishedAt: status === "done" ? now() : null,
        category: null, ...extra,
    };
}
const emit = (s) => upsert({ ...s.d });
function schedule() {
    if (inTauri)
        return;
    let running = [...sims.values()].filter((s) => !s.fake && (s.d.status === "active" || s.d.status === "merging")).length;
    for (const s of [...sims.values()].filter((s) => !s.fake && s.d.status === "queued").sort((a, b) => a.d.id - b.d.id)) {
        if (running >= 3)
            break;
        running++;
        s.d.status = "active";
        s.d.error = null;
        emit(s);
        if (s.d.url.includes("expired"))
            setTimeout(() => {
                if (s.d.status !== "active")
                    return;
                s.d.status = "failed";
                s.d.error = "Link expired";
                emit(s);
                schedule();
            }, 2500);
    }
}
function tick() {
    const batch = [];
    for (const s of sims.values()) {
        if (s.d.status === "merging") {
            if (--s.mergeLeft <= 0) {
                s.d.status = "done";
                s.d.doneBytes = s.d.totalBytes ?? 0;
                s.d.finishedAt = now();
                emit(s);
                schedule();
            }
            else
                batch.push({ id: s.d.id, status: "merging", percent: 100, done: s.d.totalBytes ?? 0, total: s.d.totalBytes, speed: "0 B/s", eta: "", chunks: s.chunks });
            continue;
        }
        if (s.d.status !== "active" || s.d.url.includes("expired"))
            continue;
        if (!s.d.totalBytes) {
            s.d.totalBytes = 400 * MB;
            s.d.resumable = true;
            emit(s);
        }
        if (!s.chunks.length)
            s.chunks = plan(s.d.totalBytes, s.d.connections ?? 8);
        const total = s.d.totalBytes;
        let done = 0;
        let bps = 0;
        for (const c of s.chunks) {
            const len = c.end - c.start + 1;
            const cap = s.fake ? Math.floor(len * 0.99) : len;
            const add = c.done >= cap ? 0 : Math.min(cap - c.done, Math.round(s.rate * (0.6 + Math.random() * 0.8)));
            c.done += add;
            c.speed = add;
            done += c.done;
            bps += add;
        }
        // re-split demo: when a chunk finishes, take half of the biggest remaining one
        const free = s.chunks.find((c) => c.done >= c.end - c.start + 1 && !c.used);
        if (free && !s.fake) {
            free.used = true;
            const victim = [...s.chunks].sort((a, b) => b.end - b.start - b.done - (a.end - a.start - a.done))[0];
            const left = victim.end - victim.start + 1 - victim.done;
            if (left > 4 * MB) {
                const cut = victim.start + victim.done + Math.floor(left / 2);
                s.chunks.push({ idx: s.chunks.length, start: cut, end: victim.end, done: 0, speed: 0 });
                victim.end = cut - 1;
            }
        }
        s.d.doneBytes = done;
        if (!s.fake && done >= total) {
            s.d.status = "merging";
            s.mergeLeft = 3;
            emit(s);
            continue;
        }
        const left = total - done;
        const secs = bps ? Math.round(left / bps) : 0;
        const clock = `${String(Math.floor(secs / 60)).padStart(2, "0")}:${String(secs % 60).padStart(2, "0")}`;
        batch.push({ id: s.d.id, status: "downloading", percent: (done / total) * 100, done, total, speed: `${(bps / MB).toFixed(1)} MB/s`, eta: bps ? clock : "", chunks: s.chunks.map((c) => ({ ...c })) });
    }
    if (batch.length)
        applyProgress(batch);
}
// ---- fake rows ------------------------------------------------------------------------------
const STEMS = ["ubuntu-24.04.1-desktop-amd64", "Lecture 12 — Distributed Systems [1080p]", "blender-4.3.2-windows-x64", "dataset-2026", "report-q3", "podcast-ep-214", "vscode-user-setup-x64", "font-pack-pro", "holiday-photos", "invoice-0042"];
const EXTS = ["iso", "mp4", "zip", "tar.gz", "pdf", "mp3", "exe", "7z", "mkv", "docx", "bin"];
export function loadFake(n = 10000) {
    const t0 = performance.now();
    for (let i = 0; i < n; i++) {
        const id = fakeId--;
        const r = Math.random();
        const status = r < 0.004 ? "active" : r < 0.1 ? "queued" : r < 0.18 ? "paused" : r < 0.23 ? "failed" : "done";
        const name = `${STEMS[i % STEMS.length]}-${i}.${EXTS[(i * 7) % EXTS.length]}`;
        const total = Math.round((0.5 + Math.random() * 4000) * MB);
        const d = make(id, `https://example.com/files/${encodeURIComponent(name)}`, name, total, status, {
            doneBytes: status === "done" ? total : Math.round(total * Math.random() * 0.9),
            error: status === "failed" ? (i % 2 ? "Link expired" : "Server answered HTTP 500") : null,
        });
        sims.set(id, { d, chunks: [], rate: 0.2 * MB + Math.random() * 2 * MB, mergeLeft: 0, fake: true });
        upsert(d, true);
    }
    console.info(`[dev] ${n} fake rows queued in ${Math.round(performance.now() - t0)} ms (rendered next frame)`);
}
// ---- simulated backend (browser only) and fake-row commands ----------------------------------
const delay = (v, ms = 120) => new Promise((r) => setTimeout(() => r(v), ms));
function rowCommand(cmd, id) {
    const s = sims.get(id);
    if (!s)
        return Promise.reject(`No download ${id}`);
    const d = s.d;
    const set = (st, err = null) => {
        d.status = st;
        d.error = err;
        emit(s);
    };
    switch (cmd) {
        case "pause_download":
            if (["active", "queued", "merging"].includes(d.status))
                set("paused");
            break;
        case "resume_download":
        case "retry_download":
            if (d.status === "paused" || d.status === "failed")
                set(s.fake ? "active" : "queued");
            break;
        case "cancel_download":
            if (d.status !== "done") {
                s.chunks = [];
                d.doneBytes = 0;
                set("failed", "Canceled");
            }
            break;
        case "delete_download":
            sims.delete(id);
            remove(id);
            break;
        case "download_chunks":
            return delay(s.chunks.map((c) => ({ idx: c.idx, start: c.start, end: c.end, done: c.done })));
        case "open_file":
        case "show_in_folder":
            console.info(`[dev] ${cmd}`, d.dir, d.filename);
            break;
        default:
            return undefined;
    }
    schedule();
    return delay(undefined, 30);
}
function resolve(url) {
    if (url.includes("expired"))
        return new Promise((_, rej) => setTimeout(() => rej("Link expired (the server answered 403 / 410)"), 600));
    if (/youtube|vimeo|watch/.test(url))
        return delay({
            title: "Lecture 12 — Distributed Systems",
            url,
            kind: "media",
            formats: [
                { format_id: "best", label: "Best quality", ext: "mp4", filesize: null },
                { format_id: "137+bestaudio", label: "1080p", ext: "mp4", filesize: 1290 * MB },
                { format_id: "136+bestaudio", label: "720p", ext: "mp4", filesize: 640 * MB },
                { format_id: "mp3:320", label: "Audio 320kbps", ext: "mp3", filesize: null },
            ],
        }, 900);
    const name = decodeURIComponent(url.split(/[?#]/)[0].split("/").pop() || "download");
    return delay({ title: name, url, kind: "file", formats: [{ format_id: "file", label: "Original file", ext: name.split(".").pop() ?? "", filesize: 380 * MB }], resumable: !url.includes("noranges") }, 700);
}
function mockBackend(cmd, a = {}) {
    switch (cmd) {
        case "get_settings":
            return delay({ dir: base, connections: 8, maxActive: 3, autoRetry: true, ui: JSON.parse(localStorage.getItem("sdl-ui") ?? "{}") }, 0);
        case "download_log":
            return delay([], 0);
        case "set_setting":
            if (a.key === "ui")
                localStorage.setItem("sdl-ui", JSON.stringify(a.value));
            if (a.key === "dir")
                base = a.value;
            return delay(undefined, 0);
        case "list_downloads":
            return delay(seed(), 0);
        case "resolve_url":
            return resolve(a.url);
        case "pick_folder":
            return delay("D:\\Downloads\\Picked");
        case "add_download": {
            const r = a.req;
            const name = r.kind === "file" ? r.filename : null;
            const d = make(nextId++, r.url, name, null, r.paused ? "paused" : "queued", { dir: r.dir, connections: r.connections, category: r.category, engine: r.kind === "media" ? "ytdlp" : "sdl" });
            d.addedAt = now();
            sims.set(d.id, { d, chunks: [], rate: 6 * MB, mergeLeft: 0, fake: false });
            setTimeout(schedule, 50);
            return delay({ ...d });
        }
        case "pause_all":
        case "resume_all":
            for (const s of sims.values())
                rowCommand(cmd === "pause_all" ? "pause_download" : "resume_download", s.d.id);
            return delay(undefined, 30);
        case "refresh_url": {
            const s = sims.get(a.id);
            if (s)
                s.d.url = a.url;
            return rowCommand("resume_download", a.id);
        }
        default:
            return typeof a.id === "number" ? rowCommand(cmd, a.id) : Promise.reject(`[dev] no mock for ${cmd}`);
    }
}
/** A few rows in each state, like the approved mockup. */
function seed() {
    const add = (url, name, total, status, extra = {}) => {
        const d = make(nextId++, url, name, total, status, extra);
        sims.set(d.id, { d, chunks: status === "paused" || status === "failed" ? plan(total, 8).map((c) => ({ ...c, done: Math.floor((c.end - c.start) * 0.4) })) : [], rate: 3 * MB, mergeLeft: 0, fake: false });
        return { ...d };
    };
    return [
        add("https://cdn.example.net/dl/font-pack-pro.zip?token=abc", "font-pack-pro.zip", 140 * MB, "failed", { error: "Link expired", doneBytes: 61 * MB }),
        add("https://data.example.org/dumps/dataset-2026.tar.gz", "dataset-2026.tar.gz", 18636 * MB, "paused", { doneBytes: 7400 * MB }),
        add("https://intranet.example.com/reports/report-q3.pdf", "report-q3.pdf", 2.4 * MB, "done", { doneBytes: 2.4 * MB }),
        add("https://feeds.example.fm/ep-214.mp3", "podcast-ep-214.mp3", 96 * MB, "done", { doneBytes: 96 * MB }),
        add("https://example.com/files/setup-tool-2.1.exe", "setup-tool-2.1.exe", 88 * MB, "queued"),
        add("https://download.blender.org/release/blender-4.3.2-windows-x64.zip", "blender-4.3.2-windows-x64.zip", 412 * MB, "queued"),
        add("https://releases.ubuntu.com/24.04/ubuntu-24.04.1-desktop-amd64.iso", "ubuntu-24.04.1-desktop-amd64.iso", 6040 * MB, "queued"),
    ];
}
export async function install() {
    setIntercept((cmd, args) => {
        const id = args?.id;
        if (typeof id === "number" && id < 0)
            return rowCommand(cmd, id) ?? delay(undefined, 0);
        if (inTauri) {
            if (cmd === "pause_all" || cmd === "resume_all")
                for (const s of sims.values())
                    rowCommand(cmd === "pause_all" ? "pause_download" : "resume_download", s.d.id);
            return undefined; // the real backend answers
        }
        return mockBackend(cmd, args);
    });
    setInterval(tick, 1000);
    if (!inTauri)
        setTimeout(schedule, 1500);
    window.sdlFake = loadFake;
    window.sdlState = state;
    const n = Number(new URLSearchParams(location.search).get("fake"));
    if (n > 0)
        setTimeout(() => loadFake(n), 0);
    document.addEventListener("keydown", (e) => {
        if (e.ctrlKey && e.altKey && e.shiftKey && e.key.toLowerCase() === "f")
            loadFake(10000);
    });
    console.info("[dev] SDL dev helpers: sdlFake(n) loads n fake rows; Ctrl+Alt+Shift+F loads 10 000.");
}

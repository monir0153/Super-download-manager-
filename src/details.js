// Details panel (ui-design-plan §5.4): General, Chunks, Log for the current row.
// Structure is rebuilt when the row, tab or status changes; progress ticks only update text and bars.
import { state, sub, currentRow } from "./store";
import { call } from "./api";
import { icon } from "./icons";
import { bytes, dateTime, speed } from "./format";
import { STATUS } from "./table";
import { $, h } from "./ui";
let hooks;
let tab = "general";
let panel;
let builtKey = "";
let update = () => { };
const ENGINE = {
    sdm: "SDM chunk engine",
    ytdlp: "yt-dlp (media)",
    aria2: "aria2 (FTP / SFTP)",
};
/** Part tables of downloads that aren't running, fetched once per status. */
const chunkCache = new Map();
export function getTab() {
    return tab;
}
export function setTab(t, focus = false) {
    tab = t;
    document.querySelectorAll("#details [role=tab]").forEach((b) => {
        const on = b.dataset.tab === t;
        b.setAttribute("aria-selected", String(on));
        b.tabIndex = on ? 0 : -1;
        if (on) {
            panel.setAttribute("aria-labelledby", b.id);
            if (focus)
                b.focus();
        }
    });
    builtKey = "";
    render();
}
function kv(k, ...v) {
    return [h("span", { class: "k", text: k }), h("span", { class: "v" }, ...v)];
}
function banner(row) {
    const expired = /expired|403|410/i.test(row.error ?? "");
    const actions = [];
    if (expired) {
        const b = h("button", { class: "btn btn-primary btn-sm", type: "button", text: "Refresh URL" });
        b.addEventListener("click", () => hooks.refresh(row));
        actions.push(b);
    }
    const retry = h("button", { class: `btn ${expired ? "btn-secondary" : "btn-primary"} btn-sm`, type: "button", text: "Retry" });
    retry.addEventListener("click", () => hooks.retry(row));
    actions.push(retry);
    const text = expired ? "Link expired — Refresh URL to keep the downloaded parts." : row.error || "Download failed.";
    return h("div", { class: "banner" }, h("span", { class: "banner-ic", html: icon("warning", 18) }), h("span", { class: "banner-text", text }), ...actions);
}
// ---- General --------------------------------------------------------------------------------
function buildGeneral(row) {
    const url = h("span", { class: "mono wrap" });
    const copy = h("button", { class: "btn btn-ghost btn-icon btn-sm", type: "button", "aria-label": "Copy URL", "data-tip": "Copy URL", html: icon("copy") });
    copy.addEventListener("click", () => hooks.copy(row.url, "URL"));
    const path = h("span", { class: "wrap" });
    const folder = h("button", { class: "btn btn-ghost btn-icon btn-sm", type: "button", "aria-label": "Show in folder", "data-tip": "Show in folder (Ctrl+Enter)", html: icon("folder-open") });
    folder.addEventListener("click", () => hooks.showInFolder(row));
    const size = h("span");
    const status = h("span");
    const conns = h("span");
    const resumable = h("span");
    const finished = h("span");
    panel.append(h("div", { class: "kv" }, ...kv("URL", h("span", { class: "v-row" }, url, copy)), ...kv("Saved to", h("span", { class: "v-row" }, path, folder)), ...kv("Size", size), ...kv("Status", status), ...kv("Engine", ENGINE[row.engine]), ...kv("Resumable", resumable), ...kv("Connections", conns), ...kv("Category", row.cat), ...kv("Added", dateTime(row.addedAt)), ...kv("Finished", finished)));
    return () => {
        url.textContent = row.url;
        const sep = row.dir.includes("\\") ? "\\" : "/";
        path.textContent = row.filename ? `${row.dir}${sep}${row.filename}` : row.dir;
        size.textContent =
            row.status === "done" || !row.totalBytes ? bytes(row.totalBytes) : `${bytes(row.doneBytes)} of ${bytes(row.totalBytes)} (${Math.floor(row.pct)}%)`;
        const retry = row.live?.retry;
        status.textContent = retry
            ? `Retrying (${retry.attempt}) in ${retry.inSecs}s · ${retry.error}`
            : STATUS[row.status].label + (row.status === "active" && row.bps ? ` · ${speed(row.bps)}` : "");
        resumable.textContent = row.resumable == null ? "Not known yet" : row.resumable ? "Yes (server sends ranges)" : "No (one connection)";
        const live = row.live?.chunks.length;
        const parts = row.live?.parts?.length;
        conns.textContent =
            row.engine === "sdm" ? `${row.connections ?? "—"}${live ? ` · ${live} chunks now` : ""}`
                : parts ? `${row.connections ?? "—"} per stream · ${parts} streams`
                    : "Managed by the engine";
        finished.textContent = dateTime(row.finishedAt);
    };
}
// ---- Chunks ---------------------------------------------------------------------------------
const len = (c) => (c.end == null ? Infinity : c.end - c.start + 1);
function chunkState(c, row) {
    if (c.done >= len(c))
        return ["done", "done"];
    if (row.status === "active") {
        if ((c.speed ?? 0) > 0)
            return ["receiving", "active"];
        return c.done === 0 ? ["connecting", "active"] : ["waiting", "queued"];
    }
    return [STATUS[row.status].label.toLowerCase(), row.status];
}
function chunksOf(row) {
    if (row.live?.chunks.length)
        return row.live.chunks;
    if (row.status === "active")
        return null;
    const hit = chunkCache.get(row.id);
    if (hit && hit.status === row.status)
        return hit.chunks;
    if (row.id > 0)
        call("download_chunks", { id: row.id })
            .then((chunks) => chunkCache.set(row.id, { status: row.status, chunks }))
            .catch(() => chunkCache.set(row.id, { status: row.status, chunks: [] }))
            .finally(() => {
            builtKey = "";
            render();
        });
    else
        chunkCache.set(row.id, { status: row.status, chunks: [] });
    return "loading";
}
function note(text) {
    panel.append(h("p", { class: "muted note", text }));
    return () => { };
}
/** One chunk bar + table. The update returns false when the chunk list changed (re-split): rebuild. */
function chunkSection(row, chunks, get, label) {
    const sig = chunks.map((c) => c.idx).join(",");
    const head = h("div", { class: "chunk-head" });
    const bar = h("div", { class: "chunkbar", role: "img" });
    const table = h("div", { class: "ctable", role: "table", "aria-label": label ? `${label} chunks` : "Chunks" });
    const hdr = h("div", { class: "ct-row ct-h", role: "row" }, ...["#", "Range", "Done", "Speed", "State"].map((t) => h("span", { role: "columnheader", text: t })));
    table.append(hdr);
    const segs = new Map();
    const key = `${row.id}:${label ?? ""}`;
    const prev = seenIdx.get(key);
    seenIdx.set(key, new Set(chunks.map((c) => c.idx)));
    for (const c of chunks) {
        const fill = h("i");
        const seg = h("span", { class: "seg" }, fill);
        // only a chunk added by a re-split while this row is shown slides in
        const enter = !!prev && !prev.has(c.idx);
        bar.append(seg);
        const range = h("span", { class: "mono", role: "cell" });
        const done = h("span", { class: "num r", role: "cell" });
        const sp = h("span", { class: "num r muted", role: "cell" });
        const st = h("span", { role: "cell" });
        table.append(h("div", { class: "ct-row", role: "row" }, h("span", { class: "muted num", role: "cell", text: String(c.idx) }), range, done, sp, st));
        segs.set(c.idx, { seg, fill, done, sp, st, range, enter });
    }
    panel.append(head, bar, table);
    return () => {
        const now = get();
        if (now === "loading" || !now || now.map((c) => c.idx).join(",") !== sig)
            return false;
        let doneCount = 0;
        let total = 0;
        let got = 0;
        for (const c of now) {
            const s = segs.get(c.idx);
            const l = len(c);
            const frac = isFinite(l) ? Math.min(1, c.done / l) : 1;
            const [lbl, cls] = chunkState(c, row);
            if (cls === "done")
                doneCount++;
            if (isFinite(l))
                total += l;
            got += c.done;
            s.seg.style.flexGrow = String(isFinite(l) ? l : 1);
            s.seg.className = `seg st-${cls}${s.enter ? " enter" : ""}`;
            s.fill.style.transform = `scaleX(${frac})`;
            const end = c.end == null ? "?" : bytes(c.end + 1);
            s.range.textContent = `${bytes(c.start)} – ${end}`;
            s.done.textContent = bytes(c.done);
            s.sp.textContent = row.status === "active" ? speed(c.speed ?? 0) : "—";
            s.st.textContent = lbl;
            s.st.className = `st-text st-${cls}`;
            s.seg.dataset.tip = `Chunk ${c.idx} · ${bytes(c.start)}–${end} · ${Math.floor(frac * 100)}%${c.speed ? ` · ${speed(c.speed)}` : ""} · ${lbl}`;
        }
        const pct = total ? Math.floor((got / total) * 100) : 0;
        const summary = `${now.length} chunks · ${doneCount} done · ${pct}%`;
        const text = label ? `${label} · ${bytes(total)} · ${summary}` : row.status === "active" ? `${summary} · all running at once` : summary;
        head.textContent = text;
        bar.setAttribute("aria-label", text);
        return true;
    };
}
/** A plain progress bar (merge, yt-dlp fragments). `frac` null = indeterminate. */
function progressBar(labelText, cls = "") {
    const label = h("div", { class: "merge-label", text: labelText });
    const fill = h("div", { class: "fill" });
    const bar = h("div", { class: `bar merge ${cls}`, role: "progressbar", "aria-label": labelText }, fill);
    panel.append(label, bar);
    return (text, frac) => {
        label.textContent = text;
        bar.classList.toggle("indet", frac == null);
        fill.style.transform = `scaleX(${frac ?? 1})`;
        bar.setAttribute("aria-valuetext", text);
    };
}
function retryNote(row) {
    const p = h("p", { class: "muted note" });
    panel.append(p);
    return () => {
        const r = row.live?.retry;
        p.textContent = r ? `Attempt ${r.attempt} failed: ${r.error}. Retrying in ${r.inSecs}s — it continues where it stopped. Pause stops the retries.` : "";
    };
}
function buildChunks(row) {
    if (row.engine === "aria2")
        return note(`Chunks are shown for the SDM engine. This download uses ${ENGINE[row.engine]}, which manages its own connections.`);
    if (row.status === "done")
        return note("Finished. All chunks were merged into the final file and the part files were deleted.");
    const retry = row.live?.retry ? retryNote(row) : () => { };
    if (row.status === "merging" || row.live?.status === "merging") {
        const media = !!row.live?.parts?.length || row.engine === "ytdlp";
        const label = media ? "Joining video and audio with ffmpeg (no re-encoding)" : `Merging chunks into the final file · ${bytes(row.totalBytes)}`;
        progressBar(label, "indet");
        panel.append(h("p", { class: "muted note", text: media ? "All streams finished. ffmpeg copies them into one file, then the temp folder is deleted." : "All chunks finished. The part files are joined in byte order, then the temp folder is deleted." }));
        return retry;
    }
    if (row.engine === "ytdlp")
        return buildMediaChunks(row, retry);
    const chunks = chunksOf(row);
    if (chunks === "loading")
        return note("Loading chunks…");
    if (!chunks?.length) {
        if (row.live?.retry)
            return retry;
        return note(row.status === "active" ? "Probing the server…" : "Chunks are planned when the download starts.");
    }
    const update = chunkSection(row, chunks, () => chunksOf(row));
    return () => {
        retry();
        // a re-split added a chunk: rebuild (new segment slides in)
        if (!update()) {
            builtKey = "";
            render(true);
        }
    };
}
/** YouTube & co.: one section per stream on the chunk engine, or yt-dlp's fragments (HLS / DASH). */
function buildMediaChunks(row, retry) {
    const parts = row.live?.parts ?? [];
    if (parts.length) {
        const sig = parts.map((p) => p.label).join("|");
        const updates = parts.map((p, i) => chunkSection(row, p.chunks, () => row.live?.parts?.[i]?.chunks ?? null, p.label));
        return () => {
            retry();
            const now = row.live?.parts ?? [];
            if (now.map((p) => p.label).join("|") !== sig || !updates.every((u) => u())) {
                builtKey = "";
                render(true);
            }
        };
    }
    if (row.status !== "active") {
        retry();
        return note("Each stream (video, audio) is downloaded in chunks while the download runs. HLS / DASH streams show yt-dlp's fragments instead.");
    }
    const set = progressBar("Asking yt-dlp for the streams…");
    return () => {
        retry();
        const live = row.live;
        // stream list arrived: switch to the per-stream view
        if (live?.parts?.length) {
            builtKey = "";
            return render(true);
        }
        const f = live?.fragments;
        if (f)
            set(`yt-dlp · fragment ${f[0]} of ${f[1]} · ${Math.floor(live.percent)}%`, Math.min(1, f[0] / f[1]));
        else if (live && live.percent > 0)
            set(`yt-dlp · ${Math.floor(live.percent)}%`, live.percent / 100);
        else
            set(live?.retry ? "Waiting to retry…" : "Asking yt-dlp for the streams…", null);
    };
}
const seenIdx = new Map();
// ---- Log ------------------------------------------------------------------------------------
function buildLog(row) {
    let saved = [];
    const copy = h("button", { class: "btn btn-secondary btn-sm", type: "button", html: icon("copy", 14) }, "Copy all");
    copy.addEventListener("click", () => hooks.copy([...saved, ...(state.logs.get(row.id) ?? [])].join("\n"), "Log"));
    const history = h("div", { class: "log", role: "log", "aria-live": "off", "aria-label": "Saved history" });
    const log = h("div", { class: "log", role: "log", "aria-live": "off", "aria-label": "Download log" });
    panel.append(h("div", { class: "log-head" }, h("span", { class: "muted", text: "History: every failed attempt, retry and fallback (kept across retries and restarts)." }), copy), history, h("div", { class: "log-head" }, h("span", { class: "muted", text: "Events seen since SDM started (last 500 lines)." })), log);
    if (row.id > 0)
        call("download_log", { id: row.id })
            .then((lines) => {
            saved = lines.map(([at, m]) => `[${dateTime(at)}] ${m}`);
            history.replaceChildren(...(saved.length ? saved.map((l) => h("div", { text: l })) : [h("div", { class: "muted", text: "No failures." })]));
        })
            .catch(() => history.replaceChildren(h("div", { class: "muted", text: "History unavailable." })));
    let shown = 0;
    return () => {
        const lines = state.logs.get(row.id) ?? [];
        if (lines.length < shown) {
            log.textContent = "";
            shown = 0;
        }
        if (lines.length === shown)
            return;
        const atBottom = panel.scrollTop + panel.clientHeight >= panel.scrollHeight - 8;
        log.append(...lines.slice(shown).map((l) => h("div", { text: l })));
        while (log.childElementCount > 500)
            log.firstElementChild.remove();
        shown = lines.length;
        if (atBottom)
            panel.scrollTop = panel.scrollHeight;
    };
}
// ---- render ---------------------------------------------------------------------------------
export function render(force = false) {
    const row = currentRow();
    const name = $("details-name");
    const key = `${row?.id}|${tab}|${row?.status}|${row?.error}|${state.sel.size}|${!!row?.live?.retry}`;
    if (force || key !== builtKey) {
        builtKey = key;
        panel.textContent = "";
        name.textContent = row?.name ?? "";
        if (!row) {
            update = note(state.sel.size > 1 ? `${state.sel.size} downloads selected.` : "Select a download to see its details.");
        }
        else {
            if (row.status === "failed")
                panel.append(banner(row));
            update = tab === "general" ? buildGeneral(row) : tab === "chunks" ? buildChunks(row) : buildLog(row);
        }
    }
    update();
}
export function initDetails(h_, initial) {
    hooks = h_;
    panel = $("details-panel");
    const tabs = [...document.querySelectorAll("#details [role=tab]")];
    tabs.forEach((b) => b.addEventListener("click", () => {
        setTab(b.dataset.tab);
        hooks.tabChanged(tab);
    }));
    // arrows move between tabs, Enter / Space select (§4)
    $("details-tabs").addEventListener("keydown", (e) => {
        const i = tabs.indexOf(document.activeElement);
        const n = e.key === "ArrowRight" ? i + 1 : e.key === "ArrowLeft" ? i - 1 : e.key === "Home" ? 0 : e.key === "End" ? tabs.length - 1 : null;
        if (n == null || i < 0)
            return;
        e.preventDefault();
        tabs[(n + tabs.length) % tabs.length].focus();
    });
    setTab(initial);
    const r = () => render();
    sub("view", r);
    sub("tick", r);
    sub("selection", r);
}

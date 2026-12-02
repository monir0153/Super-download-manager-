import { CATEGORIES, categoryOf } from "./categories";
import { bytes, clock, parseEta, parseSpeed, urlName } from "./format";
export const state = {
    rows: new Map(),
    view: [],
    /** removed from the list, waiting for the Undo toast to expire */
    hidden: new Set(),
    filter: { kind: "status", value: "all" },
    search: "",
    sort: null,
    sel: new Set(),
    anchor: null,
    focus: null,
    /** media titles of downloads added this session (shown until yt-dlp reports the file name) */
    titles: new Map(),
    logs: new Map(),
    counts: null,
};
const subs = { view: [], tick: [], selection: [] };
const pending = new Set();
let frame = 0;
export function sub(ev, fn) {
    subs[ev].push(fn);
}
export function notify(ev) {
    pending.add(ev);
    frame ||= requestAnimationFrame(flush);
}
function flush() {
    frame = 0;
    const evs = [...pending];
    pending.clear();
    if (evs.includes("view"))
        rebuild();
    // a view change redraws everything, so it implies the other two
    const run = evs.includes("view") ? ["view", "tick", "selection"] : evs;
    // a function subscribed to several events still runs once per frame
    for (const fn of new Set(run.flatMap((ev) => subs[ev])))
        fn();
}
// ---- rows -----------------------------------------------------------------------------------
/** Called when a download reaches done or failed (not for rows loaded at startup). */
export let onTransition = () => { };
export function setTransitionHandler(fn) {
    onTransition = fn;
}
const LOG_MAX = 500;
export function log(id, line) {
    let l = state.logs.get(id);
    if (!l)
        state.logs.set(id, (l = []));
    l.push(`[${clock()}] ${line}`);
    if (l.length > LOG_MAX)
        l.splice(0, l.length - LOG_MAX);
}
export function upsert(d, loaded = false) {
    const prev = state.rows.get(d.id);
    const prevStatus = prev?.status;
    const prevTotal = prev?.totalBytes;
    const row = Object.assign(prev ?? { live: null, bps: 0, etaSec: NaN }, d);
    row.name = d.filename ?? state.titles.get(d.id) ?? urlName(d.url);
    row.cat = CATEGORIES.includes(d.category ?? "") ? d.category : categoryOf(row.name);
    const running = d.status === "active" || d.status === "merging";
    if (!running) {
        row.live = null;
        row.bps = 0;
        row.etaSec = NaN;
    }
    if (d.status === "done") {
        row.pct = 100;
        row.pctKnown = true;
    }
    else if (!row.live) {
        row.pct = d.totalBytes ? Math.min(100, (d.doneBytes / d.totalBytes) * 100) : 0;
        row.pctKnown = !!d.totalBytes && d.status !== "active";
    }
    state.rows.set(d.id, row);
    // rows loaded at startup get no line: the log starts with the first event seen (and 10 000 clock strings cost ~0.5 s)
    if (!prev && !loaded)
        log(d.id, `added · ${d.url}`);
    else if (prevStatus !== d.status)
        log(d.id, `${prevStatus} → ${d.status}${d.error ? ` · ${d.error}` : ""}`);
    if (prev && prevTotal == null && d.totalBytes != null)
        log(d.id, `probe · ${bytes(d.totalBytes)} · resumable ${d.resumable ? "yes (server sends ranges)" : "no (one connection)"}`);
    if (prev && prevStatus !== d.status)
        onTransition(row, prevStatus);
    notify("view");
}
export function remove(id) {
    state.rows.delete(id);
    state.hidden.delete(id);
    state.sel.delete(id);
    state.logs.delete(id);
    if (state.focus === id)
        state.focus = null;
    if (state.anchor === id)
        state.anchor = null;
    notify("view");
}
const chunkLen = (c) => (c.end == null ? Infinity : c.end - c.start + 1);
/** The 1 s progress batch. Rows update in place; the view is not re-sorted. */
export function applyProgress(batch) {
    for (const p of batch) {
        const row = state.rows.get(p.id);
        if (!row)
            continue;
        const before = row.live?.chunks;
        if (!before?.length && p.chunks.length)
            log(p.id, `chunks · ${p.chunks.length} running at once`);
        else if (before)
            for (const c of p.chunks) {
                const old = before.find((b) => b.idx === c.idx);
                if (!old)
                    log(p.id, `re-split · new chunk ${c.idx} takes ${bytes(c.start)} – ${c.end == null ? "end" : bytes(c.end + 1)}`);
                else if (old.done < chunkLen(old) && c.done >= chunkLen(c))
                    log(p.id, `chunk ${c.idx} done`);
            }
        if (p.retry && !row.live?.retry)
            log(p.id, `retry ${p.retry.attempt} in ${p.retry.inSecs}s · ${p.retry.error}`);
        if (p.status !== row.live?.status && p.status !== "downloading" && p.status !== "retrying")
            log(p.id, p.status === "merging" ? (p.parts?.length ? "merge · joining video and audio (ffmpeg)" : "merge · joining part files in order") : "post-processing (ffmpeg)");
        row.live = p;
        row.pct = Math.min(100, p.percent);
        row.pctKnown = p.status === "downloading" ? p.total != null || (row.engine !== "sdl" && p.percent > 0) : true;
        row.bps = parseSpeed(p.speed);
        row.etaSec = parseEta(p.eta);
        if (p.total != null)
            row.totalBytes = p.total;
        if (p.done)
            row.doneBytes = p.done;
    }
    notify("tick");
}
// ---- view -----------------------------------------------------------------------------------
const RANK = { active: 0, merging: 1, queued: 2, paused: 3, failed: 4, done: 5 };
function statusKey(s) {
    return s === "merging" ? "active" : s;
}
function matches(r, f) {
    if (f.kind === "status")
        return f.value === "all" || statusKey(r.status) === f.value;
    if (f.kind === "cat")
        return r.cat === f.value;
    return true; // one queue ("Main") until Phase 2
}
const SORTERS = {
    name: (a, b) => a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" }),
    size: (a, b) => (a.totalBytes ?? -1) - (b.totalBytes ?? -1),
    progress: (a, b) => a.pct - b.pct,
    speed: (a, b) => a.bps - b.bps,
    eta: (a, b) => (isFinite(a.etaSec) ? a.etaSec : 1e12) - (isFinite(b.etaSec) ? b.etaSec : 1e12),
    status: (a, b) => RANK[a.status] - RANK[b.status],
};
function rebuild() {
    const q = state.search.trim().toLowerCase();
    const counts = {
        status: { all: 0, active: 0, queued: 0, paused: 0, done: 0, failed: 0 },
        cat: Object.fromEntries(CATEGORIES.map((c) => [c, 0])),
        main: 0,
        active: 0,
        queued: 0,
    };
    const list = [];
    for (const r of state.rows.values()) {
        if (state.hidden.has(r.id))
            continue;
        counts.status.all++;
        counts.status[statusKey(r.status)]++;
        counts.cat[r.cat]++;
        if (r.status !== "done")
            counts.main++;
        if (matches(r, state.filter) && (!q || r.name.toLowerCase().includes(q) || r.url.toLowerCase().includes(q)))
            list.push(r);
    }
    counts.active = counts.status.active;
    counts.queued = counts.status.queued;
    const s = state.sort;
    list.sort(s ? (a, b) => SORTERS[s.key](a, b) * s.dir || b.id - a.id : (a, b) => b.id - a.id);
    state.view = list;
    state.counts = counts;
}
// ---- selection ------------------------------------------------------------------------------
export function selectOnly(id) {
    state.sel.clear();
    if (id != null)
        state.sel.add(id);
    state.anchor = state.focus = id;
    notify("selection");
}
export function toggle(id) {
    if (!state.sel.delete(id))
        state.sel.add(id);
    state.anchor = state.focus = id;
    notify("selection");
}
/** Shift+click / Shift+arrow: anchor..id in view order. */
export function selectRange(id, additive) {
    const ids = state.view.map((r) => r.id);
    const a = ids.indexOf(state.anchor ?? id);
    const b = ids.indexOf(id);
    if (!additive)
        state.sel.clear();
    if (a < 0 || b < 0)
        state.sel.add(id);
    else
        for (let i = Math.min(a, b); i <= Math.max(a, b); i++)
            state.sel.add(ids[i]);
    state.focus = id;
    notify("selection");
}
export function selectAll() {
    for (const r of state.view)
        state.sel.add(r.id);
    notify("selection");
}
/** Selected rows that are in the current view, in view order. */
export function selectedRows() {
    return state.sel.size ? state.view.filter((r) => state.sel.has(r.id)) : [];
}
/** The row the details panel shows. */
export function currentRow() {
    if (state.focus != null && state.sel.has(state.focus))
        return state.rows.get(state.focus) ?? null;
    const first = selectedRows()[0];
    return first ?? null;
}

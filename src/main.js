import "./styles/tokens.css";
import "./styles/app.css";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { call, on, inTauri } from "./api";
import { hydrateIcons, icon } from "./icons";
import { CATEGORIES, CATEGORY_ICON } from "./categories";
import { speed } from "./format";
import { state, sub, notify, upsert, remove, applyProgress, setTransitionHandler, selectOnly, selectAll, selectedRows, currentRow, } from "./store";
import { initTable, scrollToRow, STATUS } from "./table";
import { initDetails, setTab } from "./details";
import { openAdd, confirmDialog, refreshDialog, settingsDialog, looksLikeUrl } from "./dialogs";
import { $, h, setDisabled, isDisabled, toast, announce, openMenu, initTooltips, initMenus } from "./ui";
const DEFAULT_UI = { theme: "system", sidebarW: 220, sidebarCollapsed: false, detailsH: 262, detailsOpen: true, tab: "general", zoom: 1 };
let ui = { ...DEFAULT_UI };
let settings;
const app = $("app");
const grid = $("grid");
// ---- settings persistence -------------------------------------------------------------------
let saveTimer = 0;
function saveUi() {
    clearTimeout(saveTimer);
    saveTimer = window.setTimeout(() => call("set_setting", { key: "ui", value: ui }).catch(() => { }), 300);
}
// ---- theme / zoom / layout ------------------------------------------------------------------
const darkMq = matchMedia("(prefers-color-scheme: dark)");
function resolvedTheme() {
    return ui.theme === "system" ? (darkMq.matches ? "dark" : "light") : ui.theme;
}
function applyTheme() {
    const t = resolvedTheme();
    document.documentElement.dataset.theme = t;
    const b = $("tb-theme");
    const label = t === "dark" ? "Switch to light theme" : "Switch to dark theme";
    b.innerHTML = icon(t === "dark" ? "sun" : "moon", 18);
    b.setAttribute("aria-label", label);
    b.dataset.tip = label;
}
darkMq.addEventListener("change", () => ui.theme === "system" && applyTheme());
function setTheme(t) {
    ui.theme = t;
    applyTheme();
    saveUi();
}
function applyZoom() {
    if (inTauri)
        getCurrentWebview().setZoom(ui.zoom).catch(() => { });
    else
        document.documentElement.style.zoom = String(ui.zoom);
}
function zoom(step) {
    ui.zoom = step == null ? 1 : Math.round(Math.max(0.9, Math.min(1.5, ui.zoom + step)) * 10) / 10;
    applyZoom();
    saveUi();
    zoomToast?.(false);
    zoomToast = toast({ text: `Zoom ${Math.round(ui.zoom * 100)}%`, timeout: 1500 });
}
let zoomToast = null;
function applyLayout() {
    app.style.setProperty("--sidebar-w", `${ui.sidebarW}px`);
    app.style.setProperty("--details-h", `${ui.detailsH}px`);
    app.classList.toggle("sb-collapsed", ui.sidebarCollapsed);
    app.classList.toggle("details-hidden", !ui.detailsOpen);
    // tooltips on sidebar items only matter when the labels are hidden
    document.querySelectorAll(".sb-item").forEach((b) => {
        if (ui.sidebarCollapsed)
            b.dataset.tip = b.querySelector(".sb-label").textContent;
        else
            delete b.dataset.tip;
    });
    $("split-sidebar").setAttribute("aria-valuenow", String(ui.sidebarW));
    $("split-details").setAttribute("aria-valuenow", String(ui.detailsH));
}
function toggleSidebar() {
    ui.sidebarCollapsed = !ui.sidebarCollapsed;
    applyLayout();
    saveUi();
}
function toggleDetails(open = !ui.detailsOpen) {
    ui.detailsOpen = open;
    applyLayout();
    saveUi();
}
// ---- actions --------------------------------------------------------------------------------
const fail = (e) => toast({ text: String(e), tone: "error" });
const PAUSABLE = new Set(["active", "queued", "merging"]);
const RESUMABLE = new Set(["paused", "failed"]);
function run(cmd, rows) {
    for (const r of rows)
        call(cmd, { id: r.id }).catch(fail);
}
function pauseReason(rows) {
    if (!rows.length)
        return "Select a download first";
    if (rows.some((r) => PAUSABLE.has(r.status)))
        return null;
    return rows.every((r) => r.status === "done") ? "Can't pause: already done" : "Can't pause: not running";
}
function resumeReason(rows) {
    if (!rows.length)
        return "Select a download first";
    if (rows.some((r) => RESUMABLE.has(r.status)))
        return null;
    return rows.every((r) => r.status === "done") ? "Can't resume: already done" : "Can't resume: already running";
}
const pauseSel = () => run("pause_download", selectedRows().filter((r) => PAUSABLE.has(r.status)));
const resumeSel = () => run("resume_download", selectedRows().filter((r) => RESUMABLE.has(r.status)));
function togglePause() {
    if (selectedRows().some((r) => PAUSABLE.has(r.status)))
        pauseSel();
    else
        resumeSel();
}
const pauseAll = () => call("pause_all").catch(fail);
const resumeAll = () => call("resume_all").catch(fail);
function openFile(r) {
    if (r.status !== "done")
        return showDetails(r, "general");
    call("open_file", { id: r.id }).catch(fail);
}
const showInFolder = (r) => call("show_in_folder", { id: r.id }).catch(fail);
function showDetails(r, tab) {
    if (!state.sel.has(r.id))
        selectOnly(r.id);
    scrollToRow(r.id);
    toggleDetails(true);
    setTab(tab);
    ui.tab = tab;
    saveUi();
}
async function restart(r) {
    try {
        if (r.status !== "failed")
            await call("cancel_download", { id: r.id });
        await call("resume_download", { id: r.id });
    }
    catch (e) {
        fail(e);
    }
}
function copy(text, what) {
    navigator.clipboard.writeText(text).then(() => toast({ text: `${what} copied`, timeout: 2000 }), fail);
}
/** Remove from list (file kept): hidden at once, deleted when the Undo toast expires. */
function removeSel() {
    const rows = selectedRows();
    if (!rows.length)
        return;
    const ids = rows.map((r) => r.id);
    const after = state.view.slice(state.view.indexOf(rows[rows.length - 1]) + 1).find((r) => !state.sel.has(r.id));
    ids.forEach((id) => state.hidden.add(id));
    selectOnly(after?.id ?? null);
    notify("view");
    const restore = () => {
        ids.forEach((id) => state.hidden.delete(id));
        notify("view");
    };
    const close = toast({
        text: rows.length === 1 ? `Removed "${rows[0].name}"` : `Removed ${rows.length} downloads`,
        actions: [{ label: "Undo (Ctrl+Z)", run: restore }],
        onExpire: () => {
            if (undoLast === undo)
                undoLast = null;
            ids.forEach((id) => call("delete_download", { id, withFile: false }).catch(fail));
        },
    });
    const undo = () => {
        close(false);
        restore();
    };
    undoLast = undo;
}
/** Ctrl+Z: the newest Undo toast that is still open. */
let undoLast = null;
async function deleteSel() {
    const rows = selectedRows();
    if (!rows.length)
        return;
    const one = rows.length === 1;
    const ok = await confirmDialog({
        title: one ? `Delete "${rows[0].name}" and its file?` : `Delete ${rows.length} downloads and their files?`,
        text: "The file is deleted from disk (unfinished downloads lose their parts). This can't be undone.",
        list: one ? undefined : [...rows.slice(0, 5).map((r) => r.name), ...(rows.length > 5 ? [`and ${rows.length - 5} more`] : [])],
        confirm: "Delete file",
        cancel: "Keep file",
        danger: true,
    });
    if (ok)
        for (const r of rows)
            call("delete_download", { id: r.id, withFile: true }).catch(fail);
}
function openAddDialog(o = {}) {
    openAdd({
        settings,
        ...o,
        onAdded: (d, title) => {
            state.titles.set(d.id, title);
            upsert(d);
            selectOnly(d.id);
            requestAnimationFrame(() => scrollToRow(d.id));
        },
    });
}
function openSettings() {
    settingsDialog({ settings, theme: ui.theme, setTheme, toast: (m) => toast({ text: m, tone: "error" }) });
}
const later = (what, phase) => `${what} ${what.endsWith("s") ? "arrive" : "arrives"} in Phase ${phase}`;
function menuItems() {
    const rows = selectedRows();
    const one = rows.length === 1 ? rows[0] : null;
    return [
        { label: "Open", icon: "arrow-square-out", kbd: "Enter", run: () => one && openFile(one), disabled: !one ? "Select one download" : one.status !== "done" ? "Not finished yet" : null },
        { label: "Show in folder", icon: "folder-open", kbd: "Ctrl+Enter", run: () => one && showInFolder(one), disabled: one ? null : "Select one download" },
        { sep: true },
        !pauseReason(rows)
            ? { label: "Pause", icon: "pause", kbd: "Space", run: pauseSel }
            : { label: "Resume", icon: "play", kbd: "Space", run: resumeSel, disabled: resumeReason(rows) },
        { label: "Restart", icon: "arrow-clockwise", run: () => rows.filter((r) => r.status !== "done").forEach(restart), disabled: rows.some((r) => r.status !== "done") ? null : "Finished downloads can't restart" },
        { label: "Refresh URL…", icon: "link", run: () => one && refreshDialog(one), disabled: !one ? "Select one download" : RESUMABLE.has(one.status) ? null : "Pause it first" },
        { label: "Copy URL", icon: "copy", run: () => copy(rows.map((r) => r.url).join("\n"), rows.length > 1 ? "URLs" : "URL") },
        { sep: true },
        { label: "Move to queue", icon: "queue", disabled: later("Queues", 2) },
        { label: "Priority up", icon: "arrow-up", kbd: "Alt+↑", disabled: later("Queue order", 2) },
        { label: "Priority down", icon: "arrow-down", kbd: "Alt+↓", disabled: later("Queue order", 2) },
        { label: "Speed limit…", icon: "gauge", disabled: later("Speed limits", 2) },
        { label: "Connections…", icon: "list", disabled: later("The Properties dialog", 6) },
        { label: "Category", icon: "file", disabled: "Changing the category arrives in a later phase" },
        { label: "Tags", icon: "tag", disabled: "Tags arrive in a later phase" },
        { label: "Properties", icon: "sliders", kbd: "Alt+Enter", disabled: later("The Properties dialog", 6) },
        { sep: true },
        { label: "Remove from list", icon: "trash", kbd: "Delete", run: removeSel },
        { label: "Delete with file…", icon: "trash", kbd: "Shift+Del", run: deleteSel, danger: true },
    ];
}
// ---- toolbar --------------------------------------------------------------------------------
function initToolbar() {
    const bind = (id, fn) => {
        const b = $(id);
        b.addEventListener("click", () => !isDisabled(b) && fn());
    };
    bind("tb-add", () => openAddDialog());
    bind("tb-resume", resumeSel);
    bind("tb-pause", pauseSel);
    bind("tb-stop", pauseAll);
    bind("tb-remove", removeSel);
    bind("tb-settings", openSettings);
    bind("tb-theme", () => setTheme(resolvedTheme() === "dark" ? "light" : "dark"));
    setDisabled($("tb-queue"), later("Queues", 2));
    setDisabled($("tb-scheduler"), later("The scheduler", 2));
    const search = $("search");
    let t = 0;
    search.addEventListener("input", () => {
        clearTimeout(t);
        t = window.setTimeout(() => {
            state.search = search.value;
            notify("view");
        }, 120);
    });
    search.addEventListener("keydown", (e) => {
        if (e.key === "Escape" && search.value) {
            search.value = "";
            state.search = "";
            notify("view");
            e.stopPropagation();
        }
        else if (e.key === "ArrowDown" || e.key === "Enter") {
            grid.focus();
            e.preventDefault();
        }
    });
    // arrows move between toolbar buttons
    $("toolbar").addEventListener("keydown", (e) => {
        if (e.key !== "ArrowLeft" && e.key !== "ArrowRight")
            return;
        if (e.target.matches("input"))
            return;
        const btns = [...$("toolbar").querySelectorAll("button")];
        const i = btns.indexOf(document.activeElement);
        if (i < 0)
            return;
        e.preventDefault();
        btns[(i + (e.key === "ArrowRight" ? 1 : -1) + btns.length) % btns.length].focus();
    });
    const update = () => {
        const rows = selectedRows();
        setDisabled($("tb-pause"), pauseReason(rows));
        setDisabled($("tb-resume"), resumeReason(rows));
        setDisabled($("tb-remove"), rows.length ? null : "Select a download first");
        const c = state.counts;
        setDisabled($("tb-stop"), c && c.active + c.queued > 0 ? null : "Nothing is running");
    };
    sub("view", update);
    sub("selection", update);
}
// ---- sidebar --------------------------------------------------------------------------------
function initSidebar() {
    const nav = $("sidebar");
    const items = [];
    const section = (title) => nav.append(h("div", { class: "sb-h", text: title }));
    const item = (f, label, ic, cls = "") => {
        const count = h("span", { class: "count num" });
        const btn = h("button", { class: `sb-item ${cls}`, type: "button", tabindex: -1 }, h("span", { class: "sb-ic", html: icon(ic) }), h("span", { class: "sb-label", text: label }), count);
        btn.addEventListener("click", () => {
            state.filter = f;
            notify("view");
        });
        nav.append(btn);
        items.push({ f, btn, count, label });
    };
    section("Status");
    item({ kind: "status", value: "all" }, "All", "list");
    for (const s of ["active", "queued", "paused", "done", "failed"])
        item({ kind: "status", value: s }, STATUS[s].label, STATUS[s].icon, `st-${s}`);
    section("Categories");
    for (const c of CATEGORIES)
        item({ kind: "cat", value: c }, c, CATEGORY_ICON[c]);
    section("Queues");
    item({ kind: "queue", value: "Main" }, "Main", "queue");
    section("Tags");
    nav.append(h("p", { class: "sb-empty muted", text: "No tags yet." }));
    const same = (a, b) => a.kind === b.kind && a.value === b.value;
    sub("view", () => {
        const c = state.counts;
        for (const it of items) {
            const on = same(it.f, state.filter);
            it.btn.setAttribute("aria-current", String(on));
            it.btn.tabIndex = on ? 0 : -1;
            const n = !c ? 0 : it.f.kind === "status" ? c.status[it.f.value] : it.f.kind === "cat" ? c.cat[it.f.value] : c.main;
            it.count.textContent = String(n);
            it.btn.setAttribute("aria-label", `${it.label}, ${n}`);
        }
    });
    // arrows move inside the sidebar; one tab stop (the current filter)
    nav.addEventListener("keydown", (e) => {
        const btns = items.map((i) => i.btn);
        const i = btns.indexOf(document.activeElement);
        if (i < 0)
            return;
        const to = e.key === "ArrowDown" ? i + 1 : e.key === "ArrowUp" ? i - 1 : e.key === "Home" ? 0 : e.key === "End" ? btns.length - 1 : null;
        if (to == null)
            return;
        e.preventDefault();
        btns[Math.max(0, Math.min(btns.length - 1, to))].focus();
    });
}
// ---- status bar, empty state ----------------------------------------------------------------
function initStatusbar() {
    setDisabled($("sb-speed"), later("Speed modes", 2));
    setDisabled($("sb-done"), later("When-done actions", 2));
    const down = $("sb-down");
    const counts = $("sb-counts");
    const update = () => {
        let bps = 0;
        for (const r of state.rows.values())
            if (r.status === "active")
                bps += r.bps;
        down.textContent = bps > 0 ? speed(bps) : "0 B/s";
        const c = state.counts;
        counts.textContent = c ? `${c.active} active · ${c.queued} queued` : "";
    };
    sub("view", update);
    sub("tick", update);
}
function initEmpty() {
    $("empty-add").addEventListener("click", () => openAddDialog());
    $("empty-clear").addEventListener("click", () => {
        state.filter = { kind: "status", value: "all" };
        state.search = "";
        $("search").value = "";
        notify("view");
    });
    sub("view", () => {
        const any = (state.counts?.status.all ?? 0) > 0;
        const shown = state.view.length > 0;
        $("empty").hidden = shown;
        $("empty-none").hidden = any;
        $("empty-filter").hidden = !any;
        grid.classList.toggle("is-empty", !shown);
    });
}
// ---- splitters (pointer + keyboard, double-click resets, sizes remembered) -------------------
function splitter(el, o) {
    const clamp = (v) => Math.round(Math.max(o.min, Math.min(o.max(), v)));
    const apply = (v) => {
        o.set(clamp(v));
        applyLayout();
    };
    el.addEventListener("pointerdown", (e) => {
        e.preventDefault();
        el.setPointerCapture(e.pointerId);
        const start = o.axis === "x" ? e.clientX : e.clientY;
        const startVal = o.get();
        const move = (m) => apply(startVal + ((o.axis === "x" ? m.clientX : m.clientY) - start) * o.sign);
        const up = () => {
            el.removeEventListener("pointermove", move);
            el.removeEventListener("pointerup", up);
            saveUi();
        };
        el.addEventListener("pointermove", move);
        el.addEventListener("pointerup", up);
    });
    el.addEventListener("keydown", (e) => {
        const step = e.shiftKey ? 40 : 10;
        // x: Right widens the sidebar; y: Up makes the details panel taller
        const keys = o.axis === "x" ? { ArrowRight: step, ArrowLeft: -step } : { ArrowUp: step, ArrowDown: -step };
        if (e.key in keys)
            apply(o.get() + keys[e.key]);
        else if (e.key === "Home")
            apply(o.min);
        else if (e.key === "End")
            apply(o.max());
        else
            return;
        e.preventDefault();
        saveUi();
    });
    el.addEventListener("dblclick", () => {
        apply(o.reset);
        saveUi();
    });
}
function initSplitters() {
    splitter($("split-sidebar"), { get: () => ui.sidebarW, set: (v) => (ui.sidebarW = v), min: 180, max: () => 320, axis: "x", sign: 1, reset: 220 });
    const content = $("content");
    splitter($("split-details"), {
        get: () => ui.detailsH,
        set: (v) => (ui.detailsH = v),
        min: 140,
        max: () => Math.max(140, content.clientHeight - 120),
        axis: "y",
        sign: -1,
        reset: DEFAULT_UI.detailsH,
    });
    $("details-hide").addEventListener("click", () => toggleDetails(false));
}
// ---- keyboard map (§6.1) ----------------------------------------------------------------------
function initKeys() {
    document.addEventListener("keydown", (e) => {
        if (document.querySelector("dialog[open]") || document.querySelector(".menu"))
            return;
        const t = e.target;
        const inText = t.matches("input, textarea, select, [contenteditable]");
        const ctrl = e.ctrlKey || e.metaKey;
        const k = e.key.length === 1 ? e.key.toLowerCase() : e.key;
        const done = () => {
            e.preventDefault();
            e.stopPropagation();
        };
        if (ctrl && e.shiftKey && !e.altKey) {
            if (k === "p")
                return done(), pauseAll();
            if (k === "r")
                return done(), resumeAll();
        }
        if (ctrl && !e.shiftKey && !e.altKey) {
            switch (k) {
                case "n": return done(), openAddDialog();
                case "f": return done(), $("search").select();
                case "b": return done(), toggleSidebar();
                case "i": return done(), toggleDetails();
                case ",": return done(), openSettings();
                case "=":
                case "+": return done(), zoom(0.1);
                case "-": return done(), zoom(-0.1);
                case "0": return done(), zoom(null);
                case "a":
                    if (inText)
                        return;
                    done();
                    selectAll();
                    return grid.focus();
                case "z":
                    if (inText || !undoLast)
                        return;
                    done();
                    undoLast();
                    undoLast = null;
                    return;
                case "r":
                    return done(); // no page reload: the window would lose its state
            }
        }
        if (e.key === "F5")
            return done();
        // the rest act on the selection: only from the grid (or nothing focused), so Space / Enter keep working on buttons
        if (inText || (t !== grid && t !== document.body))
            return;
        const cur = currentRow();
        if (e.key === " " && !ctrl && !e.altKey)
            return done(), togglePause();
        if (e.key === "Enter") {
            if (e.altKey)
                return done(), toast({ text: later("The Properties dialog", 6) });
            if (!cur)
                return;
            return done(), ctrl ? showInFolder(cur) : openFile(cur);
        }
        if (e.key === "Delete")
            return done(), e.shiftKey ? deleteSel() : removeSel();
        if (e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown"))
            return done(), toast({ text: later("Queue order", 2) });
    });
    // Ctrl+V outside a text field: add from the clipboard
    document.addEventListener("paste", (e) => {
        if (document.querySelector("dialog[open]"))
            return;
        if (e.target.matches?.("input, textarea, [contenteditable]"))
            return;
        const text = e.clipboardData?.getData("text")?.trim() ?? "";
        if (!looksLikeUrl(text))
            return void toast({ text: "The clipboard doesn't hold a link." });
        e.preventDefault();
        openAddDialog({ url: text });
    });
}
// ---- boot -----------------------------------------------------------------------------------
async function boot() {
    if (import.meta.env.DEV)
        await (await import("./dev")).install();
    hydrateIcons();
    initTooltips();
    initMenus();
    settings = await call("get_settings").catch((e) => {
        fail(e);
        return { dir: "", connections: 8, maxActive: 3, autoRetry: true, ui: {} };
    });
    ui = { ...DEFAULT_UI, ...settings.ui };
    applyTheme();
    applyZoom();
    initSidebar();
    initTable(grid, {
        activate: openFile,
        menu: (x, y) => openMenu(menuItems(), x, y, "Download actions"),
    });
    initDetails({
        retry: (r) => call("retry_download", { id: r.id }).catch(fail),
        refresh: (r) => refreshDialog(r),
        showInFolder,
        copy,
        tabChanged: (tab) => {
            ui.tab = tab;
            saveUi();
        },
    }, ui.tab);
    initToolbar();
    initStatusbar();
    initEmpty();
    initSplitters();
    initKeys();
    applyLayout();
    setTransitionHandler((row) => {
        if (row.status === "done") {
            announce(`${row.name} finished`);
            toast({
                text: `${row.name} downloaded`,
                tone: "success",
                actions: [
                    { label: "Open", run: () => openFile(row) },
                    { label: "Show in folder", run: () => showInFolder(row) },
                ],
            });
        }
        else if (row.status === "failed" && row.error !== "Canceled") {
            announce(`${row.name} failed`);
            toast({ text: `${row.name} failed: ${row.error ?? "unknown error"}`, tone: "error", actions: [{ label: "Details", run: () => showDetails(row, "general") }] });
        }
    });
    on("job-updated", (d) => upsert(d));
    on("job-removed", (id) => remove(id));
    on("jobs-progress", applyProgress);
    on("incoming-url", (inc) => openAddDialog({ incoming: inc }));
    const rows = await call("list_downloads").catch((e) => (fail(e), []));
    rows.forEach((d) => upsert(d, true));
    notify("view");
}
boot();

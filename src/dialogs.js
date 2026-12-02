// Dialogs on native <dialog>.showModal(): focus trapped (page inert), Esc closes, focus returns to the opener.
import { call } from "./api";
import { icon } from "./icons";
import { bytes, duration } from "./format";
import { CATEGORY_ICON, categoryOf, categoryOfExt, folderFor } from "./categories";
import { h, setDisabled, isDisabled } from "./ui";
let uid = 0;
function makeDialog(title, size, cls = "") {
    const id = `dlg-${++uid}`;
    const opener = document.activeElement;
    const close = () => dlg.open && dlg.close();
    const x = h("button", { class: "btn btn-ghost btn-icon", type: "button", "aria-label": "Close", html: icon("x") });
    x.addEventListener("click", close);
    const body = h("div", { class: "dlg-body" });
    const foot = h("div", { class: "dlg-foot" });
    const dlg = h("dialog", { class: `dialog ${size} ${cls}`, "aria-labelledby": id }, h("div", { class: "dlg-head" }, h("h2", { id, text: title }), x), body, foot);
    dlg.addEventListener("close", () => {
        dlg.remove();
        (opener?.isConnected ? opener : document.getElementById("grid"))?.focus();
    });
    document.body.append(dlg);
    return { dlg, body, foot, close };
}
function btn(label, cls, run, type = "button") {
    const b = h("button", { class: `btn ${cls}`, type, text: label });
    if (run)
        b.addEventListener("click", () => !isDisabled(b) && run());
    return b;
}
function field(label, control, forId, hint, error) {
    return h("div", { class: "field" }, forId ? h("label", { class: "label", for: forId, text: label }) : h("span", { class: "label", text: label }), control, hint ?? null, error ?? null);
}
export const looksLikeUrl = (s) => /^(https?|s?ftp):\/\/\S+$/i.test(s.trim());
async function clipboardUrl() {
    try {
        const t = (await navigator.clipboard.readText()).trim();
        return looksLikeUrl(t) ? t : null;
    }
    catch {
        return null; // no permission / empty clipboard
    }
}
// ---- confirm --------------------------------------------------------------------------------
export function confirmDialog(o) {
    return new Promise((resolve) => {
        const d = makeDialog(o.title, "sm");
        let ok = false;
        d.body.append(h("p", { class: "dlg-text", text: o.text }));
        if (o.list?.length)
            d.body.append(h("ul", { class: "dlg-list" }, ...o.list.map((n) => h("li", { text: n }))));
        const cancel = btn(o.cancel, "btn-secondary", d.close);
        const yes = btn(o.confirm, o.danger ? "btn-danger" : "btn-primary", () => {
            ok = true;
            d.close();
        });
        d.foot.append(cancel, yes);
        d.dlg.addEventListener("close", () => resolve(ok));
        d.dlg.showModal();
        cancel.focus(); // not undoable: the safe choice has focus
    });
}
// ---- refresh URL ----------------------------------------------------------------------------
export async function refreshDialog(row) {
    const d = makeDialog("Refresh link", "sm");
    const input = h("input", { class: "input mono", id: "refresh-url", type: "url", autocomplete: "off", spellcheck: "false" });
    const err = h("p", { class: "field-error", role: "alert", hidden: true });
    const form = h("form", { class: "dlg-form" });
    form.append(h("p", { class: "dlg-text", text: `New link for "${row.name}". Downloaded parts are kept when the server reports the same file.` }), field("New URL", input, "refresh-url", null, err));
    d.body.append(form);
    const go = btn("Refresh URL", "btn-primary", () => form.requestSubmit());
    d.foot.append(btn("Cancel", "btn-ghost", d.close), go);
    form.addEventListener("submit", (e) => {
        e.preventDefault();
        const url = input.value.trim();
        if (!looksLikeUrl(url)) {
            err.textContent = "Enter an http, https, ftp or sftp link.";
            err.hidden = false;
            return;
        }
        call("refresh_url", { id: row.id, url })
            .then(d.close)
            .catch((x) => {
            err.textContent = String(x);
            err.hidden = false;
        });
    });
    d.dlg.showModal();
    input.value = (await clipboardUrl()) ?? row.url;
    input.select();
}
// ---- settings -------------------------------------------------------------------------------
export function settingsDialog(o) {
    const d = makeDialog("Settings", "md");
    const group = h("div", { class: "radios", role: "radiogroup", "aria-labelledby": "set-theme-l" });
    for (const [v, label] of [["system", "System"], ["dark", "Dark"], ["light", "Light"]]) {
        const r = h("input", { type: "radio", name: "theme", value: v, checked: o.theme === v });
        r.addEventListener("change", () => r.checked && o.setTheme(v));
        group.append(h("label", { class: "radio" }, r, h("span", { text: label })));
    }
    const dir = h("input", { class: "input", id: "set-dir", readonly: true, value: o.settings.dir });
    const change = btn("Change…", "btn-secondary", async () => {
        const picked = await call("pick_folder", { current: dir.value });
        if (!picked)
            return;
        try {
            await call("set_setting", { key: "dir", value: picked });
            dir.value = o.settings.dir = picked;
        }
        catch (e) {
            o.toast(String(e));
        }
    });
    const retry = h("input", { type: "checkbox", id: "set-retry", checked: o.settings.autoRetry });
    retry.addEventListener("change", async () => {
        try {
            await call("set_setting", { key: "autoRetry", value: retry.checked });
            o.settings.autoRetry = retry.checked;
        }
        catch (e) {
            retry.checked = o.settings.autoRetry;
            o.toast(String(e));
        }
    });
    d.body.append(h("div", { class: "field" }, h("span", { class: "label", id: "set-theme-l", text: "Theme" }), group, h("p", { class: "hint", text: "System follows the Windows setting." })), field("Download folder", h("div", { class: "input-row" }, dir, change), "set-dir", h("p", { class: "hint", text: "Each category saves to its own subfolder here (Video, Music, Documents, Compressed, Programs); Other saves here directly." })), h("div", { class: "field" }, h("label", { class: "radio" }, retry, h("span", { text: "Auto-retry failed downloads" })), h("p", { class: "hint", text: "Retries without limit (2 s, 4 s … 1 min apart) and continues where it stopped. Errors a retry can't fix, like a private video or a full disk, still fail. Pause or Remove stops it." })), h("p", { class: "hint", text: "Changes apply immediately. More settings arrive in later phases." }));
    d.foot.append(btn("Close", "btn-primary", d.close));
    d.dlg.showModal();
    group.querySelector("input:checked")?.focus();
}
let addOpen = null;
export function openAdd(o) {
    if (addOpen)
        return addOpen(o); // already open: take the new link
    const d = makeDialog("Add download", "md", "add");
    const tabs = h("div", { class: "tabs dlg-tabs", role: "tablist", "aria-label": "Add mode" });
    const single = h("button", { class: "tab", role: "tab", type: "button", "aria-selected": "true", id: "add-tab-single", "aria-controls": "add-panel", text: "Single" });
    const batch = h("button", { class: "tab", role: "tab", type: "button", "aria-selected": "false", tabindex: -1, text: "Batch", "data-tip": "Batch add" });
    setDisabled(batch, "Arrives in Phase 3");
    tabs.append(single, batch);
    tabs.addEventListener("keydown", (e) => {
        if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
            e.preventDefault();
            (document.activeElement === single ? batch : single).focus();
        }
    });
    d.dlg.insertBefore(tabs, d.body);
    d.body.id = "add-panel";
    d.body.setAttribute("role", "tabpanel");
    d.body.setAttribute("aria-labelledby", "add-tab-single");
    const url = h("input", { class: "input mono", id: "add-url", type: "text", autocomplete: "off", spellcheck: "false", placeholder: "https://… or ftp://…" });
    const analyzeBtn = btn("Analyze", "btn-secondary", undefined, "submit");
    const urlHint = h("p", { class: "hint", text: "Paste a link to a file or a video page, then press Enter." });
    const err = h("p", { class: "field-error", role: "alert", hidden: true });
    const form = h("form", { class: "dlg-form" }, field("URL", h("div", { class: "input-row" }, url, analyzeBtn), "add-url", urlHint, err));
    const result = h("div", { class: "add-result", hidden: true });
    d.body.append(form, result);
    const paused = btn("Add paused", "btn-secondary", () => add(true));
    const now = btn("Download now", "btn-primary", () => add(false));
    d.foot.append(btn("Cancel", "btn-ghost", d.close), paused, now);
    let seq = 0;
    let analyzing = false;
    let cur = null;
    // the result form's live values
    let dir = o.settings.dir;
    let dirTouched = false;
    let category = "Other";
    let formatId = "";
    let connections = o.settings.connections;
    let nameInput = null;
    let resultError = null;
    const canAdd = (reason) => {
        setDisabled(paused, reason);
        setDisabled(now, reason);
    };
    canAdd("Analyze a link first");
    const showError = (msg) => {
        err.textContent = msg ?? "";
        err.hidden = !msg;
    };
    const busy = (on) => {
        analyzing = on;
        analyzeBtn.innerHTML = on ? `${icon("circle-notch")}<span>Analyzing…</span>` : "Analyze";
        analyzeBtn.classList.toggle("busy", on);
    };
    let lastLink = "";
    async function analyze(link, headers = {}) {
        lastLink = link;
        const my = ++seq;
        busy(true);
        showError(null);
        result.hidden = true;
        cur = null;
        canAdd("Analyze a link first");
        try {
            const info = await call("resolve_url", { url: link, headers });
            if (my === seq)
                show(info, headers);
        }
        catch (e) {
            if (my === seq)
                showError(String(e));
        }
        finally {
            if (my === seq)
                busy(false);
        }
    }
    function pickCategory(c) {
        category = c;
        if (!dirTouched)
            dir = folderFor(o.settings.dir, c);
        result.querySelectorAll("[data-cat]").forEach((b) => (b.textContent = c));
        result.querySelectorAll("[data-cat-ic]").forEach((b) => (b.innerHTML = icon(CATEGORY_ICON[c], 28)));
        const dirInput = result.querySelector("#add-dir");
        if (dirInput)
            dirInput.value = dir;
    }
    function folderField() {
        const dirInput = h("input", { class: "input", id: "add-dir", readonly: true, value: dir });
        const change = btn("Change…", "btn-secondary", async () => {
            const picked = await call("pick_folder", { current: dir });
            if (picked) {
                dir = dirInput.value = picked;
                dirTouched = true;
            }
        });
        return field("Save to", h("div", { class: "input-row" }, dirInput, change), "add-dir", h("p", { class: "hint" }, "Category folder for ", h("span", { "data-cat": "" }), "."));
    }
    function show(info, headers, filename) {
        cur = { info, headers, filename };
        result.textContent = "";
        dirTouched = false;
        connections = o.settings.connections;
        resultError = h("p", { class: "field-error", role: "alert", hidden: true });
        if (info.kind === "file") {
            const f = info.formats[0];
            formatId = f?.format_id ?? "file";
            nameInput = h("input", { class: "input name-input", "aria-label": "File name", value: filename || info.title, spellcheck: "false" });
            nameInput.addEventListener("input", () => pickCategory(categoryOf(nameInput.value)));
            const res = info.resumable;
            const meta = `${bytes(f?.filesize)} · Resumable: ${res == null ? "checked when it starts" : res ? "yes (server sends ranges)" : "no (one connection)"}`;
            result.append(h("div", { class: "card" }, h("span", { class: "card-ic", "data-cat-ic": "" }), h("div", { class: "card-main" }, nameInput, h("div", { class: "muted", text: meta })), h("span", { class: "badge", "data-cat": "" })));
            // connections stepper 1–32
            const num = h("input", { class: "input stepper-num num", id: "add-conn", type: "number", min: 1, max: 32, step: 1, value: res === false ? 1 : connections, "aria-label": "Connections" });
            const dec = h("button", { class: "btn btn-ghost btn-icon", type: "button", "aria-label": "Fewer connections", text: "−" });
            const inc = h("button", { class: "btn btn-ghost btn-icon", type: "button", "aria-label": "More connections", text: "+" });
            const connErr = h("p", { class: "field-error", role: "alert", hidden: true });
            const set = (v) => {
                num.value = String(Math.max(1, Math.min(32, v)));
                validate();
            };
            const validate = () => {
                const v = Number(num.value);
                const ok = Number.isInteger(v) && v >= 1 && v <= 32;
                connErr.textContent = ok ? "" : "Connections must be a whole number from 1 to 32.";
                connErr.hidden = ok;
                if (ok)
                    connections = v;
                canAdd(ok ? null : "Fix the connections value");
            };
            dec.addEventListener("click", () => !isDisabled(dec) && set(Number(num.value) - 1));
            inc.addEventListener("click", () => !isDisabled(inc) && set(Number(num.value) + 1));
            num.addEventListener("input", validate);
            const stepper = h("div", { class: "stepper", role: "group", "aria-label": "Connections" }, dec, num, inc);
            let connHint = h("p", { class: "hint", text: "Parts downloaded at the same time." });
            if (res === false) {
                connections = 1;
                num.disabled = true;
                setDisabled(dec, "This server doesn't send ranges");
                setDisabled(inc, "This server doesn't send ranges");
                connHint = h("p", { class: "hint", text: "One connection: this server doesn't send ranges." });
            }
            const queue = h("select", { class: "input", id: "add-queue" }, h("option", { text: "Main" }));
            queue.title = "More queues arrive in Phase 2";
            result.append(h("div", { class: "grid2" }, field("Connections", stepper, "add-conn", connHint, connErr), field("Queue", queue, "add-queue", h("p", { class: "hint", text: "More queues arrive in Phase 2." }))), folderField());
            pickCategory(categoryOf(nameInput.value));
        }
        else {
            formatId = info.formats[0]?.format_id ?? "";
            const list = h("div", { class: "formats", role: "radiogroup", "aria-labelledby": "add-fmt-l" });
            const have = new Set();
            const sizeCells = new Map();
            let pending = !!info.formatsPending;
            // "…" while yt-dlp's exact list is loading, "—" when the size stays unknown
            const sizeText = (f, pending) => f?.filesize ? `${f.approx ? "≈ " : ""}${bytes(f.filesize)}` : pending ? "…" : "—";
            const addFormat = (f, checked, into) => {
                have.add(f.format_id);
                const size = h("span", { class: "muted num r", text: sizeText(f, pending) });
                sizeCells.set(f.format_id, size);
                const r = h("input", { type: "radio", name: "fmt", value: f.format_id, checked });
                r.addEventListener("change", () => {
                    formatId = f.format_id;
                    pickCategory(categoryOfExt(f.ext) === "Music" ? "Music" : "Video");
                });
                into.append(h("label", { class: "fmt-row" }, r, h("span", { class: "fmt-label", text: f.label }), h("span", { class: "muted", text: f.ext }), size));
            };
            info.formats.forEach((f, i) => addFormat(f, i === 0, list));
            const metaText = (dur, n) => [duration(dur), `${n} formats`].filter(Boolean).join(" · ");
            const meta = h("div", { class: "muted", text: info.formatsPending ? "Ready to download · exact formats loading" : metaText(info.duration, info.formats.length) });
            // thumbnail from the site (https only, img-src in the CSP); the category icon when there is none
            const pic = info.thumbnail ? h("img", { class: "card-thumb", src: info.thumbnail, alt: "", referrerpolicy: "no-referrer" }) : h("span", { class: "card-ic", "data-cat-ic": "" });
            result.append(h("div", { class: "card" }, pic, h("div", { class: "card-main" }, h("strong", { class: "ellipsis", text: info.title }), meta), h("span", { class: "badge", "data-cat": "" })), h("div", { class: "field" }, h("span", { class: "label", id: "add-fmt-l", text: "Format" }), list), folderField());
            if (info.formatsPending) {
                // stage 2: yt-dlp's exact list (sizes, every resolution) under the ready-made choices
                const mySeq = seq;
                const head = h("div", { class: "more-head muted", html: `${icon("circle-notch").replace('class="ic"', 'class="ic spin"')}<span>More formats…</span>` });
                const more = h("div", { class: "formats", role: "group", "aria-label": "More formats" });
                list.after(head, more);
                call("media_formats", { url: info.url, headers })
                    .then((full) => {
                    if (mySeq !== seq)
                        return;
                    // sizes for the quick choices already shown
                    pending = false;
                    const known = new Map([...(full.presets ?? []), ...full.formats].map((f) => [f.format_id, f]));
                    for (const [id, cell] of sizeCells)
                        cell.textContent = sizeText(known.get(id), false);
                    const extra = full.formats.filter((f) => !have.has(f.format_id));
                    extra.forEach((f) => addFormat(f, false, more));
                    head.textContent = extra.length ? "More formats" : "";
                    meta.textContent = metaText(full.duration, have.size);
                })
                    .catch((e) => {
                    if (mySeq !== seq)
                        return;
                    head.textContent = `More formats unavailable: ${e}`;
                    for (const cell of sizeCells.values())
                        if (cell.textContent === "…")
                            cell.textContent = "—";
                });
            }
            nameInput = null;
            pickCategory(categoryOfExt(info.formats[0]?.ext ?? "") === "Music" ? "Music" : "Video");
        }
        result.append(resultError);
        result.hidden = false;
        canAdd(null);
        now.focus();
    }
    function add(startPaused) {
        if (!cur)
            return;
        const { info, headers, filename } = cur;
        const name = nameInput?.value.trim();
        const req = {
            url: info.url,
            kind: info.kind,
            formatId,
            dir,
            filename: info.kind === "file" ? name || filename || null : filename ?? null,
            headers,
            connections: info.kind === "file" ? connections : null,
            category,
            paused: startPaused,
        };
        call("add_download", { req })
            .then((dl) => {
            o.onAdded(dl, info.kind === "media" ? info.title : name || info.title);
            d.close();
        })
            .catch((e) => {
            resultError.textContent = String(e);
            resultError.hidden = false;
        });
    }
    // analyze as soon as a link is pasted or typed (a newer link cancels the older one)
    let typing = 0;
    url.addEventListener("input", () => {
        clearTimeout(typing);
        const link = url.value.trim();
        if (looksLikeUrl(link) && link !== lastLink)
            typing = window.setTimeout(() => analyze(link), 250);
    });
    form.addEventListener("submit", (e) => {
        e.preventDefault();
        const link = url.value.trim();
        if (!link)
            return showError("Paste a link first.");
        analyze(link);
    });
    // Esc while analyzing cancels the analyze; the next Esc closes
    d.dlg.addEventListener("cancel", (e) => {
        if (!analyzing)
            return;
        e.preventDefault();
        seq++;
        busy(false);
        urlHint.textContent = "Analyze canceled.";
    });
    d.dlg.addEventListener("close", () => (addOpen = null));
    const take = (n) => {
        if (n.incoming) {
            const { url: link, kind, filename, filesize, ...headers } = n.incoming;
            url.value = link;
            urlHint.textContent = "Sent from the browser.";
            if (kind === "file") {
                seq++;
                busy(false);
                const name = filename || link.split(/[?#]/)[0].split("/").filter(Boolean).pop() || "download";
                const ext = name.includes(".") ? name.split(".").pop() : "";
                show({ title: name, url: link, kind, formats: [{ format_id: "file", label: "Original file", ext, filesize: filesize ?? null }], resumable: null }, headers, filename);
            }
            else
                analyze(link, headers);
        }
        else if (n.url) {
            url.value = n.url;
            urlHint.textContent = "Pasted link.";
            analyze(n.url);
        }
    };
    addOpen = take;
    d.dlg.showModal();
    url.focus();
    if (o.url || o.incoming)
        take(o);
    else
        clipboardUrl().then((t) => {
            if (t && !url.value) {
                url.value = t;
                url.select();
                urlHint.textContent = "Filled from the clipboard.";
                analyze(t);
            }
        });
}

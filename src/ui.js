// Small shared widgets: tooltip, toasts, context menu, live-region announcer.
import { icon } from "./icons";
export const $ = (id) => document.getElementById(id);
export function h(tag, props = {}, ...children) {
    const el = document.createElement(tag);
    for (const [k, v] of Object.entries(props)) {
        if (v === undefined || v === false)
            continue;
        if (k === "class")
            el.className = String(v);
        else if (k === "text")
            el.textContent = String(v);
        else if (k === "html")
            el.innerHTML = String(v); // only ever our own icon markup
        else
            el.setAttribute(k, v === true ? "" : String(v));
    }
    for (const c of children)
        if (c != null)
            el.append(c);
    return el;
}
/** Mark a control unavailable without removing it from the tab order, so its reason stays readable. */
export function setDisabled(el, reason) {
    if (reason) {
        el.setAttribute("aria-disabled", "true");
        el.dataset.reason = reason;
        el.setAttribute("aria-description", reason);
    }
    else {
        el.removeAttribute("aria-disabled");
        delete el.dataset.reason;
        el.removeAttribute("aria-description");
    }
}
export const isDisabled = (el) => el.getAttribute("aria-disabled") === "true";
// ---- tooltip (500 ms, hover and keyboard focus) -----------------------------------------------
let tipTimer = 0;
let tipFor = null;
function tipText(el) {
    const base = el.dataset.tip ?? "";
    const reason = el.dataset.reason;
    return reason ? (base ? `${base} — ${reason}` : reason) : base;
}
function showTip(el) {
    const tip = $("tooltip");
    const text = tipText(el);
    if (!text || !el.isConnected)
        return;
    tip.textContent = text;
    tip.hidden = false;
    const r = el.getBoundingClientRect();
    const t = tip.getBoundingClientRect();
    const below = r.bottom + 6 + t.height < innerHeight;
    tip.style.left = `${Math.max(4, Math.min(innerWidth - t.width - 4, r.left + r.width / 2 - t.width / 2))}px`;
    tip.style.top = `${below ? r.bottom + 6 : r.top - t.height - 6}px`;
}
export function hideTip() {
    clearTimeout(tipTimer);
    tipFor = null;
    $("tooltip").hidden = true;
}
function armTip(el) {
    if (tipFor === el)
        return;
    hideTip();
    tipFor = el;
    tipTimer = window.setTimeout(() => showTip(el), 500);
}
export function initTooltips() {
    const target = (e) => e.target.closest?.("[data-tip],[data-reason]") ?? null;
    document.addEventListener("pointerover", (e) => {
        const el = target(e);
        if (el)
            armTip(el);
        else if (tipFor)
            hideTip();
    });
    document.addEventListener("focusin", (e) => {
        const el = target(e);
        if (el?.matches(":focus-visible"))
            armTip(el);
        else
            hideTip();
    });
    document.addEventListener("pointerdown", hideTip);
    document.addEventListener("keydown", hideTip);
    document.addEventListener("scroll", hideTip, true);
}
// ---- live region: finishes and failures only ------------------------------------------------
export function announce(text) {
    const live = $("live");
    live.textContent = "";
    setTimeout(() => (live.textContent = text), 60);
}
const TONE_ICON = { info: "info", success: "check-circle", error: "warning-circle" };
const closers = new WeakMap();
export function toast(o) {
    const box = $("toasts");
    const tone = o.tone ?? "info";
    let left = o.timeout ?? (tone === "error" ? 10000 : 5000);
    let started = Date.now();
    let timer = 0;
    let done = false;
    const el = h("div", { class: `toast tone-${tone}` });
    const close = (expired) => {
        if (done)
            return;
        done = true;
        clearTimeout(timer);
        el.remove();
        if (expired)
            o.onExpire?.();
    };
    el.append(h("span", { class: "toast-ic", html: icon(TONE_ICON[tone], 16) }), h("span", { class: "toast-text", text: o.text }));
    for (const a of o.actions ?? []) {
        const b = h("button", { class: "btn btn-ghost btn-sm toast-act", type: "button", text: a.label });
        b.addEventListener("click", () => {
            close(false);
            a.run();
        });
        el.append(b);
    }
    const x = h("button", { class: "btn btn-ghost btn-icon btn-sm", type: "button", "aria-label": "Dismiss", html: icon("x", 14) });
    x.addEventListener("click", () => close(true));
    el.append(x);
    const arm = () => {
        started = Date.now();
        timer = window.setTimeout(() => close(true), left);
    };
    const pause = () => {
        clearTimeout(timer);
        left = Math.max(1500, left - (Date.now() - started));
    };
    el.addEventListener("pointerenter", pause);
    el.addEventListener("pointerleave", arm);
    el.addEventListener("focusin", pause);
    el.addEventListener("focusout", (e) => !el.contains(e.relatedTarget) && arm());
    closers.set(el, close);
    box.append(el);
    // max 3 stacked: the oldest goes (and expires)
    while (box.children.length > 3)
        closers.get(box.firstElementChild)?.(true);
    arm();
    return close;
}
let openMenuEl = null;
export function closeMenu(restore = true) {
    if (!openMenuEl)
        return;
    const back = openMenuEl._back;
    openMenuEl.remove();
    openMenuEl = null;
    if (restore)
        back?.focus();
}
export function openMenu(items, x, y, label) {
    closeMenu(false);
    const back = document.activeElement;
    const menu = h("div", { class: "menu", role: "menu", "aria-label": label });
    for (const it of items) {
        if ("sep" in it) {
            menu.append(h("div", { class: "menu-sep", role: "separator" }));
            continue;
        }
        const b = h("button", { class: `menu-item${it.danger ? " danger" : ""}`, role: "menuitem", type: "button", tabindex: -1 }, h("span", { class: "menu-ic", html: it.icon ? icon(it.icon, 16) : "" }), h("span", { class: "menu-label", text: it.label }), it.kbd ? h("span", { class: "kbd", text: it.kbd }) : null);
        setDisabled(b, it.disabled ?? null);
        b.addEventListener("click", () => {
            if (isDisabled(b))
                return;
            closeMenu();
            it.run?.();
        });
        menu.append(b);
    }
    menu._back = back;
    document.body.append(menu);
    openMenuEl = menu;
    const r = menu.getBoundingClientRect();
    menu.style.left = `${Math.max(4, Math.min(x, innerWidth - r.width - 4))}px`;
    menu.style.top = `${Math.max(4, y + r.height > innerHeight - 4 ? y - r.height : y)}px`;
    const list = () => [...menu.querySelectorAll(".menu-item")];
    list()[0]?.focus();
    menu.addEventListener("keydown", (e) => {
        const all = list();
        const i = all.indexOf(document.activeElement);
        const go = (n) => all[(n + all.length) % all.length]?.focus();
        if (e.key === "ArrowDown")
            go(i + 1);
        else if (e.key === "ArrowUp")
            go(i - 1);
        else if (e.key === "Home")
            go(0);
        else if (e.key === "End")
            go(all.length - 1);
        else if (e.key === "Escape")
            closeMenu();
        else if (e.key === "Tab")
            closeMenu();
        else
            return;
        e.preventDefault();
        e.stopPropagation();
    });
}
export function initMenus() {
    document.addEventListener("pointerdown", (e) => openMenuEl && !openMenuEl.contains(e.target) && closeMenu(false), true);
    window.addEventListener("blur", () => closeMenu(false));
    window.addEventListener("resize", () => closeMenu(false));
}

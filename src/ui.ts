// Small shared widgets: tooltip, toasts, context menu, live-region announcer.
import { icon, type IconName } from "./icons";

export const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;

export function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  props: Record<string, string | boolean | number | undefined> = {},
  ...children: (Node | string | null | undefined)[]
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (v === undefined || v === false) continue;
    if (k === "class") el.className = String(v);
    else if (k === "text") el.textContent = String(v);
    else if (k === "html") el.innerHTML = String(v); // only ever our own icon markup
    else el.setAttribute(k, v === true ? "" : String(v));
  }
  for (const c of children) if (c != null) el.append(c);
  return el;
}

/** Mark a control unavailable without removing it from the tab order, so its reason stays readable. */
export function setDisabled(el: HTMLElement, reason: string | null) {
  if (reason) {
    el.setAttribute("aria-disabled", "true");
    el.dataset.reason = reason;
    el.setAttribute("aria-description", reason);
  } else {
    el.removeAttribute("aria-disabled");
    delete el.dataset.reason;
    el.removeAttribute("aria-description");
  }
}

export const isDisabled = (el: Element) => el.getAttribute("aria-disabled") === "true";

// ---- tooltip (500 ms, hover and keyboard focus) -----------------------------------------------

let tipTimer = 0;
let tipFor: HTMLElement | null = null;

function tipText(el: HTMLElement): string {
  const base = el.dataset.tip ?? "";
  const reason = el.dataset.reason;
  return reason ? (base ? `${base} — ${reason}` : reason) : base;
}

function showTip(el: HTMLElement) {
  const tip = $("tooltip");
  const text = tipText(el);
  if (!text || !el.isConnected) return;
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

function armTip(el: HTMLElement) {
  if (tipFor === el) return;
  hideTip();
  tipFor = el;
  tipTimer = window.setTimeout(() => showTip(el), 500);
}

export function initTooltips() {
  const target = (e: Event) => (e.target as Element).closest?.<HTMLElement>("[data-tip],[data-reason]") ?? null;
  document.addEventListener("pointerover", (e) => {
    const el = target(e);
    if (el) armTip(el);
    else if (tipFor) hideTip();
  });
  document.addEventListener("focusin", (e) => {
    const el = target(e);
    if (el?.matches(":focus-visible")) armTip(el);
    else hideTip();
  });
  document.addEventListener("pointerdown", hideTip);
  document.addEventListener("keydown", hideTip);
  document.addEventListener("scroll", hideTip, true);
}

// ---- live region: finishes and failures only ------------------------------------------------

export function announce(text: string) {
  const live = $("live");
  live.textContent = "";
  setTimeout(() => (live.textContent = text), 60);
}

// ---- toasts ---------------------------------------------------------------------------------

export interface ToastOpts {
  text: string;
  tone?: "info" | "success" | "error";
  actions?: { label: string; run: () => void }[];
  /** ms; default 5 s, errors 10 s */
  timeout?: number;
  /** runs once when the toast goes away without an action (timeout, dismiss, pushed out) */
  onExpire?: () => void;
}

const TONE_ICON: Record<string, IconName> = { info: "info", success: "check-circle", error: "warning-circle" };
const closers = new WeakMap<Element, (expired: boolean) => void>();

export function toast(o: ToastOpts) {
  const box = $("toasts");
  const tone = o.tone ?? "info";
  let left = o.timeout ?? (tone === "error" ? 10000 : 5000);
  let started = Date.now();
  let timer = 0;
  let done = false;
  const el = h("div", { class: `toast tone-${tone}` });
  const close = (expired: boolean) => {
    if (done) return;
    done = true;
    clearTimeout(timer);
    el.remove();
    if (expired) o.onExpire?.();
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
  el.addEventListener("focusout", (e) => !el.contains(e.relatedTarget as Node) && arm());
  closers.set(el, close);
  box.append(el);
  // max 3 stacked: the oldest goes (and expires)
  while (box.children.length > 3) closers.get(box.firstElementChild!)?.(true);
  arm();
  return close;
}

// ---- context menu ---------------------------------------------------------------------------

export type MenuItem =
  | { sep: true }
  | { label: string; icon?: IconName; kbd?: string; run?: () => void; disabled?: string | null; danger?: boolean };

let openMenuEl: HTMLElement | null = null;

export function closeMenu(restore = true) {
  if (!openMenuEl) return;
  const back = (openMenuEl as HTMLElement & { _back?: HTMLElement | null })._back;
  openMenuEl.remove();
  openMenuEl = null;
  if (restore) back?.focus();
}

export function openMenu(items: MenuItem[], x: number, y: number, label: string) {
  closeMenu(false);
  const back = document.activeElement as HTMLElement | null;
  const menu = h("div", { class: "menu", role: "menu", "aria-label": label });
  for (const it of items) {
    if ("sep" in it) {
      menu.append(h("div", { class: "menu-sep", role: "separator" }));
      continue;
    }
    const b = h(
      "button",
      { class: `menu-item${it.danger ? " danger" : ""}`, role: "menuitem", type: "button", tabindex: -1 },
      h("span", { class: "menu-ic", html: it.icon ? icon(it.icon, 16) : "" }),
      h("span", { class: "menu-label", text: it.label }),
      it.kbd ? h("span", { class: "kbd", text: it.kbd }) : null,
    );
    setDisabled(b, it.disabled ?? null);
    b.addEventListener("click", () => {
      if (isDisabled(b)) return;
      closeMenu();
      it.run?.();
    });
    menu.append(b);
  }
  (menu as HTMLElement & { _back?: HTMLElement | null })._back = back;
  document.body.append(menu);
  openMenuEl = menu;
  const r = menu.getBoundingClientRect();
  menu.style.left = `${Math.max(4, Math.min(x, innerWidth - r.width - 4))}px`;
  menu.style.top = `${Math.max(4, y + r.height > innerHeight - 4 ? y - r.height : y)}px`;
  const list = () => [...menu.querySelectorAll<HTMLElement>(".menu-item")];
  list()[0]?.focus();
  menu.addEventListener("keydown", (e) => {
    const all = list();
    const i = all.indexOf(document.activeElement as HTMLElement);
    const go = (n: number) => all[(n + all.length) % all.length]?.focus();
    if (e.key === "ArrowDown") go(i + 1);
    else if (e.key === "ArrowUp") go(i - 1);
    else if (e.key === "Home") go(0);
    else if (e.key === "End") go(all.length - 1);
    else if (e.key === "Escape") closeMenu();
    else if (e.key === "Tab") closeMenu();
    else return;
    e.preventDefault();
    e.stopPropagation();
  });
}

export function initMenus() {
  document.addEventListener("pointerdown", (e) => openMenuEl && !openMenuEl.contains(e.target as Node) && closeMenu(false), true);
  window.addEventListener("blur", () => closeMenu(false));
  window.addEventListener("resize", () => closeMenu(false));
}

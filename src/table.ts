// Virtualized download grid (ui-design-plan §8): only the visible rows + 10 overscan exist in the DOM;
// row elements are pooled and moved with transform. Progress ticks update cells in place.
import { state, sub, notify, selectOnly, toggle, selectRange, type Row, type SortKey } from "./store";
import { icon, type IconName } from "./icons";
import { CATEGORY_ICON } from "./categories";
import { bytes, eta, speed } from "./format";
import type { Status } from "./types";
import { h } from "./ui";

export const STATUS: Record<Status, { label: string; icon: IconName }> = {
  active: { label: "Active", icon: "download-simple" },
  queued: { label: "Queued", icon: "dots-three" },
  paused: { label: "Paused", icon: "pause" },
  merging: { label: "Merging", icon: "git-merge" },
  done: { label: "Done", icon: "check-circle" },
  failed: { label: "Failed", icon: "warning-circle" },
};

const OVERSCAN = 10;
const COLS: { key: SortKey; label: string; cls: string }[] = [
  { key: "name", label: "Name", cls: "c-name" },
  { key: "size", label: "Size", cls: "c-size num" },
  { key: "progress", label: "Progress", cls: "c-prog" },
  { key: "speed", label: "Speed", cls: "c-speed num" },
  { key: "eta", label: "ETA", cls: "c-eta num" },
  { key: "status", label: "Status", cls: "c-status" },
];

interface Cache {
  id: number;
  i: number;
  name: string;
  cat: string;
  size: string;
  st: string;
  pct: number;
  known: boolean;
  speed: string;
  eta: string;
  sel: boolean;
  focus: boolean;
}

interface RowEl {
  el: HTMLElement;
  name: HTMLElement;
  cat: HTMLElement;
  size: HTMLElement;
  bar: HTMLElement;
  fill: HTMLElement;
  pct: HTMLElement;
  speed: HTMLElement;
  eta: HTMLElement;
  stIc: HTMLElement;
  stLabel: HTMLElement;
  c: Partial<Cache>;
}

export interface TableHooks {
  /** double-click / Enter: open the file when done, else show details */
  activate(row: Row): void;
  /** context menu for the selection at viewport coordinates */
  menu(x: number, y: number): void;
}

let grid: HTMLElement;
let body: HTMLElement;
let rowH = 32;
let headH = 30;
let viewH = 0;
const pool: RowEl[] = [];
let first = 0;
let last = 0;

function cell(cls: string, ...children: Node[]) {
  return h("div", { class: `cell ${cls}`, role: "gridcell" }, ...children);
}

function makeRow(): RowEl {
  const cat = h("span", { class: "cat-ic" });
  const name = h("span", { class: "name" });
  const size = h("span");
  const fill = h("div", { class: "fill" });
  const bar = h("div", { class: "bar", role: "progressbar", "aria-label": "Progress", "aria-valuemin": 0, "aria-valuemax": 100 }, fill);
  const pct = h("span", { class: "pct num" });
  const sp = h("span");
  const et = h("span");
  const stIc = h("span", { class: "st-ic" });
  const stLabel = h("span", { class: "st-label" });
  const el = h(
    "div",
    { class: "row", role: "row" },
    cell("c-name", cat, name),
    cell("c-size num muted", size),
    cell("c-prog", bar, pct),
    cell("c-speed num muted", sp),
    cell("c-eta num muted", et),
    cell("c-status", stIc, stLabel),
  );
  body.append(el);
  return { el, name, cat, size, bar, fill, pct, speed: sp, eta: et, stIc, stLabel, c: {} };
}

const instant: HTMLElement[] = [];

function fill(re: RowEl, r: Row, i: number) {
  const c = re.c;
  if (c.id !== r.id) {
    re.el.id = `r-${r.id}`;
    // a recycled element must not animate from the previous row's progress
    re.el.classList.add("instant");
    instant.push(re.el);
    re.c = { id: r.id };
    return fill(re, r, i);
  }
  if (c.i !== i) {
    c.i = i;
    re.el.style.transform = `translateY(${i * rowH}px)`;
    re.el.setAttribute("aria-rowindex", String(i + 2));
  }
  if (c.name !== r.name) re.name.textContent = c.name = r.name;
  if (c.cat !== r.cat) re.cat.innerHTML = icon(CATEGORY_ICON[(c.cat = r.cat) as keyof typeof CATEGORY_ICON]);
  const size = bytes(r.totalBytes);
  if (c.size !== size) re.size.textContent = c.size = size;
  const retry = r.live?.retry;
  const st = retry ? `Retrying (${retry.attempt}) in ${retry.inSecs}s` : STATUS[r.status].label;
  if (c.st !== st) {
    c.st = st;
    re.el.dataset.st = r.status;
    re.stIc.innerHTML = icon(retry ? "arrow-clockwise" : STATUS[r.status].icon);
    re.stLabel.textContent = st;
  }
  if (c.pct !== r.pct || c.known !== r.pctKnown) {
    c.pct = r.pct;
    c.known = r.pctKnown;
    re.fill.style.transform = `scaleX(${r.pct / 100})`;
    re.bar.classList.toggle("indet", !r.pctKnown);
    const text = r.pctKnown ? `${Math.floor(r.pct)}%` : "";
    re.pct.textContent = text;
    if (r.pctKnown) {
      re.bar.setAttribute("aria-valuenow", String(Math.floor(r.pct)));
      re.bar.setAttribute("aria-valuetext", text);
    } else {
      re.bar.removeAttribute("aria-valuenow");
      re.bar.setAttribute("aria-valuetext", "Connecting");
    }
  }
  const running = r.status === "active";
  const sp = running ? speed(r.bps) : "—";
  if (c.speed !== sp) re.speed.textContent = c.speed = sp;
  const et = running ? eta(r.etaSec) : "—";
  if (c.eta !== et) re.eta.textContent = c.eta = et;
  const sel = state.sel.has(r.id);
  if (c.sel !== sel) re.el.setAttribute("aria-selected", String((c.sel = sel)));
  const focus = state.focus === r.id;
  if (c.focus !== focus) re.el.classList.toggle("focused", (c.focus = focus));
}

let frame = 0;
function schedule() {
  frame ||= requestAnimationFrame(() => {
    frame = 0;
    render();
  });
}

export function render() {
  const view = state.view;
  const n = view.length;
  grid.setAttribute("aria-rowcount", String(n + 1));
  body.style.height = `${n * rowH}px`;
  const top = grid.scrollTop;
  first = Math.max(0, Math.floor(top / rowH) - OVERSCAN);
  last = Math.min(n, Math.ceil((top + viewH) / rowH) + OVERSCAN);
  const need = last - first;
  while (pool.length < need) pool.push(makeRow());
  for (let k = 0; k < pool.length; k++) {
    const re = pool[k];
    if (k < need) {
      re.el.hidden = false;
      fill(re, view[first + k], first + k);
    } else if (!re.el.hidden) {
      re.el.hidden = true;
      re.el.removeAttribute("id");
      re.c = {};
    }
  }
  const f = state.focus;
  const fi = f == null ? -1 : indexOf(f);
  if (fi >= first && fi < last) grid.setAttribute("aria-activedescendant", `r-${f}`);
  else grid.removeAttribute("aria-activedescendant");
  if (instant.length) {
    const els = instant.splice(0);
    requestAnimationFrame(() => els.forEach((e) => e.classList.remove("instant")));
  }
}

function indexOf(id: number): number {
  // fast path: the focused row is usually rendered
  for (let i = first; i < last; i++) if (state.view[i]?.id === id) return i;
  return state.view.findIndex((r) => r.id === id);
}

export function scrollToIndex(i: number) {
  const y = i * rowH;
  if (y < grid.scrollTop) grid.scrollTop = y;
  else if (y + rowH > grid.scrollTop + viewH) grid.scrollTop = y + rowH - viewH;
}

export function scrollToRow(id: number) {
  const i = state.view.findIndex((r) => r.id === id);
  if (i >= 0) scrollToIndex(i);
}

/** Viewport point for a keyboard-opened context menu: under the focused row. */
function focusPoint(): [number, number] {
  const el = state.focus != null ? document.getElementById(`r-${state.focus}`) : null;
  const r = (el ?? grid).getBoundingClientRect();
  return [r.left + 40, Math.min(r.bottom, innerHeight - 8)];
}

function updateSortHeaders() {
  grid.querySelectorAll<HTMLElement>("[role=columnheader]").forEach((th) => {
    const key = th.dataset.key as SortKey;
    const s = state.sort?.key === key ? state.sort.dir : 0;
    th.setAttribute("aria-sort", s === 1 ? "ascending" : s === -1 ? "descending" : "none");
    th.querySelector(".sort-ic")!.innerHTML = s ? icon(s === 1 ? "caret-up" : "caret-down", 12) : "";
  });
}

export function initTable(el: HTMLElement, hooks: TableHooks) {
  grid = el;
  body = grid.querySelector<HTMLElement>(".grid-body")!;
  const headRow = grid.querySelector<HTMLElement>(".grid-head .row")!;
  const css = getComputedStyle(document.documentElement);
  rowH = parseFloat(css.getPropertyValue("--row-h")) || 32;

  for (const col of COLS) {
    const btn = h("button", { class: "sort", type: "button" }, h("span", { text: col.label }), h("span", { class: "sort-ic" }));
    btn.addEventListener("click", () => {
      const s = state.sort;
      // asc -> desc -> back to newest first
      state.sort = s?.key !== col.key ? { key: col.key, dir: 1 } : s.dir === 1 ? { key: col.key, dir: -1 } : null;
      updateSortHeaders();
      notify("view");
    });
    headRow.append(h("div", { class: `cell th ${col.cls}`, role: "columnheader", "data-key": col.key }, btn));
  }
  updateSortHeaders();

  new ResizeObserver(() => {
    headH = grid.querySelector<HTMLElement>(".grid-head")!.offsetHeight;
    viewH = grid.clientHeight - headH;
    schedule();
  }).observe(grid);
  grid.addEventListener("scroll", schedule, { passive: true });

  const rowOf = (e: Event): Row | null => {
    const id = (e.target as Element).closest<HTMLElement>(".row[id]")?.id.slice(2);
    return id ? state.rows.get(Number(id)) ?? null : null;
  };
  body.addEventListener("click", (e) => {
    const r = rowOf(e);
    if (!r) return;
    if (e.shiftKey) selectRange(r.id, e.ctrlKey || e.metaKey);
    else if (e.ctrlKey || e.metaKey) toggle(r.id);
    else selectOnly(r.id);
    grid.focus({ preventScroll: true });
  });
  body.addEventListener("dblclick", (e) => {
    const r = rowOf(e);
    if (r) hooks.activate(r);
  });
  body.addEventListener("contextmenu", (e) => {
    e.preventDefault();
    const r = rowOf(e);
    if (!r) return;
    if (!state.sel.has(r.id)) selectOnly(r.id);
    grid.focus({ preventScroll: true });
    hooks.menu(e.clientX, e.clientY);
  });

  grid.addEventListener("focus", () => {
    if (state.focus == null && state.view.length) {
      state.focus = state.view[0].id;
      notify("selection");
    }
  });

  grid.addEventListener("keydown", (e) => {
    if (e.target !== grid) return; // header buttons keep their own keys
    const n = state.view.length;
    if (!n) return;
    const cur = state.focus == null ? -1 : indexOf(state.focus);
    const page = Math.max(1, Math.floor(viewH / rowH) - 1);
    let to: number | null = null;
    switch (e.key) {
      case "ArrowDown":
        to = cur + 1;
        break;
      case "ArrowUp":
        to = cur < 0 ? 0 : cur - 1;
        break;
      case "PageDown":
        to = cur + page;
        break;
      case "PageUp":
        to = cur - page;
        break;
      case "Home":
        to = 0;
        break;
      case "End":
        to = n - 1;
        break;
      case " ":
        if (!e.ctrlKey || state.focus == null) return; // plain Space = pause / resume (main.ts)
        toggle(state.focus);
        e.preventDefault();
        return;
      case "ContextMenu":
        hooks.menu(...focusPoint());
        e.preventDefault();
        return;
      case "F10":
        if (!e.shiftKey) return;
        hooks.menu(...focusPoint());
        e.preventDefault();
        return;
      default:
        return;
    }
    e.preventDefault();
    to = Math.max(0, Math.min(n - 1, to));
    const id = state.view[to].id;
    if (e.shiftKey) selectRange(id, e.ctrlKey);
    else if (e.ctrlKey) {
      state.focus = id; // move focus without changing the selection (Ctrl+Space toggles)
      notify("selection");
    } else selectOnly(id);
    scrollToIndex(to);
  });

  sub("view", render);
  sub("tick", render);
  sub("selection", render);
}

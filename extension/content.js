// IDM-style "Download with SDL" panel on every loaded <video> / <audio controls>.
// The panel lives in a closed shadow root so page CSS/JS can't restyle or click it.
const MIN_W = 200;
const MIN_H = 120;
const IDLE_MS = 4000;
// Sites the app resolves itself: always send the page URL, never the (temporary) media URL.
const RESOLVED = /(^|\.)(youtube\.com|youtu\.be|youtube-nocookie\.com|vimeo\.com|dailymotion\.com|twitch\.tv|facebook\.com|fb\.watch|twitter\.com|x\.com|instagram\.com|tiktok\.com|reddit\.com)$/i;
const FILE_EXT = /\.(mp4|webm|m4a|mp3|mkv|mov|ogg|ogv|opus|aac|wav)$/i;

const ICON = {
  down: '<path d="M12 3v12m0 0l-5-5m5 5l5-5M5 20h14"/>',
  ok: '<path d="M5 12.5l4.5 4.5L19 7.5"/>',
  err: '<path d="M6 6l12 12M18 6L6 18"/>',
};
const svg = (k) => `<svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">${ICON[k]}</svg>`;

const CSS = `
:host { all: initial; }
* { box-sizing: border-box; }
.wrap { font: 13px/1.4 Inter, system-ui, "Segoe UI", sans-serif; color: #F8FAFC; display: flex; flex-direction: column; align-items: flex-end; gap: 6px; }
.bar { display: flex; align-items: center; background: #1B2336; border: 1px solid rgba(255,255,255,.16); border-radius: 8px; box-shadow: 0 4px 14px rgba(0,0,0,.45); overflow: hidden; }
button { font: inherit; color: inherit; background: none; border: 0; cursor: pointer; display: flex; align-items: center; gap: 6px; height: 30px; padding: 0 10px; }
button:hover { background: rgba(255,255,255,.08); }
button:focus-visible { outline: 2px solid #2DD4BF; outline-offset: -2px; }
.main svg { color: #2DD4BF; }
.lbl { white-space: nowrap; }
.x { padding: 0 8px; border-left: 1px solid rgba(255,255,255,.12); color: #94A3B8; }
.min .lbl, .min .x { display: none; }
.min .main { padding: 0 8px; }
.menu { min-width: 260px; max-width: 360px; max-height: 280px; overflow: auto; background: #1B2336; border: 1px solid rgba(255,255,255,.16); border-radius: 8px; box-shadow: 0 8px 24px rgba(0,0,0,.5); padding: 4px; }
.menu[hidden], .toast[hidden] { display: none; }
.menu button { width: 100%; height: auto; min-height: 30px; padding: 6px 10px; border-radius: 6px; justify-content: space-between; text-align: left; }
.menu .n { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.menu .s { color: #94A3B8; flex: none; }
.menu .head { color: #94A3B8; font-size: 12px; padding: 6px 10px 2px; }
.menu hr { border: 0; border-top: 1px solid rgba(255,255,255,.12); margin: 4px 0; }
.toast { background: #1B2336; border: 1px solid rgba(255,255,255,.16); border-radius: 8px; padding: 5px 10px; display: flex; align-items: center; gap: 6px; }
.toast.ok svg { color: #2DD4BF; }
.toast.err svg { color: #FCA5A5; }
`;

const entries = new Map(); // video -> entry
const tracked = new WeakSet();
let hiddenSites = [];
let enabled = true; // master switch from the popup

const refHost = () => {
  try {
    return new URL(document.referrer).hostname;
  } catch {
    return "";
  }
};
// "Site" = the page the user sees: the frame's own host, or the embedding page for iframes.
const site = () => (window === top ? location.hostname : refHost() || location.hostname);
const siteHidden = () => hiddenSites.includes(location.hostname) || hiddenSites.includes(site());

const fmt = (n) => (n ? (n >= 1e9 ? (n / 1e9).toFixed(1) + " GB" : n >= 1e6 ? (n / 1e6).toFixed(1) + " MB" : Math.ceil(n / 1e3) + " KB") : "");

function eligible(v) {
  if (!v.isConnected || v.readyState < 1) return false;
  const audio = v.tagName === "AUDIO";
  if (audio && !v.hasAttribute("controls")) return false;
  const r = v.getBoundingClientRect();
  if (r.width < MIN_W || r.height < (audio ? 36 : MIN_H)) return false;
  const cs = getComputedStyle(v);
  if (cs.display === "none" || cs.visibility === "hidden" || +cs.opacity === 0) return false;
  if (v.muted && (v.autoplay || v.loop) && v.duration < 10) return false; // muted autoplay preview
  return true;
}

function primary(v) {
  const src = v.currentSrc;
  const page = /^https?:/i.test(location.href) ? location.href : ""; // "" -> background uses the tab URL
  if (src && /^https?:/i.test(src) && !RESOLVED.test(location.hostname)) {
    let path = "";
    try {
      path = new URL(src).pathname;
    } catch {}
    return FILE_EXT.test(path) ? { url: src, kind: "file" } : { url: src };
  }
  return { url: page }; // blob:/MSE and resolver sites: the app's Add dialog shows the qualities
}

function ensure(v) {
  let e = entries.get(v);
  if (e) return e;
  const host = document.createElement("div");
  host.style.cssText = "all:initial;position:fixed;z-index:2147483647;display:none;";
  const root = host.attachShadow({ mode: "closed" });
  root.innerHTML = `<style>${CSS}</style><div class="wrap">
    <div class="bar">
      <button class="main" type="button" aria-haspopup="menu" aria-expanded="false" aria-label="Download with SDL">${svg("down")}<span class="lbl">Download with SDL</span></button>
      <button class="x" type="button" aria-label="Hide SDL button for this video">${svg("err")}</button>
    </div>
    <div class="menu" role="menu" aria-label="SDL" hidden></div>
    <div class="toast" role="status" aria-live="polite" hidden></div></div>`;
  const q = (s) => root.querySelector(s);
  e = { v, host, wrap: q(".wrap"), main: q(".main"), menu: q(".menu"), toast: q(".toast"), inView: false, hover: false, open: false, last: Date.now(), dismissedAt: null };
  entries.set(v, e);

  e.wrap.addEventListener("pointerenter", () => ((e.hover = true), wake(e)));
  e.wrap.addEventListener("pointerleave", () => ((e.hover = false), (e.last = Date.now())));
  e.wrap.addEventListener("focusin", () => wake(e));
  e.wrap.addEventListener("keydown", (ev) => keys(e, ev));
  e.main.addEventListener("click", (ev) => ev.isTrusted && toggle(e));
  q(".x").addEventListener("click", (ev) => {
    if (!ev.isTrusted) return;
    e.dismissedAt = location.href; // YouTube reuses one <video>; a new page shows the panel again
    update(e);
  });

  new IntersectionObserver(
    (list) => {
      e.inView = list[list.length - 1].intersectionRatio >= 0.25;
      update(e);
    },
    { threshold: [0, 0.25, 0.5] },
  ).observe(v);
  new ResizeObserver(() => update(e)).observe(v);
  return e;
}

const wake = (e) => {
  e.last = Date.now();
  e.wrap.classList.remove("min");
};

function update(e) {
  const v = e.v;
  const fs = document.fullscreenElement;
  let ok = enabled && e.inView && e.dismissedAt !== location.href && !siteHidden() && eligible(v);
  if (fs && (fs === v || !fs.contains(v))) ok = false; // native fullscreen video can't host overlays
  if (!ok) {
    e.host.style.display = "none";
    close(e);
    return;
  }
  const parent = fs || document.documentElement;
  if (e.host.parentNode !== parent) parent.appendChild(e.host);
  const r = v.getBoundingClientRect();
  const right = Math.min(r.right, innerWidth);
  e.host.style.top = `${Math.max(r.top, 0) + 10}px`;
  e.host.style.right = `${document.documentElement.clientWidth - right + 10}px`;
  e.host.style.display = "block";
}

const updateAll = () => entries.forEach(update);
let queued = false;
const soon = () => {
  if (queued) return;
  queued = true;
  requestAnimationFrame(() => ((queued = false), updateAll()));
};

// ---- menu ------------------------------------------------------------------------------
function close(e) {
  if (!e.open) return;
  e.open = false;
  e.menu.hidden = true;
  e.main.setAttribute("aria-expanded", "false");
}

async function toggle(e) {
  if (e.open) return close(e);
  e.open = true;
  wake(e);
  e.main.setAttribute("aria-expanded", "true");
  const res = await chrome.runtime.sendMessage({ type: "list" }).catch(() => null);
  const items = res?.items ?? [];

  const mk = (label, size, fn, aria) => {
    const b = document.createElement("button");
    b.type = "button";
    b.setAttribute("role", "menuitem");
    b.setAttribute("aria-label", aria || label);
    const n = document.createElement("span");
    n.className = "n";
    n.textContent = label;
    b.append(n);
    if (size) {
      const s = document.createElement("span");
      s.className = "s";
      s.textContent = size;
      b.append(s);
    }
    b.addEventListener("click", (ev) => ev.isTrusted && fn());
    return b;
  };
  const nodes = [mk("Download this video", "", () => post(e, primary(e.v)), "Download this video with SDL")];
  if (items.length) {
    const h = document.createElement("div");
    h.className = "head";
    h.textContent = "Detected media";
    nodes.push(h);
    for (const it of items) {
      nodes.push(mk(it.name, fmt(it.size), () => post(e, { url: it.url, kind: it.kind, filename: it.name, filesize: it.size }), `Download ${it.name} with SDL`));
    }
  }
  nodes.push(document.createElement("hr"), mk("Don't show on this site", "", () => hideSite(e)));
  e.menu.replaceChildren(...nodes);
  e.menu.hidden = !e.open;
  nodes.find((n) => n.tagName === "BUTTON").focus();
}

async function post(e, item) {
  close(e);
  const res = await chrome.runtime.sendMessage({ type: "send", ...item }).catch(() => null);
  const ok = !!res?.ok;
  e.toast.className = `toast ${ok ? "ok" : "err"}`;
  e.toast.innerHTML = svg(ok ? "ok" : "err");
  const t = document.createElement("span");
  t.textContent = ok ? "Sent to SDL" : res?.error || "SDL is not running";
  e.toast.append(t);
  e.toast.hidden = false;
  setTimeout(() => (e.toast.hidden = true), 2500);
}

async function hideSite(e) {
  close(e);
  const s = site();
  if (!hiddenSites.includes(s)) await chrome.storage.local.set({ hiddenSites: [...hiddenSites, s] });
}

function keys(e, ev) {
  if (ev.key === "Escape" && e.open) {
    close(e);
    e.main.focus();
  } else if ((ev.key === "ArrowDown" || ev.key === "ArrowUp") && e.open) {
    const items = [...e.menu.querySelectorAll("button")];
    const i = items.indexOf(e.menu.getRootNode().activeElement);
    items[(i + (ev.key === "ArrowDown" ? 1 : -1) + items.length) % items.length]?.focus();
    ev.preventDefault();
  }
}

// ---- discovery -------------------------------------------------------------------------
function track(v) {
  if (tracked.has(v)) return;
  tracked.add(v);
  const refresh = () => {
    if (eligible(v)) ensure(v);
    const e = entries.get(v);
    if (e) update(e);
  };
  for (const ev of ["loadedmetadata", "durationchange", "emptied", "resize"]) v.addEventListener(ev, refresh);
  refresh(); // already loaded
}

const scan = () => document.querySelectorAll("video, audio[controls]").forEach(track);
let scanQueued = false;
const scanSoon = () => {
  if (scanQueued) return;
  scanQueued = true;
  setTimeout(() => ((scanQueued = false), scan(), updateAll()), 300);
};

scan();
new MutationObserver(scanSoon).observe(document.documentElement, { childList: true, subtree: true, attributes: true, attributeFilter: ["src", "controls", "style", "class"] });

// SPA navigations: YouTube event, history events, and a URL poll for pushState (invisible from this world)
document.addEventListener("yt-navigate-finish", scanSoon);
addEventListener("popstate", scanSoon);
addEventListener("hashchange", scanSoon);
let href = location.href;
setInterval(() => {
  if (href !== location.href) ((href = location.href), scanSoon());
  const now = Date.now();
  entries.forEach((e) => {
    if (e.host.style.display !== "none" && !e.open && !e.hover && now - e.last > IDLE_MS) e.wrap.classList.add("min");
  });
  if (entries.size) updateAll(); // follows layout shifts that fire no event
}, 500);

addEventListener("scroll", soon, { capture: true, passive: true });
addEventListener("resize", soon, { passive: true });
document.addEventListener("fullscreenchange", updateAll);
// mouse moving over a video expands its panel
addEventListener(
  "pointermove",
  (ev) => {
    entries.forEach((e) => {
      if (e.host.style.display === "none") return;
      const r = e.v.getBoundingClientRect();
      if (ev.clientX >= r.left && ev.clientX <= r.right && ev.clientY >= r.top && ev.clientY <= r.bottom) wake(e);
    });
  },
  { capture: true, passive: true },
);

// "Don't show on this site" persists in chrome.storage and applies live
chrome.storage.local.get(["hiddenSites", "enabled"]).then((s) => ((hiddenSites = s.hiddenSites ?? []), (enabled = s.enabled ?? true), updateAll()));
chrome.storage.onChanged.addListener((c, area) => {
  if (area !== "local") return;
  if (c.hiddenSites) hiddenSites = c.hiddenSites.newValue ?? [];
  if (c.enabled) enabled = c.enabled.newValue ?? true;
  if (c.hiddenSites || c.enabled) updateAll();
});

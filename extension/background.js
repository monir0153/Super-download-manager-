// Relay URLs to the desktop app (content scripts can't reach 127.0.0.1 themselves).
// Entry points: the on-video "Download with SDL" panel (content.js), the toolbar popup,
// the "Download with SDL" context menu, and intercepted browser downloads
// (with cookies/referrer so hosts like gofile work). Also sniffs media responses per tab.
const BRIDGE = "http://127.0.0.1:17654/add";
const NETWORK_URL = /^(https?|ftp|sftp):\/\//i;

async function send(payload) {
  try {
    const res = await fetch(BRIDGE, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(payload),
    });
    return res.ok ? { ok: true } : { ok: false, error: `SDL rejected the link (HTTP ${res.status})` };
  } catch {
    return { ok: false, error: "SDL is not running" };
  }
}

// What the browser would send, so the app's request is accepted the same way.
async function browserHeaders(url, referrer) {
  const cookies = await chrome.cookies.getAll({ url }).catch(() => []);
  let cookie = cookies.map((c) => `${c.name}=${c.value}`).join("; ");
  if (cookie.length > 15000) cookie = ""; // the bridge rejects headers over 16 KB
  return {
    referrer: referrer || undefined,
    userAgent: navigator.userAgent,
    cookie: cookie || undefined,
  };
}

// ---- messages from content.js / popup.js -------------------------------------------------
// send: {url?, kind?, filename?, filesize?, tabId?}  url empty -> the tab's page URL
// list: {tabId?}  -> sniffed media of that tab
chrome.runtime.onMessage.addListener((msg, sender, reply) => {
  (async () => {
    if (!(await extEnabled())) return msg.type === "list" ? { items: [] } : { ok: false, error: "SDL Connector is off" };
    const tab = sender.tab ?? (msg.tabId != null ? await chrome.tabs.get(msg.tabId).catch(() => null) : null);
    if (msg.type === "list") return { items: tab ? await listMedia(tab.id) : [] };
    if (msg.type === "send") {
      const url = msg.url || tab?.url;
      if (!url || !NETWORK_URL.test(url)) return { ok: false, error: "Nothing to send for this page" };
      return send({
        url,
        kind: msg.kind === "file" ? "file" : undefined, // only a direct file may skip yt-dlp
        filename: typeof msg.filename === "string" ? msg.filename : undefined,
        filesize: Number.isFinite(msg.filesize) && msg.filesize > 0 ? msg.filesize : undefined,
        ...(await browserHeaders(url, tab?.url)),
      });
    }
  })().then(reply);
  return true;
});

// ---- context menu on links and media ------------------------------------------------------
chrome.runtime.onInstalled.addListener(async () => {
  const visible = await extEnabled();
  chrome.contextMenus.removeAll(() =>
    chrome.contextMenus.create({
      id: "sdl",
      title: "Download with SDL",
      contexts: ["link", "video", "audio", "image"],
      visible,
    }),
  );
});

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  const url = info.linkUrl || info.srcUrl;
  if (!url || !NETWORK_URL.test(url) || !(await extEnabled())) return;
  send({ url, ...(await browserHeaders(url, info.pageUrl || tab?.url)) });
});

// ---- media sniffing -----------------------------------------------------------------------
const MEDIA_TYPE = /^(video|audio)\/|mpegurl|dash\+xml/i;
const MEDIA_EXT = /\.(mp4|webm|m4a|mp3|m3u8|mpd|mkv|mov)$/i;
const MANIFEST = /mpegurl|dash\+xml|\.(m3u8|mpd)$/i;
const MAX_ITEMS = 30;
const MIN_SIZE = 64 * 1024; // smaller non-manifest hits are segments / tracking clips

// Service workers sleep, so the list lives in storage.session; writes are serialised.
let chain = Promise.resolve();
const queue = (fn) => new Promise((res) => (chain = chain.then(fn).then(res, () => res())));
const key = (tabId) => `m${tabId}`;
const load = async (tabId) => (await chrome.storage.session.get(key(tabId)))[key(tabId)] ?? [];
const listMedia = (tabId) => {
  let out = [];
  return queue(async () => (out = await load(tabId))).then(() => out);
};

function header(headers, name) {
  return headers?.find((h) => h.name.toLowerCase() === name)?.value;
}

function describe(d) {
  if (d.tabId < 0 || d.statusCode >= 400 || d.statusCode === 204) return null;
  const u = new URL(d.url);
  if (!/^https?:$/.test(u.protocol)) return null;
  if (u.hostname.endsWith("googlevideo.com") || u.pathname.includes("/videoplayback")) return null; // YouTube goes by page URL
  if (/\.(m4s|ts)$/i.test(u.pathname)) return null;
  const type = (header(d.responseHeaders, "content-type") || "").split(";")[0].trim().toLowerCase();
  const byExt = MEDIA_EXT.test(u.pathname);
  if (!MEDIA_TYPE.test(type) && !byExt) return null;
  if (type === "video/mp2t") return null;
  const total = /\/(\d+)\s*$/.exec(header(d.responseHeaders, "content-range") || "")?.[1];
  const size = Number(total ?? header(d.responseHeaders, "content-length")) || 0;
  const manifest = MANIFEST.test(type) || MANIFEST.test(u.pathname);
  if (!manifest && size && size < MIN_SIZE) return null;
  let name = u.pathname.split("/").pop() || "media";
  try {
    name = decodeURIComponent(name);
  } catch {}
  return { url: d.url, type, size, name, kind: manifest ? undefined : "file" };
}

chrome.webRequest.onResponseStarted.addListener(
  (d) => {
    let item;
    try {
      item = describe(d);
    } catch {
      return;
    }
    if (!item) return;
    queue(async () => {
      if (!(await extEnabled())) return;
      const list = await load(d.tabId);
      const i = list.findIndex((x) => x.url === item.url);
      if (i >= 0) {
        if (item.size > list[i].size) list[i].size = item.size;
      } else {
        list.push(item);
        if (list.length > MAX_ITEMS) list.shift();
      }
      await chrome.storage.session.set({ [key(d.tabId)]: list });
      await badge(d.tabId, list.length);
    });
  },
  { urls: ["<all_urls>"], types: ["media", "xmlhttprequest", "other"] },
  ["responseHeaders"],
);

// New top-level navigation: forget that tab's media.
chrome.webRequest.onBeforeRequest.addListener(
  (d) => {
    if (d.tabId < 0) return;
    queue(async () => {
      await chrome.storage.session.remove(key(d.tabId));
      await badge(d.tabId, 0);
    });
  },
  { urls: ["<all_urls>"], types: ["main_frame"] },
);

chrome.tabs.onRemoved.addListener((tabId) => queue(() => chrome.storage.session.remove(key(tabId))));

// ---- toolbar badge: media count per tab, "OFF" when the extension or download catching is off --
// `enabled` = master switch for the whole extension; `intercept` = catch browser downloads;
// `pausedSites` = hostnames (and their subdomains) whose browser downloads stay with the browser.
async function extEnabled() {
  const { enabled = true } = await chrome.storage.local.get("enabled");
  return enabled;
}

async function interceptEnabled() {
  const { enabled = true, intercept = true } = await chrome.storage.local.get(["enabled", "intercept"]);
  return enabled && intercept;
}

const hostOf = (u) => {
  try {
    return new URL(u).hostname;
  } catch {
    return "";
  }
};

async function sitePaused(...urls) {
  const { pausedSites = [] } = await chrome.storage.local.get("pausedSites");
  return urls.map(hostOf).some((h) => h && pausedSites.some((p) => h === p || h.endsWith(`.${p}`)));
}

async function badge(tabId, count) {
  if (!(await extEnabled())) count = 0;
  const on = await interceptEnabled();
  try {
    await chrome.action.setBadgeText({ tabId, text: count ? String(count) : on ? "" : "OFF" });
    await chrome.action.setBadgeBackgroundColor({ tabId, color: count ? "#2DD4BF" : "#6b7280" });
    await chrome.action.setBadgeTextColor?.({ tabId, color: count ? "#0F172A" : "#FFFFFF" });
  } catch {} // tab already closed
}

async function showState() {
  const on = await interceptEnabled();
  chrome.action.setBadgeText({ text: on ? "" : "OFF" });
  chrome.action.setBadgeBackgroundColor({ color: "#6b7280" });
  chrome.contextMenus.update("sdl", { visible: await extEnabled() }).catch(() => {}); // menu may not exist yet
  for (const t of await chrome.tabs.query({})) badge(t.id, (await load(t.id)).length);
}

chrome.storage.onChanged.addListener((changes, area) => {
  if (area === "local" && (changes.intercept || changes.enabled)) showState();
});
chrome.runtime.onStartup.addListener(showState);
chrome.runtime.onInstalled.addListener(showState);

// ---- browser download interception (toggle lives in the popup) ----------------------------
chrome.downloads.onCreated.addListener(async (item) => {
  const url = item.finalUrl || item.url;
  if (!NETWORK_URL.test(url) || item.byExtensionId || !(await interceptEnabled())) return;
  // paused for the site the user is on (referrer) or that serves the file
  if (await sitePaused(item.referrer, url, item.url)) return;

  // hold Chrome's copy while asking the app; small files may already be finished
  try {
    await chrome.downloads.pause(item.id);
  } catch {
    return;
  }
  const filename = item.filename ? item.filename.split(/[\\/]/).pop() : undefined;
  const res = await send({
    url,
    kind: "file",
    filename,
    filesize: item.totalBytes > 0 ? item.totalBytes : undefined,
    ...(await browserHeaders(url, item.referrer)),
  });
  if (res.ok) {
    await chrome.downloads.cancel(item.id).catch(() => {});
    await chrome.downloads.erase({ id: item.id }).catch(() => {});
  } else {
    // app not running: let Chrome finish the download as usual
    await chrome.downloads.resume(item.id).catch(() => {});
  }
});

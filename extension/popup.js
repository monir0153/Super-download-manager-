const $ = (id) => document.getElementById(id);
const fmt = (n) => (n ? (n >= 1e9 ? (n / 1e9).toFixed(1) + " GB" : n >= 1e6 ? (n / 1e6).toFixed(1) + " MB" : Math.ceil(n / 1e3) + " KB") : "");

let tabId;

function say(text, cls = "") {
  $("status").textContent = text;
  $("status").className = cls;
}

async function post(item) {
  const res = await chrome.runtime.sendMessage({ type: "send", tabId, ...item });
  res?.ok ? say("Sent to SDM", "ok") : say(res?.error || "SDM is not running", "err");
}

async function render() {
  const { items = [] } = (await chrome.runtime.sendMessage({ type: "list", tabId })) ?? {};
  const ul = $("media");
  ul.replaceChildren(
    ...items.map((it) => {
      const li = document.createElement("li");
      const b = document.createElement("button");
      b.type = "button";
      b.setAttribute("aria-label", `Download ${it.name} with SDM`);
      const n = document.createElement("span");
      n.className = "n";
      n.textContent = it.name;
      n.title = it.url;
      const s = document.createElement("span");
      s.className = "s";
      s.textContent = fmt(it.size);
      b.append(n, s);
      b.onclick = () => post({ url: it.url, kind: it.kind, filename: it.name, filesize: it.size });
      li.append(b);
      return li;
    }),
  );
  $("empty").hidden = items.length > 0;
}

(async () => {
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  tabId = tab?.id;
  const { enabled = true, intercept = true, pausedSites = [] } = await chrome.storage.local.get(["enabled", "intercept", "pausedSites"]);

  // master switch: everything except the header goes inert while the extension is off
  const power = (on) => {
    $("on").checked = on;
    $("onLbl").textContent = on ? "On" : "Off";
    $("main").inert = !on;
    $("main").classList.toggle("off", !on);
  };
  power(enabled);
  $("on").onchange = (e) => {
    power(e.target.checked);
    chrome.storage.local.set({ enabled: e.target.checked });
  };

  // per-site pause: unchecked = browser downloads on this site (and subdomains) stay with the browser
  const host = /^https?:/i.test(tab?.url ?? "") ? new URL(tab.url).hostname : "";
  const covers = (p) => host === p || host.endsWith(`.${p}`);
  const siteSync = () => ($("site").disabled = !host || !$("catch").checked);

  $("catch").checked = intercept;
  $("catch").onchange = (e) => {
    chrome.storage.local.set({ intercept: e.target.checked });
    siteSync();
  };

  $("siteLbl").textContent = host ? `Catch downloads on ${host}` : "Catch downloads on this site";
  $("site").checked = !pausedSites.some(covers);
  siteSync();
  $("site").onchange = async (e) => {
    const { pausedSites: cur = [] } = await chrome.storage.local.get("pausedSites");
    const rest = cur.filter((p) => !covers(p));
    await chrome.storage.local.set({ pausedSites: e.target.checked ? rest : [...rest, host] });
  };

  await render();
  chrome.storage.session.onChanged.addListener(render);
})();

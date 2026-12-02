const UNITS = ["B", "KB", "MB", "GB", "TB"];

/** 1024-based, like the engine: "5.7 GB", "88 MB", "2.4 MB", "512 B". */
export function bytes(n: number | null | undefined): string {
  if (n == null || !isFinite(n)) return "—";
  let v = n;
  let u = 0;
  while (v >= 1024 && u < UNITS.length - 1) {
    v /= 1024;
    u++;
  }
  if (u === 0) return `${Math.round(v)} B`;
  return `${v >= 100 ? Math.round(v) : v.toFixed(1)} ${UNITS[u]}`;
}

/** Video length: "4:07", "12:34", "1:02:05". */
export function duration(sec: number | null | undefined): string {
  if (sec == null || !isFinite(sec) || sec <= 0) return "";
  const s = Math.round(sec);
  const [hh, mm, ss] = [Math.floor(s / 3600), Math.floor(s / 60) % 60, s % 60];
  const pad = (n: number) => String(n).padStart(2, "0");
  return hh ? `${hh}:${pad(mm)}:${pad(ss)}` : `${mm}:${pad(ss)}`;
}

export function speed(bps: number): string {
  return bps > 0 ? `${bytes(bps)}/s` : "—";
}

const MULT: Record<string, number> = { "": 1, K: 1024, M: 1024 ** 2, G: 1024 ** 3, T: 1024 ** 4 };

/** "1.5 MB/s" (engine), "1.23MiB/s" / "~ 800KiB/s" (yt-dlp, aria2) -> bytes/s; 0 when unknown. */
export function parseSpeed(s: string | null | undefined): number {
  const m = /([\d.]+)\s*([KMGT]?)i?B\/s/i.exec(s ?? "");
  return m ? parseFloat(m[1]) * MULT[m[2].toUpperCase()] : 0;
}

/** "01:05", "1:02:05" -> seconds; NaN when unknown. */
export function parseEta(s: string | null | undefined): number {
  if (!s || !/^\d+(:\d+){1,2}$/.test(s.trim())) return NaN;
  return s.trim().split(":").reduce((acc, p) => acc * 60 + Number(p), 0);
}

export function eta(sec: number): string {
  if (!isFinite(sec) || sec < 0) return "—";
  sec = Math.round(sec);
  if (sec < 60) return `${sec}s`;
  const m = Math.floor(sec / 60);
  if (m < 60) return `${m}m ${String(sec % 60).padStart(2, "0")}s`;
  return `${Math.floor(m / 60)}h ${String(m % 60).padStart(2, "0")}m`;
}

export function dateTime(unixSecs: number | null | undefined): string {
  if (!unixSecs) return "—";
  return new Date(unixSecs * 1000).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
}

export function clock(d = new Date()): string {
  return d.toLocaleTimeString(undefined, { hour12: false });
}

/** Last path segment of a URL, minus query/fragment. */
export function urlName(url: string): string {
  const path = url.split(/[?#]/)[0].replace(/\/+$/, "");
  const name = path.split("/").pop() ?? "";
  try {
    return decodeURIComponent(name) || url;
  } catch {
    return name || url;
  }
}

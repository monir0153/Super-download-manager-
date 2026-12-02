export type Status = "queued" | "active" | "paused" | "merging" | "done" | "failed";
export type Kind = "media" | "file";

export interface Format {
  format_id: string;
  label: string;
  ext: string;
  filesize: number | null;
  /** filesize is an estimate (filesize_approx, or duration × bitrate for MP3) */
  approx?: boolean;
}

export interface MediaInfo {
  title: string;
  url: string;
  kind: Kind;
  formats: Format[];
  /** Plain http(s) files only: the server answers ranges. null = unknown. */
  resumable?: boolean | null;
  /** Media pages: preview image (https). */
  thumbnail?: string | null;
  /** Quick result: the exact format list comes from `media_formats`. */
  formatsPending?: boolean;
  /** seconds; media from yt-dlp only */
  duration?: number | null;
  /** the quick choices with their sizes (from `media_formats`) */
  presets?: Format[];
}

/** Browser context from the extension, needed for links behind cookies/referer checks. */
export interface Headers {
  referrer?: string;
  userAgent?: string;
  cookie?: string;
}

export interface Incoming extends Headers {
  url: string;
  kind?: Kind;
  filename?: string;
  filesize?: number;
}

/** A row from the job manager (SQLite). */
export interface Download {
  id: number;
  url: string;
  engine: "sdl" | "aria2" | "ytdlp";
  formatId: string | null;
  dir: string;
  filename: string | null;
  totalBytes: number | null;
  doneBytes: number;
  status: Status;
  error: string | null;
  resumable: boolean | null;
  validator: string | null;
  connections: number | null;
  addedAt: number;
  finishedAt: number | null;
  category: string | null;
}

export interface Chunk {
  idx: number;
  start: number;
  /** Inclusive; null while the size is unknown (one connection, no Content-Length). */
  end: number | null;
  done: number;
  /** bytes/s, only in live progress */
  speed?: number;
}

/** One media stream (video, audio) on the SDL engine. */
export interface PartProgress {
  label: string;
  total: number | null;
  done: number;
  chunks: Chunk[];
}

/** Waiting before the next automatic attempt. */
export interface RetryInfo {
  /** failed attempts so far */
  attempt: number;
  inSecs: number;
  error: string;
}

/** One entry of the batched `jobs-progress` event (once per second). */
export interface JobProgress {
  id: number;
  status: "downloading" | "processing" | "merging" | "retrying";
  percent: number;
  done: number;
  total: number | null;
  speed: string;
  eta: string;
  /** plain files on the SDL engine */
  chunks: Chunk[];
  /** media on the SDL engine: one per stream */
  parts?: PartProgress[];
  /** media on yt-dlp (HLS / DASH): [index, count] */
  fragments?: [number, number] | null;
  retry?: RetryInfo | null;
}

export type Theme = "system" | "dark" | "light";
export type Tab = "general" | "chunks" | "log";

/** Frontend-owned settings, stored by the backend under the `ui` key. */
export interface UiState {
  theme: Theme;
  sidebarW: number;
  sidebarCollapsed: boolean;
  detailsH: number;
  detailsOpen: boolean;
  tab: Tab;
  zoom: number;
}

export interface Settings {
  dir: string;
  connections: number;
  maxActive: number;
  autoRetry: boolean;
  ui: Partial<UiState>;
}

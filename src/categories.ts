import type { IconName } from "./icons";

export const CATEGORIES = ["Video", "Music", "Documents", "Compressed", "Programs", "Other"] as const;
export type Category = (typeof CATEGORIES)[number];

/** Default extension rules (implementation-plan Phase 1 step 4). Editable rules come with Settings later. */
const RULES: Record<Exclude<Category, "Other">, string[]> = {
  Video: ["mp4", "mkv", "webm", "avi", "mov", "wmv", "flv", "m4v", "mpg", "mpeg", "3gp", "ts", "m2ts"],
  Music: ["mp3", "m4a", "aac", "flac", "wav", "ogg", "oga", "opus", "wma", "alac", "aiff"],
  Documents: ["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf", "txt", "csv", "epub", "md"],
  Compressed: ["zip", "rar", "7z", "tar", "gz", "tgz", "bz2", "xz", "zst", "lz", "cab"],
  Programs: ["exe", "msi", "msix", "appx", "apk", "dmg", "pkg", "deb", "rpm", "appimage", "iso", "img"],
};

const BY_EXT = new Map<string, Category>();
for (const [cat, exts] of Object.entries(RULES)) for (const e of exts) BY_EXT.set(e, cat as Category);

export function categoryOfExt(ext: string): Category {
  return BY_EXT.get(ext.toLowerCase().replace(/^\./, "")) ?? "Other";
}

export function categoryOf(name: string): Category {
  const m = /\.([a-z0-9]{1,10})$/i.exec(name.trim());
  return m ? categoryOfExt(m[1]) : "Other";
}

/** Each category has its own folder under the download folder; "Other" uses the folder itself. */
export function folderFor(base: string, cat: Category): string {
  if (cat === "Other") return base;
  const sep = base.includes("\\") ? "\\" : "/";
  return base.replace(/[\\/]+$/, "") + sep + cat;
}

export const CATEGORY_ICON: Record<Category, IconName> = {
  Video: "film-strip",
  Music: "music-notes",
  Documents: "file-text",
  Compressed: "file-zip",
  Programs: "package",
  Other: "file",
};

// self-check of the rules (runs once at startup, costs nothing)
console.assert(
  categoryOf("a.MP4") === "Video" && categoryOf("x.tar.gz") === "Compressed" && categoryOf("noext") === "Other" &&
    folderFor("C:\\D\\SDM\\", "Music") === "C:\\D\\SDM\\Music" && folderFor("/d", "Other") === "/d",
  "category rules",
);

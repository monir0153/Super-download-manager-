# SDM — UI Design Plan

UI and design system for SDM (Super Download Manager). Feature scope and phases:
[implementation-plan.md](implementation-plan.md). Source features: [idm-fdm-features.md](idm-fdm-features.md).

Built with the ui-ux-pro-max design data (style, palette, type, UX rules). Where its result did not
fit a dense desktop tool, the choice and the reason are noted as **Deviation**.

---

## 1. Design direction

| Item | Choice | Why |
|---|---|---|
| Product type | Desktop utility / power tool, used for hours, glanced at often | — |
| Style | **Minimalism & Swiss**: grid, flat, high contrast, sans-serif, no decoration | Design-system match for professional tools; low cost, low a11y risk |
| Dials | Variance 3 (calm, aligned), Motion 3 (subtle), Density 8 (dense, dashboard) | Many rows and numbers on screen at once, like IDM |
| Default theme | **Dark**, light fully supported, follows Windows setting | Long sessions; FDM users expect dark |
| Personality | Quiet chrome, loud data: color only for status and the one primary action | Status must be readable at a glance |
| Icons | Phosphor (regular weight, outline), 16 px in table / 20 px in toolbar, SVG | Skill rule: one SVG family, no emoji as icons |

**Deviation:** the generated pattern was "Product Demo + Features" (a landing page). It is ignored:
SDM is an app window, not a marketing page.

---

## 2. Design tokens

Three layers: **primitive** (raw values) → **semantic** (meaning, switches with theme) →
**component** (per component). Components use only semantic or component tokens, never raw hex.
File in Phase 1: `src/styles/tokens.css`.

### 2.1 Primitive tokens

```css
:root {
  /* slate */
  --slate-50:#F8FAFC; --slate-100:#F1F5F9; --slate-200:#E2E8F0; --slate-300:#CBD5E1;
  --slate-400:#94A3B8; --slate-500:#64748B; --slate-600:#475569; --slate-700:#334155;
  --slate-750:#272F42; --slate-800:#1B2336; --slate-900:#0F172A; --slate-950:#020617;
  /* teal = brand */
  --teal-100:#CCFBF1; --teal-400:#2DD4BF; --teal-600:#0D9488; --teal-700:#0F766E;
  --teal-900:#134E4A; --teal-950:#042F2E;
  /* status hues */
  --green-400:#4ADE80; --green-700:#15803D;
  --amber-400:#FBBF24; --amber-700:#B45309;
  --red-400:#F87171;   --red-600:#DC2626; --red-700:#B91C1C;
  --violet-400:#A78BFA; --violet-700:#6D28D9;
  --sky-400:#38BDF8;   --sky-700:#0369A1;

  /* type */
  --font-ui: "Inter", "Segoe UI Variable", "Segoe UI", system-ui, sans-serif;
  --font-mono: "JetBrains Mono", "Cascadia Mono", Consolas, monospace;
  --fs-12:12px; --fs-13:13px; --fs-14:14px; --fs-16:16px; --fs-20:20px;
  --fw-regular:400; --fw-medium:500; --fw-semibold:600;
  --lh-tight:1.25; --lh-normal:1.5;

  /* space (4 px base, dense) */
  --sp-0-5:2px; --sp-1:4px; --sp-1-5:6px; --sp-2:8px; --sp-3:12px;
  --sp-4:16px; --sp-6:24px; --sp-8:32px;

  /* shape, depth, motion */
  --radius-sm:4px; --radius-md:6px; --radius-lg:8px;
  --shadow-pop: 0 4px 16px rgb(0 0 0 / .24);
  --shadow-dialog: 0 12px 40px rgb(0 0 0 / .32);
  --dur-fast:120ms; --dur-normal:180ms; --dur-slow:240ms;
  --ease-out: cubic-bezier(.2,.8,.2,1);
}
```

### 2.2 Semantic tokens (dark default, light override)

```css
:root, [data-theme="dark"] {
  color-scheme: dark;
  --bg:            var(--slate-900);   /* window */
  --surface:       var(--slate-800);   /* sidebar, panels, dialogs */
  --surface-2:     var(--slate-750);   /* hover, inputs, table header */
  --border:        var(--slate-700);
  --border-strong: var(--slate-600);   /* input borders */
  --fg:            var(--slate-50);
  --fg-muted:      var(--slate-400);
  --primary:       var(--teal-400);
  --on-primary:    var(--teal-950);
  --selection:     var(--teal-900);
  --ring:          var(--teal-400);
  --danger:        var(--red-600);
  --on-danger:     #FFFFFF;

  --st-active:  var(--teal-400);
  --st-queued:  var(--slate-400);
  --st-paused:  var(--amber-400);
  --st-done:    var(--green-400);
  --st-failed:  var(--red-400);
  --st-seeding: var(--violet-400);
  --st-merging: var(--sky-400);
}

[data-theme="light"] {
  color-scheme: light;
  --bg:            #FFFFFF;
  --surface:       var(--slate-100);
  --surface-2:     var(--slate-200);
  --border:        var(--slate-200);
  --border-strong: var(--slate-300);
  --fg:            var(--slate-900);
  --fg-muted:      var(--slate-600);
  --primary:       var(--teal-700);
  --on-primary:    #FFFFFF;
  --selection:     var(--teal-100);
  --ring:          var(--teal-700);
  --danger:        var(--red-700);
  --on-danger:     #FFFFFF;

  --st-active:  var(--teal-700);
  --st-queued:  var(--slate-500);
  --st-paused:  var(--amber-700);
  --st-done:    var(--green-700);
  --st-failed:  var(--red-700);
  --st-seeding: var(--violet-700);
  --st-merging: var(--sky-700);
}
```

Theme switch: `data-theme` on `<html>`, set from the setting (System / Dark / Light); "System"
follows `prefers-color-scheme` and updates live.

### 2.3 Measured contrast (WCAG, all ≥ 4.5:1)

| Pair | Dark | Light |
|---|---|---|
| Text on window | 17.1 | 17.9 |
| Muted text on window | 7.0 | 7.6 |
| Muted text on sidebar | 6.1 | 6.9 |
| Primary button text | 7.8 | 5.5 |
| Text on selected row | 9.1 | 15.8 |
| Danger button text | 4.8 | 6.5 |
| Status: active / queued | 9.6 / 7.0 | 5.5 / 4.8 |
| Status: paused / done | 10.7 / 10.3 | 5.0 / 5.0 |
| Status: failed / seeding / merging | 6.5 / 6.6 / 8.3 | 6.5 / 7.1 / 5.9 |

**Deviation:** the generated palette had teal primary, orange CTA and a teal-tinted background
(`#F0FDFA`) with teal borders. Kept: teal primary. Dropped: orange CTA (clashes with amber
"paused") and tinted background/borders (dense tables need neutral surfaces). Dark surfaces come
from the "Developer Tool / IDE" palette (`#0F172A`, `#1B2336`, `#272F42`). Light primary darkened
to `#0F766E` so white text passes (the generated `#0D9488` + white is only 3.7:1).

### 2.4 Component tokens

```css
:root {
  /* layout */
  --toolbar-h: 44px;  --statusbar-h: 28px;
  --sidebar-w: 220px; --sidebar-w-min: 180px; --sidebar-w-max: 320px;
  --details-h: 240px; --details-h-min: 140px;
  --row-h: 32px;      --row-h-compact: 28px; --row-h-comfortable: 36px;

  /* button */
  --btn-h: 32px; --btn-h-sm: 28px; --btn-px: var(--sp-3);
  --btn-radius: var(--radius-md); --btn-fs: var(--fs-13); --btn-fw: var(--fw-medium);
  --btn-primary-bg: var(--primary); --btn-primary-fg: var(--on-primary);
  --btn-ghost-hover: var(--surface-2);
  --btn-danger-bg: var(--danger);  --btn-danger-fg: var(--on-danger);

  /* input */
  --input-h: 32px; --input-bg: var(--surface-2); --input-border: var(--border-strong);
  --input-radius: var(--radius-sm); --input-focus: var(--ring);

  /* table */
  --table-header-bg: var(--surface); --table-row-hover: var(--surface-2);
  --table-row-selected: var(--selection); --table-fs: var(--fs-13);

  /* progress */
  --progress-h: 6px; --progress-track: var(--surface-2); --progress-radius: 3px;
  --chunk-h: 14px;   --chunk-gap: 1px;

  /* focus */
  --focus-ring: 0 0 0 2px var(--bg), 0 0 0 4px var(--ring);
}
```

### 2.5 Typography rules

- UI font: **Inter**, bundled as a local variable `woff2` (no Google Fonts CDN: the app must work
  offline and send no requests). Fallback Segoe UI Variable.
- Sizes: 12 (badges, captions, sidebar headings), **13 (table, toolbar, default)**, 14 (dialogs,
  forms), 16 (dialog titles), 20 (empty-state title). Nothing below 12.
- All numbers (size, %, speed, ETA, counts) use `font-variant-numeric: tabular-nums` so columns
  don't jitter on every update.
- Monospace (JetBrains Mono, bundled; fallback Cascadia Mono) only for URLs in details, chunk
  ranges and the Log tab.
- Window zoom Ctrl + / Ctrl − / Ctrl 0 scales the root font 90–150%; layout uses rem / tokens.

**Deviation:** skill rule "base 16 px" targets web and mobile. Desktop download managers run at
12–13 px; 13 px table text with ≥ 4.5:1 contrast and zoom support is kept.

### 2.6 Motion rules

- Hover / press: `--dur-fast` (120 ms). Panels, menus, dialogs open: `--dur-normal` (180 ms),
  close faster (120 ms). Fade + 4–8 px move only.
- Progress fill animates with `transform: scaleX()` over 300 ms linear between 1 s updates
  (no width animation, no layout work).
- No looping animation except: indeterminate bar while "connecting" / "probing".
- `prefers-reduced-motion: reduce` → all transitions 0 ms, indeterminate bar becomes a static
  striped bar.

---

## 3. Layout

### 3.1 Main window

```
┌─ Toolbar 44px ───────────────────────────────────────────────────────────────┐
│ [+ Add]  ▶ Resume  ⏸ Pause  ■ Stop all  🗑 Delete │ Queue ▶ ■  ⏰  ⚙ │ [🔍 Search  Ctrl+F] │
├─ Sidebar 220px ─┬─ Download table (virtualized) ─────────────────────────────┤
│ STATUS          │ ☐  Name ▾             Size     Progress      Speed   ETA  Status │
│ ● All       42  │ ☐  ubuntu-24.04.iso   5.7 GB   ▬▬▬▬▬▬▬░ 71%  12 MB/s 2m  ↓ Active│
│ ↓ Active     3  │ ☐  Lecture 12 1080p   1.2 GB   ▬▬▬░░░░ 30%   4 MB/s  4m  ↓ Active│
│ ⋯ Queued     5  │ ☐  setup.exe          88 MB    ░░░░░░░  0%     —     —  ⋯ Queued│
│ ⏸ Paused     1  │ ☐  report.pdf         2 MB     ▬▬▬▬▬▬▬ 100%    —     —  ✓ Done  │
│ ✓ Done      31  │ ☐  movie (torrent)    3.1 GB   ▬▬▬▬▬▬▬ 100% ↑1 MB/s    ⇅ Seeding│
│ ✕ Failed     2  │                                                              │
│ CATEGORIES      │                                                              │
│ Video · Music · │                                                              │
│ Documents · …   ├─ Splitter ───────────────────────────────────────────────────┤
│ QUEUES          │ General │ Chunks │ Files │ Peers │ Log           [ ⌄ hide ]   │
│ Main · Night    │ ▐▓▓▓▓▓▓░░▐▓▓▓▓▓░░░▐▓▓▓▓▓▓▓░▐▓▓▓░░░░░▐▓▓▓▓░░░░▐▓▓▓▓▓░░░▐…  │
│ TAGS            │ #  Range              Done     Speed     State               │
│ work · games    │ 0  0 – 100 MB         71 MB    1.6 MB/s  receiving           │
│ [+ New queue]   │ 1  100 – 200 MB       52 MB    1.4 MB/s  receiving           │
├─ Status bar 28px┴──────────────────────────────────────────────────────────────┤
│ 🐢 Speed: Low ▾ │ ↓ 16.2 MB/s  ↑ 1.0 MB/s │ 3 active · 5 queued │ ⏻ When done: Nothing ▾ │
└──────────────────────────────────────────────────────────────────────────────┘
```
(Glyphs in the sketch stand in for Phosphor icons.)

### 3.2 Size and resize rules
- Minimum window 960 × 600; default 1200 × 760; size and pane sizes remembered.
- Sidebar resizable 180–320 px, collapsible (Ctrl+B) to a 48 px icon rail with tooltips.
- Details panel resizable, hidden by Ctrl+I; remembers last tab.
- Window < 1100 px wide: toolbar labels hide, icons stay (each has `aria-label` + tooltip);
  table drops columns in this order: Added → Category → Queue → ETA.
- Table columns: resizable, reorderable, show / hide via header right-click; Name grows.

---

## 4. Components

States for every interactive component: default, hover, active (pressed), focus-visible,
disabled, plus selected / loading where they apply. Focus-visible always shows `--focus-ring`.

| Component | Variants / sizes | Notes |
|---|---|---|
| Button | primary, secondary (surface-2), ghost, danger, icon-only; 32 / 28 px | One primary per view ("+ Add" in main window, the confirm action in dialogs). Disabled = 50% opacity + `not-allowed` |
| Toolbar button | icon + label, icon-only under 1100 px | Grouped by dividers; toggles use `aria-pressed` |
| Sidebar item | icon, label, count | Selected: `--selection` bg + 2 px `--primary` bar left. Count is plain text, not a live region |
| Table row | default, hover, selected, multi-selected, focused | Focus = inset ring. Status cell = icon + text + color (never color alone) |
| Progress (row) | per status color, 6 px | `role="progressbar"` + `aria-valuenow`; % text next to it |
| Chunk bar | one segment per chunk | Segment width = its byte range; fill = done part; 1 px gaps; tooltip "Chunk 3 · 200–300 MB · 64% · 1.2 MB/s"; re-split shows the new segment sliding in (180 ms) |
| Merge bar | sky color, replaces chunk bar | Label "Merging 2.1 / 5.7 GB" |
| Status badge | active, queued, paused, done, failed, seeding, merging, expired | Icon + word; failed badge opens error in details |
| Tabs | underline style | Keyboard: arrows move, Enter / Space select |
| Input / Select / Checkbox / Switch | 32 px | Label above field, always visible; error text under field |
| Number + unit | connections (1–32 stepper), speed (number + KB/s / MB/s) | Validates range inline |
| Dialog | sm 400, md 560, lg 720 px | Focus trapped, Esc closes, focus returns to opener, title = what it does |
| Menu / context menu | — | Shortcuts shown right-aligned; destructive items last, danger color |
| Toast | info, success, error | Bottom-right, max 3 stacked, auto-dismiss 5 s (errors 10 s), pause on hover, action buttons |
| Tooltip | — | 500 ms delay, also on keyboard focus |
| Splitter | vertical / horizontal | Keyboard resizable (arrows when focused), double-click resets |
| Empty state | per view | One sentence + one action, no illustration |
| Banner (inline) | warning, error | Inside details panel, e.g. "Link expired — Refresh URL" |

---

## 5. Screens and dialogs

### 5.1 Main window — empty state
- Center of table: "No downloads yet", button **+ Add URL**, hint "or paste a link anywhere
  (Ctrl+V), or drop it here".
- Sidebar still visible so categories / queues are discoverable.

### 5.2 Add download (md dialog)
- Tabs **Single** · **Batch**.
- Single: URL field (pre-filled when clipboard holds a URL, text selected), **Analyze** (Enter).
  While analyzing: button shows spinner + "Analyzing…", field stays editable, Esc cancels.
- Batch: textarea (one URL per line) or pattern `file[001-200].jpg`; live preview list with count;
  invalid lines marked inline.

### 5.3 Add result (same dialog, second step, adapts to type)
- **File**: name (editable), size, "Resumable: yes / no", connections (stepper, default from
  settings, disabled when not resumable with reason), category (auto from extension), folder
  (path + Change…), queue. Buttons: **Download now** (primary), Add paused, Add to queue ▾.
- **Media**: thumbnail + title, format list (radio rows: label, container, size), subtitles
  multi-select, "Audio only" switch.
- **Playlist**: list with checkboxes, select all / none, total count and size.
- **Torrent**: file tree with checkboxes and sizes, selected total, free space on target drive.
- Free-space warning inline if the file (plus merge copy) won't fit.

### 5.4 Details panel tabs
- **General**: URL (mono, copy button), save path (open folder), size, added / finished time,
  resumable, connections, error text when failed.
- **Chunks**: chunk bar + table (#, range, done, speed, state: connecting / receiving / retrying
  (n) / done). Merging replaces the bar with the merge bar.
- **Files / Peers / Trackers**: torrent only (tabs hidden otherwise).
- **Log**: mono, last 500 lines, auto-scroll unless user scrolled up, Copy all.

### 5.5 Properties (md dialog)
URL (editing = refresh URL; warns if size / validator differ), file name, folder, headers
(collapsed "Advanced"), connections, speed limit, checksum (type + value).

### 5.6 Queues & Scheduler (lg dialog)
Left: queue list (+ / rename / delete). Right: max active, schedule (start time, stop time,
days as toggle chips), when-done action, retry policy, files in queue (drag or Alt+↑/↓ to reorder).

### 5.7 Settings (lg dialog, left nav)
General · Appearance (theme, density compact / normal / comfortable, zoom) · Downloads ·
Engine (connections 1–32, min chunk size, connections per server, temp folder, retries) ·
Categories (extension rules + folders) · Speed (traffic mode limits) · Proxy · Browser
integration · BitTorrent · Site logins · Antivirus · Advanced. Changes apply immediately; no
Save button; "Reset section" per page.

### 5.8 Confirmations
- **Remove from list** (file kept): no dialog; done at once with toast "Removed 3 downloads [Undo]".
- **Delete with file**: dialog names the item(s): "Delete 'ubuntu-24.04.iso' and its file?"
  Buttons **Delete file** (danger) / **Keep file**. Not undoable, so it is the only confirm.
- **Shutdown after queue**: 60 s countdown dialog, **Cancel shutdown** focused by default.

### 5.9 Toasts and prompts
- Finished: "ubuntu-24.04.iso downloaded" [Open] [Show in folder].
- Failed: "setup.exe failed: link expired" [Details].
- Clipboard prompt (if enabled): "Download link from clipboard?" [Add] [Dismiss].
- Windows notification used instead when the window is hidden in the tray.

### 5.10 Drag and drop
Dragging a link, text or `.torrent` over the window shows a full-window overlay (surface at 90%,
dashed `--primary` border): "Drop to add". Drop → Add result step.

### 5.11 First run (sm dialog, 2 steps)
1. Download folder (default `Downloads\SDM`) + theme.
2. "Catch browser downloads": install-extension buttons per browser; Skip allowed.

### 5.12 Tray menu
Show SDM · Speed mode ▸ · Pause all · Resume all · Quit. Tooltip: "SDM — 3 active · 16.2 MB/s".

---

## 6. Interaction rules

### 6.1 Keyboard
| Action | Keys |
|---|---|
| Add download | Ctrl+N |
| Add from clipboard | Ctrl+V (focus not in a text field) |
| Search | Ctrl+F |
| Pause / resume selected | Space |
| Pause all / resume all | Ctrl+Shift+P / Ctrl+Shift+R |
| Remove from list (undo toast) | Delete |
| Delete with file (confirm) | Shift+Delete |
| Open file / Show in folder | Enter / Ctrl+Enter |
| Properties | Alt+Enter |
| Move in queue | Alt+↑ / Alt+↓ |
| Select all | Ctrl+A |
| Toggle sidebar / details | Ctrl+B / Ctrl+I |
| Settings | Ctrl+, |
| Zoom | Ctrl + / Ctrl − / Ctrl 0 |

Tab order: toolbar → sidebar → table → details → status bar. Arrows move inside each region.
Every action is reachable without a mouse.

### 6.2 Live updates
- Progress arrives once per second, batched; rows update in place.
- Rows **never re-sort on progress ticks** (sorting by speed would make rows jump under the
  cursor). Re-sort only when the user changes the sort, or when a status changes.
- Selection and scroll position survive updates and filter changes.
- Screen readers: one `role="status"` region announces only finishes and failures
  ("ubuntu-24.04.iso finished"), never per-second progress.

### 6.3 Selection and bulk actions
Click, Ctrl+click, Shift+click, Ctrl+A, header checkbox. Toolbar and context menu act on the
selection; disabled actions explain why in their tooltip ("Can't pause: already done").

### 6.4 Errors
Errors appear where they happen: field errors under the field, download errors on the row
(failed badge) and in General tab, with the one action that fixes them (Retry, Refresh URL,
Change folder, Free space).

---

## 7. Accessibility checklist

- Text and status contrast ≥ 4.5:1 in both themes (§2.3).
- Status never by color alone: icon + word on every badge, row and chunk.
- Visible focus ring on every control, including inside dialogs and menus.
- Icon-only buttons: `aria-label` + tooltip; decorative icons `aria-hidden="true"`.
- Table: `role="grid"`, `aria-rowcount` / `aria-rowindex` for virtual rows, `aria-selected`,
  `aria-sort` on headers.
- Progress bars: `role="progressbar"` with value and text.
- Dialogs: focus trap, Esc, focus return, labelled by title.
- Reduced motion respected; zoom 90–150% without broken layout.
- Keyboard-only test of every flow before each phase is called done.

---

## 8. Performance rules

- Virtualized table: render only visible rows + 10 overscan; target 10 000 rows at 60 fps scroll.
  (General guidance: no matching rule in the ui-ux-pro-max data.)
- One progress event per second for all jobs; one batched DOM update per event
  (`requestAnimationFrame`).
- Progress fill via `transform`, not `width`; no layout reads inside update loops.
- Fonts and icons bundled locally; no network requests from the UI.

---

## 9. Implementation stack (decision 1 in implementation-plan §8)

**Decided (2026-12-02): A. Vanilla TS.** Plain TypeScript + Vite, own components (native `<dialog>`,
own menu, tooltip, toast and virtual grid), CSS + tokens. No framework, no Tailwind, no component
library. Options B and C below are kept for the record only.

Tokens are plain CSS custom properties, so they work with every option.

| Option | Components | Styling | Trade-off |
|---|---|---|---|
| A. **Vanilla TS (chosen)** | Own components | CSS + tokens | No new deps; accessible menus, dialogs, comboboxes and a virtual grid must be written and tested by hand |
| B. Svelte 5 + Tailwind v4 + shadcn-svelte (not chosen) | shadcn-svelte (Bits UI: accessible dialog, menu, tabs, tooltip, select) | Tailwind `@theme` mapped to the tokens | Small runtime, accessible primitives for free, fits existing Vite |
| C. React + Tailwind + shadcn/ui | shadcn/ui (Radix) | Tailwind | Largest ecosystem, heavier runtime, full rewrite of `main.ts` |

With Tailwind, map tokens instead of using raw palette classes:

```css
@import "tailwindcss";
@theme inline {
  --color-bg: var(--bg);           --color-surface: var(--surface);
  --color-surface-2: var(--surface-2); --color-border: var(--border);
  --color-fg: var(--fg);           --color-fg-muted: var(--fg-muted);
  --color-primary: var(--primary); --color-on-primary: var(--on-primary);
  --color-danger: var(--danger);
  --color-st-active: var(--st-active); --color-st-paused: var(--st-paused);
  --color-st-done: var(--st-done);     --color-st-failed: var(--st-failed);
  --font-sans: var(--font-ui);     --font-mono: var(--font-mono);
}
```

---

## 10. Build order (maps to implementation phases)

| Step | Delivers | Phase |
|---|---|---|
| 1 | `tokens.css`, theme switch, bundled Inter + Phosphor, base elements | 1 |
| 2 | Shell: toolbar, sidebar, splitters, status bar, empty state | 1 |
| 3 | Virtual table with sort, selection, context menu, row progress | 1 |
| 4 | Add dialog (single) + add result (file, media) | 1 |
| 5 | Details panel: General, Chunks, Log | 1 |
| 6 | Toasts, tray, keyboard map, delete / undo flows | 1 |
| 7 | Queues & Scheduler dialog, speed mode picker, when-done picker | 2 |
| 8 | Batch tab, drag-drop overlay, clipboard prompt | 3 |
| 9 | Playlist and subtitle pickers, convert action | 4 |
| 10 | Torrent add result, Files / Peers / Trackers tabs | 5 |
| 11 | Settings: Proxy, Site logins, Antivirus, Properties dialog | 6 |
| 12 | First-run dialog, Appearance settings polish | 7 |

Phase 1 is done when: every screen in §5 that Phase 1 owns passes §7 with keyboard only, both
themes, at 90% and 150% zoom, with 10 000 test rows.

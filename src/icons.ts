// Phosphor icons (regular weight, MIT), inlined at build time: no icon font, no network.
import plus from "@phosphor-icons/core/assets/regular/plus.svg?raw";
import play from "@phosphor-icons/core/assets/regular/play.svg?raw";
import pause from "@phosphor-icons/core/assets/regular/pause.svg?raw";
import stop from "@phosphor-icons/core/assets/regular/stop.svg?raw";
import trash from "@phosphor-icons/core/assets/regular/trash.svg?raw";
import queue from "@phosphor-icons/core/assets/regular/queue.svg?raw";
import alarm from "@phosphor-icons/core/assets/regular/alarm.svg?raw";
import gearSix from "@phosphor-icons/core/assets/regular/gear-six.svg?raw";
import magnifyingGlass from "@phosphor-icons/core/assets/regular/magnifying-glass.svg?raw";
import moon from "@phosphor-icons/core/assets/regular/moon.svg?raw";
import sun from "@phosphor-icons/core/assets/regular/sun.svg?raw";
import sidebarSimple from "@phosphor-icons/core/assets/regular/sidebar-simple.svg?raw";
import downloadSimple from "@phosphor-icons/core/assets/regular/download-simple.svg?raw";
import dotsThree from "@phosphor-icons/core/assets/regular/dots-three.svg?raw";
import checkCircle from "@phosphor-icons/core/assets/regular/check-circle.svg?raw";
import warning from "@phosphor-icons/core/assets/regular/warning.svg?raw";
import warningCircle from "@phosphor-icons/core/assets/regular/warning-circle.svg?raw";
import gitMerge from "@phosphor-icons/core/assets/regular/git-merge.svg?raw";
import list from "@phosphor-icons/core/assets/regular/list.svg?raw";
import filmStrip from "@phosphor-icons/core/assets/regular/film-strip.svg?raw";
import musicNotes from "@phosphor-icons/core/assets/regular/music-notes.svg?raw";
import fileText from "@phosphor-icons/core/assets/regular/file-text.svg?raw";
import fileZip from "@phosphor-icons/core/assets/regular/file-zip.svg?raw";
import pkg from "@phosphor-icons/core/assets/regular/package.svg?raw";
import file from "@phosphor-icons/core/assets/regular/file.svg?raw";
import tag from "@phosphor-icons/core/assets/regular/tag.svg?raw";
import x from "@phosphor-icons/core/assets/regular/x.svg?raw";
import caretDown from "@phosphor-icons/core/assets/regular/caret-down.svg?raw";
import caretUp from "@phosphor-icons/core/assets/regular/caret-up.svg?raw";
import folderOpen from "@phosphor-icons/core/assets/regular/folder-open.svg?raw";
import arrowSquareOut from "@phosphor-icons/core/assets/regular/arrow-square-out.svg?raw";
import copy from "@phosphor-icons/core/assets/regular/copy.svg?raw";
import arrowClockwise from "@phosphor-icons/core/assets/regular/arrow-clockwise.svg?raw";
import link from "@phosphor-icons/core/assets/regular/link.svg?raw";
import gauge from "@phosphor-icons/core/assets/regular/gauge.svg?raw";
import power from "@phosphor-icons/core/assets/regular/power.svg?raw";
import arrowUp from "@phosphor-icons/core/assets/regular/arrow-up.svg?raw";
import arrowDown from "@phosphor-icons/core/assets/regular/arrow-down.svg?raw";
import info from "@phosphor-icons/core/assets/regular/info.svg?raw";
import monitor from "@phosphor-icons/core/assets/regular/monitor.svg?raw";
import circleNotch from "@phosphor-icons/core/assets/regular/circle-notch.svg?raw";
import sliders from "@phosphor-icons/core/assets/regular/sliders.svg?raw";

const SVG = {
  "sliders": sliders,
  "circle-notch": circleNotch,
  "plus": plus,
  "play": play,
  "pause": pause,
  "stop": stop,
  "trash": trash,
  "queue": queue,
  "alarm": alarm,
  "gear-six": gearSix,
  "magnifying-glass": magnifyingGlass,
  "moon": moon,
  "sun": sun,
  "sidebar-simple": sidebarSimple,
  "download-simple": downloadSimple,
  "dots-three": dotsThree,
  "check-circle": checkCircle,
  "warning": warning,
  "warning-circle": warningCircle,
  "git-merge": gitMerge,
  "list": list,
  "film-strip": filmStrip,
  "music-notes": musicNotes,
  "file-text": fileText,
  "file-zip": fileZip,
  "package": pkg,
  "file": file,
  "tag": tag,
  "x": x,
  "caret-down": caretDown,
  "caret-up": caretUp,
  "folder-open": folderOpen,
  "arrow-square-out": arrowSquareOut,
  "copy": copy,
  "arrow-clockwise": arrowClockwise,
  "link": link,
  "gauge": gauge,
  "power": power,
  "arrow-up": arrowUp,
  "arrow-down": arrowDown,
  "info": info,
  "monitor": monitor,
};

export type IconName = keyof typeof SVG;

/** Decorative SVG markup: the control around it carries the accessible name. */
export function icon(name: IconName, size = 16): string {
  return SVG[name].replace("<svg ", `<svg class="ic" width="${size}" height="${size}" aria-hidden="true" focusable="false" `);
}

/** Fill every `[data-icon]` element under `root` (static markup in index.html). */
export function hydrateIcons(root: ParentNode = document) {
  root.querySelectorAll<HTMLElement>("[data-icon]").forEach((el) => {
    el.insertAdjacentHTML("afterbegin", icon(el.dataset.icon as IconName, Number(el.dataset.iconSize) || 16));
    el.removeAttribute("data-icon");
  });
}

import fs from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { fullBleedBackground } from "../themes.js";
import type { SkinTarget, ThemePack } from "../types.js";
import { makeElectronCdpTarget } from "./base.js";

function localAppData(): string {
  return process.env.LOCALAPPDATA ?? path.join(os.homedir(), "AppData", "Local");
}

const WORKBUDDY_ROOT = path.join(localAppData(), "WorkBuddy");
const EXE_PATTERN = /^WorkBuddy-win32-x64-user-.*\.exe$/i;

/** Candidate install roots beyond %LOCALAPPDATA% (e.g. the Tencent installer defaults to D:\Tencent\WorkBuddy). */
function candidateRoots(): string[] {
  const roots = [WORKBUDDY_ROOT];
  for (const code of "CDEFGHIJKLMNOPQRSTUVWXYZ") {
    roots.push(`${code}:\\Tencent\\WorkBuddy`);
  }
  for (const envKey of ["ProgramFiles", "ProgramFiles(x86)"] as const) {
    const base = process.env[envKey];
    if (base) roots.push(path.join(base, "WorkBuddy"), path.join(base, "Tencent", "WorkBuddy"));
  }
  return roots;
}

async function walk(dir: string, depth: number): Promise<string | null> {
  if (depth < 0) return null;
  let entries;
  try {
    entries = await fs.readdir(dir, { withFileTypes: true });
  } catch {
    return null;
  }
  for (const entry of entries) {
    if (entry.isFile() && (EXE_PATTERN.test(entry.name) || entry.name.toLowerCase() === "workbuddy.exe")) {
      return path.join(dir, entry.name);
    }
  }
  for (const entry of entries) {
    if (entry.isDirectory()) {
      const found = await walk(path.join(dir, entry.name), depth - 1);
      if (found) return found;
    }
  }
  return null;
}

/**
 * Locate the WorkBuddy executable. The exe is named like
 * WorkBuddy-win32-x64-user-<build>.exe and may sit in the install root or a
 * subdirectory; fall back to any .exe under the install root so detection
 * still works when the exact name changes. The path can also be configured
 * later if the app lives elsewhere.
 */
async function findWorkBuddyExe(): Promise<string | null> {
  for (const root of candidateRoots()) {
    const found = await walk(root, 3);
    if (found) return found;
  }
  return null;
}

/**
 * WorkBuddy coherent deep skin (QQ-music style). Instead of whitelisting
 * containers one by one (page-specific roots kept leaking white), the app
 * area is made transparent BY DEFAULT so the deep art backdrop is unified
 * across every page; only overlays/menus keep a surface, and interactive
 * elements become glass. Verified opaque leftovers from probes:
 * .main-content, .conversation-list, .quick-actions__item, .wb-scene-tabs.
 */
function buildWorkbuddyCss(theme: ThemePack): string {
  const id = theme.id;
  const preview = theme.manifest.preview ?? { accent: "#6366f1", surface: "#f4f6f8", ink: "#334155" };
  const chrome = theme.manifest.desktop?.appearanceLightChromeTheme;
  const accent = chrome?.accent ?? preview.accent;
  const deep = `color-mix(in srgb, ${accent} 22%, #0a1424)`;
  const lightText = "#e9f1fc";
  const root = `html.autoflows-theme-${id}`;

  return `
/* === WorkBuddy coherent deep skin === */
${root} body {
  background: ${fullBleedBackground(theme, { deep: true })} !important;
  background-attachment: fixed !important;
  color: ${lightText} !important;
}

/* 1. Unified backdrop: every structural container in the app area is
   transparent, so no page-specific root can cover the art. */
${root} .teams-container,
${root} .teams-content-wrapper,
${root} .teams-main-content,
${root} .teams-container :is(div, section, main, aside, nav, header, footer, ul, ol, li),
${root} .teams-content-wrapper :is(div, section, main, aside, nav, header, footer, ul, ol, li) {
  background-color: transparent !important;
}

/* 2. Global light text (high specificity, no !important so inline accent
   colors still win where the app intends them). */
${root} .teams-container,
${root} .teams-container * {
  color: ${lightText};
}
${root} .teams-container a {
  color: color-mix(in srgb, ${accent} 72%, white) !important;
}

/* 3. Sidebar: deep gradient, fully filled. */
${root} .conversation-sidebar {
  background: linear-gradient(180deg,
    color-mix(in srgb, ${deep} 92%, transparent) 0%,
    color-mix(in srgb, ${accent} 34%, ${deep}) 100%) !important;
}
${root} [class*="_gridViewItem_"]:first-child {
  background: linear-gradient(180deg,
    color-mix(in srgb, ${deep} 92%, transparent) 0%,
    color-mix(in srgb, ${accent} 30%, ${deep}) 100%) !important;
}

/* 4. Glass interactive elements. */
${root} .teams-container .conversation-list-tab-button,
${root} .teams-container .quick-actions__item,
${root} .teams-container .quick-actions__arrow,
${root} .teams-container .wb-scene-tabs {
  background: rgba(255, 255, 255, 0.08) !important;
  border-color: rgba(255, 255, 255, 0.14) !important;
  color: ${lightText} !important;
}
${root} .teams-container .conversation-list-tab-button:hover,
${root} .teams-container .quick-actions__item:hover {
  background: color-mix(in srgb, ${accent} 28%, transparent) !important;
}
${root} .teams-container .conversation-list-tab-button.active,
${root} .teams-container .conversation-list-tab-button[aria-selected="true"],
${root} .teams-container .wb-scene-tabs__pill--active {
  background: color-mix(in srgb, ${accent} 50%, transparent) !important;
  color: #ffffff !important;
}
${root} .teams-container button[class*="primary"],
${root} .teams-container .wb-button--primary {
  background: color-mix(in srgb, ${accent} 62%, transparent) !important;
  color: #ffffff !important;
}

/* 5. Title/menu bar + window controls: deep tint. */
${root} #workbuddy-menubar-container,
${root} .workbuddy-window-controls {
  background: color-mix(in srgb, ${deep} 88%, transparent) !important;
  color: ${lightText} !important;
}
${root} .menubar-menu-button,
${root} .workbuddy-window-control-button {
  color: ${lightText} !important;
}
${root} .menubar-menu-button:hover,
${root} .workbuddy-window-control-button:hover {
  background: color-mix(in srgb, ${accent} 24%, transparent) !important;
}

/* 6. Overlays (menus/dialogs/toasts rendered in place): dark glass surface. */
${root} .teams-container :is([class*="popover"], [class*="popup"], [class*="dialog"], [class*="modal"], [class*="dropdown"], [class*="toast"], [class*="tooltip"]) {
  background: rgba(16, 26, 44, 0.94) !important;
  border-color: rgba(255, 255, 255, 0.12) !important;
  color: ${lightText} !important;
}

/* 7. Headlines stay bright. */
${root} .teams-container :is(h1, h2, h3, h4) {
  color: #f4f8ff !important;
}

/* 8. Segmented tabs (e.g. 定时任务/运行记录): glass track, accent active pill. */
${root} .teams-container .wb-segmented {
  background: rgba(255, 255, 255, 0.08) !important;
}
${root} .teams-container .wb-segmented__item,
${root} .teams-container .wb-segmented__item * {
  color: ${lightText} !important;
}
${root} .teams-container .wb-segmented__item--active {
  background: color-mix(in srgb, ${accent} 50%, transparent) !important;
}
${root} .teams-container .wb-segmented__item--active * {
  color: #ffffff !important;
}

/* 9. Sidebar: force light text everywhere (some cards carry explicit dark
   colors), and turn inner cards into glass so nothing reads as a white slab. */
${root} .conversation-sidebar *,
${root} [class*="_gridViewItem_"]:first-child * {
  color: ${lightText} !important;
}
${root} .conversation-sidebar [class*="_card"],
${root} .conversation-sidebar [class*="collapsible-section"] {
  background: rgba(255, 255, 255, 0.08) !important;
  border-color: rgba(255, 255, 255, 0.12) !important;
}

/* 10. Chat composer: the white slab comes from a background-image layer that
   background-color:transparent cannot clear — strip it and rebuild as glass. */
${root} .wb-home-composer,
${root} .wb-home-composer * {
  background-image: none !important;
  background-color: transparent !important;
}
${root} .wb-home-composer {
  background: rgba(255, 255, 255, 0.08) !important;
  border: 1px solid rgba(255, 255, 255, 0.16) !important;
  backdrop-filter: blur(10px);
}
${root} .wb-home-composer *,
${root} .wb-home-composer input,
${root} .wb-home-composer textarea,
${root} .wb-home-composer [contenteditable] {
  color: ${lightText} !important;
  caret-color: ${accent} !important;
}
${root} .wb-home-composer ::placeholder {
  color: rgba(233, 241, 252, 0.55) !important;
}

/* 11. Content cards / buttons / inputs on any page: dark glass + light text,
   so no page (项目/专家/文件/…) can render white slabs with washed text.
   Scoped to .teams-container because some pages (e.g. 更多>我的文件) mount
   outside .teams-main-content. */
${root} .teams-container [class*="card"],
${root} .teams-container [class*="Card"] {
  background-color: rgba(13, 23, 40, 0.55) !important;
  border-color: rgba(255, 255, 255, 0.12) !important;
}
${root} .teams-container [class*="card"] *,
${root} .teams-container [class*="Card"] * {
  color: ${lightText} !important;
}
${root} .teams-container button {
  background-color: rgba(255, 255, 255, 0.08) !important;
  background-image: none !important;
  color: ${lightText} !important;
}
${root} .teams-container button:hover {
  background-color: color-mix(in srgb, ${accent} 28%, transparent) !important;
}
${root} .teams-container input,
${root} .teams-container [class*="search"] {
  background-color: rgba(13, 23, 40, 0.55) !important;
  background-image: none !important;
  border-color: rgba(255, 255, 255, 0.14) !important;
  color: ${lightText} !important;
}
${root} .teams-container input::placeholder {
  color: rgba(233, 241, 252, 0.55) !important;
}

/* 12. Featured scene cards (专家页精选场景): the original bottom overlay is
   too weak for our light text on bright covers — deepen it. */
${root} .ec-featured-scene-overlay {
  background-image: linear-gradient(rgba(6, 14, 26, 0.04) 0%, rgba(6, 14, 26, 0.55) 55%, rgba(6, 14, 26, 0.88) 100%) !important;
}
${root} .ec-featured-scene-overlay *,
${root} [class*="ec-featured-scene"] * {
  color: #f2f7ff !important;
}
`;
}

/** WorkBuddy (Electron). Skin is applied via CDP injection of generic + target-specific CSS. */
export const workbuddyTarget: SkinTarget = makeElectronCdpTarget({
  id: "workbuddy",
  displayName: "WorkBuddy",
  processName: "WorkBuddy",
  defaultPort: 9337,
  findExe: findWorkBuddyExe,
  installHint: `expected under ${WORKBUDDY_ROOT} (WorkBuddy-win32-x64-user-*.exe)`,
  extraCss: buildWorkbuddyCss,
});

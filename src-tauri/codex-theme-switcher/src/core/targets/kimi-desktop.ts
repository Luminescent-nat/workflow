import fs from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { fullBleedBackground } from "../themes.js";
import type { SkinTarget, ThemePack } from "../types.js";
import { makeElectronCdpTarget } from "./base.js";

function localAppData(): string {
  return process.env.LOCALAPPDATA ?? path.join(os.homedir(), "AppData", "Local");
}

const KIMI_EXE = path.join(localAppData(), "Programs", "kimi-desktop", "Kimi.exe");

async function findKimiExe(): Promise<string | null> {
  try {
    await fs.access(KIMI_EXE);
    return KIMI_EXE;
  } catch {
    return null;
  }
}

/**
 * Kimi coherent deep skin (same design language as the WorkBuddy deep skin).
 * Verified DOM (Naive UI): body > #app > .n-config-provider > .page
 * > aside.sidebar + main.main-pane > .home-view. The only opaque container on
 * the home page is .composer (#fff).
 * Design: deep navy scrim over the character art, dark gradient sidebar,
 * glass interactive elements, light text throughout.
 */
function buildKimiCss(theme: ThemePack): string {
  const id = theme.id;
  const preview = theme.manifest.preview ?? { accent: "#6366f1", surface: "#f4f6f8", ink: "#334155" };
  const chrome = theme.manifest.desktop?.appearanceLightChromeTheme;
  const accent = chrome?.accent ?? preview.accent;
  const deep = `color-mix(in srgb, ${accent} 22%, #0a1424)`;
  const lightText = "#e9f1fc";
  const root = `html.autoflows-theme-${id}`;

  return `
/* === Kimi coherent deep skin === */
${root} .page {
  background: ${fullBleedBackground(theme, { deep: true })} !important;
  background-attachment: fixed !important;
  color: ${lightText} !important;
}

/* Structural containers: transparent so the backdrop is unified everywhere. */
${root} main.main-pane,
${root} .home-view,
${root} .chat-view,
${root} .settings-view,
${root} .home-scroll {
  background: transparent !important;
}

/* Sidebar: deep gradient, fully filled, light text. */
${root} aside.sidebar {
  background: linear-gradient(180deg,
    color-mix(in srgb, ${deep} 92%, transparent) 0%,
    color-mix(in srgb, ${accent} 34%, ${deep}) 100%) !important;
  border-right: 1px solid color-mix(in srgb, ${accent} 34%, transparent) !important;
  color: ${lightText} !important;
}
${root} aside.sidebar *,
${root} aside.sidebar button {
  color: ${lightText} !important;
}

/* Nav / mode tabs: glass pills, accent active. */
${root} .nav-item,
${root} .mode-tab {
  color: ${lightText} !important;
  transition: background 0.15s ease !important;
}
${root} .mode-tabs {
  background: rgba(255, 255, 255, 0.08) !important;
}
${root} .nav-item:hover,
${root} .mode-tab:hover {
  background: color-mix(in srgb, ${accent} 26%, transparent) !important;
}
${root} .nav-item.active,
${root} .mode-tab.active {
  background: color-mix(in srgb, ${accent} 50%, transparent) !important;
  color: #ffffff !important;
}

/* Composer (the only opaque #fff surface on home): glass. */
${root} .composer,
${root} .composer * {
  background-image: none !important;
  background-color: transparent !important;
}
${root} .composer {
  background: rgba(255, 255, 255, 0.08) !important;
  border: 1px solid rgba(255, 255, 255, 0.16) !important;
  backdrop-filter: blur(10px);
}
${root} .composer *,
${root} .composer input,
${root} .composer textarea,
${root} .composer [contenteditable] {
  color: ${lightText} !important;
  caret-color: ${accent} !important;
}
${root} .composer ::placeholder {
  color: rgba(233, 241, 252, 0.55) !important;
}

/* Account menu + overlays: dark glass. */
${root} .user-nav {
  background: rgba(16, 26, 44, 0.94) !important;
  border: 1px solid rgba(255, 255, 255, 0.12) !important;
  color: ${lightText} !important;
}
${root} .user-nav * {
  color: ${lightText} !important;
}

/* Content cards / buttons / inputs anywhere: dark glass + light text. */
${root} .page [class*="card"],
${root} .page [class*="Card"] {
  background-color: rgba(13, 23, 40, 0.55) !important;
  border-color: rgba(255, 255, 255, 0.12) !important;
}
${root} .page [class*="card"] *,
${root} .page [class*="Card"] * {
  color: ${lightText} !important;
}
${root} .page button {
  background-color: rgba(255, 255, 255, 0.08) !important;
  background-image: none !important;
  color: ${lightText} !important;
}
${root} .page button:hover {
  background-color: color-mix(in srgb, ${accent} 28%, transparent) !important;
}
${root} .page input,
${root} .page [class*="search"] {
  background-color: rgba(13, 23, 40, 0.55) !important;
  background-image: none !important;
  border-color: rgba(255, 255, 255, 0.14) !important;
  color: ${lightText} !important;
}
${root} .page input::placeholder {
  color: rgba(233, 241, 252, 0.55) !important;
}

/* Headlines and chat prose stay bright. */
${root} .page :is(h1, h2, h3, h4) {
  color: #f4f8ff !important;
}
${root} main.main-pane,
${root} main.main-pane :is(p, li, span, div) {
  color: ${lightText};
}

/* Sidebar scroll fade masks were designed for the original light sidebar —
   re-tint them to the deep palette (they render as white slabs otherwise). */
${root} .account::before {
  background-image: linear-gradient(rgba(0, 0, 0, 0), color-mix(in srgb, ${deep} 94%, transparent)) !important;
}
${root} .sidebar-scroll-top-mask {
  background-image: linear-gradient(color-mix(in srgb, ${deep} 94%, transparent), rgba(0, 0, 0, 0)) !important;
}

/* Chat mode (kimi.com page shares this shell): the conversation view is an
   opaque #fff layer — open it up, then restyle bubbles/tables/composer. */
${root} .conversation-view,
${root} .conv-header,
${root} .composer-dock {
  background: transparent !important;
  background-image: none !important;
}
${root} .bubble.role-user,
${root} .table-actions,
${root} .table-actions-content {
  background: rgba(255, 255, 255, 0.08) !important;
  color: ${lightText} !important;
}
${root} .conversation-view,
${root} .conversation-view * {
  color: ${lightText};
}
${root} .conversation-view :is(h1, h2, h3, h4, strong) {
  color: #f4f8ff !important;
}
${root} .conversation-view a {
  color: color-mix(in srgb, ${accent} 72%, white) !important;
}

/* Chat home (new-chat page on kimi.com) and 定时任务 modal: opaque white
   layers with their own class families. */
${root} .main,
${root} .publisher-stage,
${root} .cron-jobs-page {
  background: transparent !important;
  background-image: none !important;
}
${root} .main,
${root} .main *,
${root} .cron-jobs-page,
${root} .cron-jobs-page * {
  color: ${lightText};
}
${root} .main :is(h1, h2, h3, h4, strong),
${root} .cron-jobs-page :is(h1, h2, h3, h4, strong) {
  color: #f4f8ff !important;
}

/* Chat home input editor: glass. */
${root} .chat-editor-content {
  background: rgba(255, 255, 255, 0.08) !important;
  border: 1px solid rgba(255, 255, 255, 0.16) !important;
  backdrop-filter: blur(10px);
}
${root} .chat-editor-content *,
${root} .chat-input-editor,
${root} .chat-input-editor * {
  color: ${lightText} !important;
  caret-color: ${accent} !important;
}
${root} .chat-input-editor ::placeholder,
${root} .chat-editor-content ::placeholder {
  color: rgba(233, 241, 252, 0.55) !important;
}

/* Overlays (context menus / dropdowns / popovers, incl. Naive UI portals):
   dark glass so they match the deep skin instead of plain white. */
${root} .n-dropdown,
${root} .n-popover,
${root} .n-popconfirm,
${root} .n-tooltip,
${root} [class*="context-menu"],
${root} [class*="contextmenu"] {
  background: rgba(16, 26, 44, 0.96) !important;
  border: 1px solid rgba(255, 255, 255, 0.12) !important;
  color: ${lightText} !important;
}
${root} .n-dropdown *,
${root} .n-popover *,
${root} .n-popconfirm *,
${root} [class*="context-menu"] *,
${root} [class*="contextmenu"] * {
  color: ${lightText} !important;
}
${root} .n-dropdown-option:hover,
${root} [class*="context-menu"] *:hover {
  background-color: color-mix(in srgb, ${accent} 26%, transparent) !important;
}

/* Sidebar scroll: no stray white horizontal scrollbar track. */
${root} .sidebar-scroll {
  overflow-x: hidden !important;
}
${root} ::-webkit-scrollbar {
  width: 8px;
  height: 8px;
}
${root} ::-webkit-scrollbar-track {
  background: transparent !important;
}
${root} ::-webkit-scrollbar-thumb {
  background: color-mix(in srgb, ${accent} 45%, transparent);
  border-radius: 4px;
}
`;
}

/** Kimi desktop (Electron). Skin is applied via CDP injection of generic + Kimi-specific CSS. */
export const kimiDesktopTarget: SkinTarget = makeElectronCdpTarget({
  id: "kimi-work",
  displayName: "Kimi 桌面版",
  processName: "Kimi",
  defaultPort: 9336,
  findExe: findKimiExe,
  installHint: `expected at ${KIMI_EXE}`,
  extraCss: buildKimiCss,
});

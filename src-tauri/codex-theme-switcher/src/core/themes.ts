import fs from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import type { ThemeManifest, ThemePack } from "./types.js";

const DEFAULT_THEME: ThemeManifest = {
  id: "default",
  name: "Codex 默认",
  description: "恢复 Codex 官方默认外观",
  author: "Codex Theme Switcher",
  version: "1.0.0",
};

const __dirname = path.dirname(fileURLToPath(import.meta.url));

function themesRoot(): string {
  const envRoot = process.env.CODEX_THEMES_DIR;
  if (envRoot) return path.resolve(envRoot);
  // dist/core/themes.js -> ../../themes (also works for src/core/themes.ts during dev)
  return path.resolve(__dirname, "..", "..", "themes");
}

/** User-created themes live outside the install tree so they survive updates. */
export function userThemesRoot(): string {
  const local = process.env.LOCALAPPDATA ?? path.join(process.env.USERPROFILE ?? "", "AppData", "Local");
  return path.join(local, "CodexThemeSwitcher", "user-themes");
}

async function listIdsIn(root: string, skip: Set<string>): Promise<string[]> {
  const ids: string[] = [];
  try {
    const entries = await fs.readdir(root, { withFileTypes: true });
    for (const entry of entries) {
      if (entry.isDirectory() && !skip.has(entry.name)) {
        try {
          await fs.access(path.join(root, entry.name, "theme.json"));
          ids.push(entry.name);
        } catch {
          // skip directories without theme.json
        }
      }
    }
  } catch {
    // dir may not exist
  }
  return ids;
}

/** Locate a theme directory: user themes shadow builtin themes. */
function themeDir(id: string): string {
  return path.join(themesRoot(), id);
}

async function themeDirResolved(id: string): Promise<string> {
  const userDir = path.join(userThemesRoot(), id);
  try {
    await fs.access(path.join(userDir, "theme.json"));
    return userDir;
  } catch {
    return themeDir(id);
  }
}

export async function listThemeIds(): Promise<string[]> {
  const builtin = await listIdsIn(themesRoot(), new Set(["default"]));
  const custom = await listIdsIn(userThemesRoot(), new Set());
  return ["default", ...builtin, ...custom.filter((id) => !builtin.includes(id))];
}

export async function loadTheme(id: string): Promise<ThemePack> {
  const dir = await themeDirResolved(id);

  if (id === "default") {
    // Prefer the on-disk manifest (it carries the terminal scheme); fall back
    // to the built-in manifest when the themes directory is unavailable.
    try {
      const raw = await fs.readFile(path.join(dir, "theme.json"), "utf8");
      const manifest = JSON.parse(raw) as ThemeManifest;
      return { id: "default", dir, manifest };
    } catch {
      return { id: "default", dir: "", manifest: DEFAULT_THEME };
    }
  }

  const manifestPath = path.join(dir, "theme.json");
  let manifest: ThemeManifest;
  try {
    const raw = await fs.readFile(manifestPath, "utf8");
    manifest = JSON.parse(raw) as ThemeManifest;
  } catch (error) {
    throw new Error(`Failed to load theme "${id}": ${(error as Error).message}`);
  }

  const [cssRaw, injectJsRaw, artBase64, artMime] = await Promise.all([
    readOptionalFile(path.join(dir, "theme.css")),
    readOptionalFile(path.join(dir, "inject.js")),
    readArtAsBase64(dir),
    Promise.resolve("image/png"),
  ]);

  const css = cssRaw?.replaceAll("{{id}}", id);
  const injectJs = injectJsRaw?.replaceAll("{{id}}", id);

  return {
    id,
    dir,
    manifest,
    css: css ?? undefined,
    injectJs: injectJs ?? undefined,
    artBase64: artBase64 ?? undefined,
    artMime: artBase64 ? artMime : undefined,
  };
}

async function readOptionalFile(filePath: string): Promise<string | undefined> {
  try {
    return await fs.readFile(filePath, "utf8");
  } catch {
    return undefined;
  }
}

async function readArtAsBase64(dir: string): Promise<string | undefined> {
  for (const name of ["art.png", "art.jpg", "art.jpeg", "art.webp"]) {
    const filePath = path.join(dir, name);
    try {
      const data = await fs.readFile(filePath);
      return data.toString("base64");
    } catch {
      // try next extension
    }
  }
  return undefined;
}

export function defaultTheme(): ThemePack {
  return {
    id: "default",
    dir: "",
    manifest: DEFAULT_THEME,
  };
}

/**
 * Build a generic, app-agnostic CSS skin from the manifest palette.
 * Used for desktop targets other than chatgpt-desktop (which keeps its
 * hand-written theme.css with Codex-specific selectors). The skin only
 * relies on a root class plus CSS variables, so it works in any Electron
 * renderer without knowing private class names.
 *
 * Most Electron apps cover <body> with opaque root containers, so targets
 * layer target-specific extraCss to make those containers transparent and let
 * this background show through.
 *
 * Design: the character art IS the page background (full-bleed, right-side
 * focus), with a readability scrim that fades from strong over the text zone
 * (left) to light over the art zone (right). No corner watermark, no glow
 * overlay — one coherent full-page composition.
 */
export function buildGenericCss(theme: ThemePack): string {
  const id = theme.id;
  const preview = theme.manifest.preview ?? { accent: "#6366f1", surface: "#f4f6f8", ink: "#334155" };
  const chrome = theme.manifest.desktop?.appearanceLightChromeTheme;
  const accent = chrome?.accent ?? preview.accent;
  const surface = chrome?.surface ?? preview.surface;
  const ink = chrome?.ink ?? preview.ink;
  const diffAdded = chrome?.semanticColors?.diffAdded ?? "#3fb950";
  const diffRemoved = chrome?.semanticColors?.diffRemoved ?? "#f85149";

  return `/* Generic autoflows skin for theme "${id}" (generated at load time). */
html.autoflows-theme-${id} {
  --autoflows-accent: ${accent};
  --autoflows-surface: ${surface};
  --autoflows-ink: ${ink};
  --autoflows-diff-added: ${diffAdded};
  --autoflows-diff-removed: ${diffRemoved};
}

html.autoflows-theme-${id} body {
  background: ${fullBleedBackground(theme)} !important;
  background-attachment: fixed !important;
  color: ${ink} !important;
  caret-color: ${accent} !important;
}

html.autoflows-theme-${id} a,
html.autoflows-theme-${id} [data-autoflows-accent] {
  color: ${accent} !important;
}

html.autoflows-theme-${id} ::selection {
  background: color-mix(in srgb, ${accent} 32%, transparent) !important;
}

html.autoflows-theme-${id} * {
  scrollbar-color: color-mix(in srgb, ${accent} 45%, transparent) transparent;
}
`;
}

/**
 * The layered full-page background: readability scrim over character art over
 * theme gradient. The scrim is strong where text lives (left) and light where
 * the character stands (right), keeping the UI readable while the art stays
 * clearly visible.
 */
export function fullBleedBackground(theme: ThemePack, opts?: { deep?: boolean }): string {
  const preview = theme.manifest.preview ?? { accent: "#6366f1", surface: "#f4f6f8", ink: "#334155" };
  const chrome = theme.manifest.desktop?.appearanceLightChromeTheme;
  const accent = chrome?.accent ?? preview.accent;
  const surface = chrome?.surface ?? preview.surface;
  const art = theme.artBase64
    ? `url("data:${theme.artMime ?? "image/png"};base64,${theme.artBase64}") no-repeat right center / cover`
    : undefined;

  if (opts?.deep) {
    // Deep variant: dark navy scrim so pale character art reads as a rich,
    // atmospheric backdrop instead of a washed-out white page.
    const deep = `color-mix(in srgb, ${accent} 22%, #0a1424)`;
    const scrim = `linear-gradient(105deg, rgba(7, 12, 24, 0.95) 0%, color-mix(in srgb, ${deep} 84%, transparent) 50%, color-mix(in srgb, ${deep} 38%, transparent) 100%)`;
    const base = `linear-gradient(150deg, #0a1424 0%, color-mix(in srgb, ${accent} 28%, #0a1424) 100%)`;
    return art ? `${scrim}, ${art}, ${base}` : base;
  }

  const scrim = `linear-gradient(105deg, color-mix(in srgb, ${surface} 93%, transparent) 0%, color-mix(in srgb, ${surface} 80%, transparent) 52%, color-mix(in srgb, ${surface} 34%, transparent) 100%)`;
  const base = `linear-gradient(150deg, ${surface} 0%, color-mix(in srgb, ${surface} 84%, ${accent}) 100%)`;
  return art ? `${scrim}, ${art}, ${base}` : base;
}

/** Resolve the terminal background image (if any) to an absolute path. */
export function terminalArtPath(theme: ThemePack): string | undefined {
  const image = theme.manifest.terminal?.backgroundImage;
  if (!image || !theme.dir) return undefined;
  return path.resolve(theme.dir, image);
}

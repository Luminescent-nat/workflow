import fs from "node:fs/promises";
import path from "node:path";
import { terminalArtPath } from "../themes.js";
import type { TerminalColorScheme, ThemePack } from "../types.js";
import type { CliDescriptor, TerminalAdapter, TerminalAdapterStatus, TerminalApplyResult } from "./types.js";

/**
 * iTerm2 Dynamic Profile generator.
 *
 * NOTE: this development machine runs Windows, so the generated profile has
 * NOT been tested against a real iTerm2 installation. The key layout follows
 * Apple's documented Dynamic Profile format; verify on macOS before relying
 * on it. Output goes to an export directory (not the live
 * ~/Library/Application Support/iTerm2/DynamicProfiles location).
 */

interface ItermColor {
  "Red Component": number;
  "Green Component": number;
  "Blue Component": number;
  "Alpha Component": number;
  "Color Space": string;
}

function itermColor(hex: string): ItermColor {
  const h = hex.replace("#", "");
  return {
    "Red Component": parseInt(h.slice(0, 2), 16) / 255,
    "Green Component": parseInt(h.slice(2, 4), 16) / 255,
    "Blue Component": parseInt(h.slice(4, 6), 16) / 255,
    "Alpha Component": 1,
    "Color Space": "sRGB",
  };
}

const ANSI_KEY: Record<string, number> = {
  black: 0, red: 1, green: 2, yellow: 3, blue: 4, purple: 5, cyan: 6, white: 7,
  brightBlack: 8, brightRed: 9, brightGreen: 10, brightYellow: 11,
  brightBlue: 12, brightPurple: 13, brightCyan: 14, brightWhite: 15,
};

export function buildItermProfile(theme: ThemePack, cli: CliDescriptor): Record<string, unknown> {
  const scheme = theme.manifest.terminal?.scheme;
  if (!scheme) throw new Error(`Theme "${theme.id}" has no terminal scheme.`);

  const profile: Record<string, unknown> = {
    Name: `${cli.displayName} · ${theme.manifest.name}`,
    Guid: `autoflows-${cli.id}-${theme.id}`,
    "Custom Command": "Yes",
    Command: cli.commandPath ?? cli.command,
    "Background Color": itermColor(scheme.background),
    "Foreground Color": itermColor(scheme.foreground),
    "Cursor Color": itermColor(scheme.cursorColor),
    "Selection Color": itermColor(scheme.selectionBackground),
    // Readability hard rule: blend stays low so text stays readable.
    Blend: 0.15,
  };
  for (const [slot, index] of Object.entries(ANSI_KEY)) {
    profile[`Ansi ${index} Color`] = itermColor(scheme[slot as keyof TerminalColorScheme] as string);
  }
  const art = terminalArtPath(theme);
  if (art) {
    profile["Background Image Location"] = art;
  }
  return profile;
}

export async function writeItermProfile(theme: ThemePack, cli: CliDescriptor, dir: string): Promise<string> {
  const doc = { Profiles: [buildItermProfile(theme, cli)] };
  await fs.mkdir(dir, { recursive: true });
  const filePath = path.join(dir, `autoflows-${cli.id}-${theme.id}.iterm2.json`);
  await fs.writeFile(filePath, JSON.stringify(doc, null, 2), "utf8");
  return filePath;
}

export const iterm2Adapter: TerminalAdapter = {
  id: "iterm2",

  async detect(): Promise<TerminalAdapterStatus> {
    // macOS-only adapter; always "available" as a code generator.
    return { available: process.platform === "darwin", detail: "untested on this machine (Windows dev box)" };
  },

  async apply(theme: ThemePack, cli: CliDescriptor): Promise<TerminalApplyResult> {
    // iTerm2 apply is export-only on non-macOS machines.
    const dir = path.join(process.cwd(), "exports", "iterm2");
    await writeItermProfile(theme, cli, dir);
    return { ok: true, adapter: "iterm2", themeId: theme.id, exportDir: dir };
  },

  async remove(themeId: string): Promise<TerminalApplyResult> {
    // Dynamic Profiles live outside our state; nothing managed to remove.
    return { ok: true, adapter: "iterm2", themeId };
  },
};

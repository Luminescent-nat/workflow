import { execFile } from "node:child_process";
import fs from "node:fs/promises";
import { promisify } from "node:util";
import { clearTargetState, readTargetState, writeTargetState } from "../state.js";
import { exportTerminalTheme } from "../terminal/export.js";
import type { CliDescriptor } from "../terminal/types.js";
import { deriveProfileGuid, locateSettings, schemeNameFor, windowsTerminalAdapter } from "../terminal/windows-terminal.js";
import type { SkinTarget, TargetApplyOptions, TargetStatus, ThemePack } from "../types.js";

const execFileAsync = promisify(execFile);

async function resolveCommand(command: string): Promise<string | null> {
  const resolver = process.platform === "win32" ? "where" : "which";
  try {
    const { stdout } = await execFileAsync(resolver, [command]);
    const first = stdout.split(/\r?\n/).map((line) => line.trim()).find(Boolean);
    return first ?? null;
  } catch {
    return null;
  }
}

export interface CliTargetConfig {
  id: string;
  displayName: string;
  cliName: string;
  command: string;
}

/** CLI target: skins the terminal profile (Windows Terminal / export). */
export function makeCliTarget(config: CliTargetConfig): SkinTarget {
  const { id, displayName } = config;

  async function cliDescriptor(): Promise<CliDescriptor> {
    const commandPath = await resolveCommand(config.command);
    return {
      id,
      displayName: config.cliName,
      command: config.command,
      commandPath: commandPath ?? undefined,
    };
  }

  return {
    id,
    kind: "cli",
    displayName,

    async detect(): Promise<TargetStatus> {
      const commandPath = await resolveCommand(config.command);
      const wt = await windowsTerminalAdapter.detect();
      const state = await readTargetState(id);
      const parts: string[] = [];
      parts.push(commandPath ? `cli: ${commandPath}` : `command "${config.command}" not found on PATH`);
      parts.push(wt.available ? `wt: ${wt.detail}` : "Windows Terminal not found (use --export)");
      return {
        id,
        kind: "cli",
        displayName,
        installed: commandPath !== null,
        detail: parts.join("; "),
        currentTheme: state?.themeId,
      };
    },

    async apply(theme: ThemePack, options: TargetApplyOptions = {}): Promise<unknown> {
      if (theme.id === "default") {
        return this.remove();
      }
      if (!theme.manifest.terminal?.scheme) {
        throw new Error(`Theme "${theme.id}" has no terminal scheme.`);
      }
      const cli = await cliDescriptor();
      if (!cli.commandPath) {
        throw new Error(`Command "${config.command}" not found on PATH; cannot build a profile for ${displayName}.`);
      }

      const result = options.exportDir
        ? await exportTerminalTheme(theme, cli, options.exportDir)
        : await windowsTerminalAdapter.apply(theme, cli);

      await writeTargetState(id, {
        themeId: theme.id,
        appliedAt: new Date().toISOString(),
        detail: result as unknown as Record<string, unknown>,
      });
      return { ...result, target: id };
    },

    async remove(): Promise<unknown> {
      const state = await readTargetState(id);
      if (!state?.themeId) {
        return { ok: true, target: id, removed: null };
      }
      const cli = await cliDescriptor();
      const result = await windowsTerminalAdapter.remove(state.themeId, cli);
      await clearTargetState(id);
      return { ...result, target: id, removed: state.themeId };
    },

    async verify(): Promise<unknown> {
      const state = await readTargetState(id);
      if (!state?.themeId) throw new Error(`No theme applied on target ${id}.`);
      const settingsPath = await locateSettings();
      if (!settingsPath) throw new Error("Windows Terminal settings.json not found.");
      const settings = JSON.parse(await fs.readFile(settingsPath, "utf8")) as {
        schemes?: Array<{ name: string }>;
        profiles?: { list?: Array<{ guid: string }> };
      };
      const schemeName = schemeNameFor(state.themeId);
      const profileGuid = deriveProfileGuid(state.themeId, id);
      const schemePresent = Boolean(settings.schemes?.some((s) => s.name === schemeName));
      const profilePresent = Boolean(settings.profiles?.list?.some((p) => p.guid === profileGuid));
      return {
        target: id,
        themeId: state.themeId,
        verified: { pass: schemePresent && profilePresent, schemePresent, profilePresent, settingsPath },
      };
    },
  };
}

import type { ThemePack } from "../types.js";

/** Describes a CLI program that can receive a terminal profile skin. */
export interface CliDescriptor {
  /** Target id, e.g. "codex-cli". */
  id: string;
  /** Human label used in the generated profile name, e.g. "Codex CLI". */
  displayName: string;
  /** Executable command name, e.g. "codex". */
  command: string;
  /** Absolute path resolved during detection (preferred over command). */
  commandPath?: string;
}

export interface TerminalAdapterStatus {
  available: boolean;
  detail?: string;
}

export interface TerminalApplyResult {
  ok: boolean;
  adapter: string;
  themeId: string;
  schemeName?: string;
  profileGuid?: string;
  settingsPath?: string;
  backupPath?: string;
  exportDir?: string;
}

export interface TerminalAdapter {
  id: string;
  detect(): Promise<TerminalAdapterStatus>;
  apply(theme: ThemePack, cli: CliDescriptor): Promise<TerminalApplyResult>;
  remove(themeId: string, cli: CliDescriptor): Promise<TerminalApplyResult>;
}

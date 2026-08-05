import fs from "node:fs/promises";
import path from "node:path";
import os from "node:os";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import type { ThemeState } from "./types.js";
import { powershellExe } from "./powershell.js";

const execFileAsync = promisify(execFile);

const STATE_DIR = path.join(os.homedir(), "AppData", "Local", "CodexThemeSwitcher");
const STATE_PATH = path.join(STATE_DIR, "state.json");
const TARGETS_DIR = path.join(STATE_DIR, "targets");
const LOG_PATH = path.join(STATE_DIR, "injector.log");
const ERROR_LOG_PATH = path.join(STATE_DIR, "injector-error.log");
const ORPHAN_SCAN_MARKER = path.join(STATE_DIR, "orphan-scan-v1");

export async function readState(): Promise<ThemeState | null> {
  try {
    const raw = await fs.readFile(STATE_PATH, "utf8");
    return JSON.parse(raw) as ThemeState;
  } catch {
    return null;
  }
}

export async function writeState(state: ThemeState): Promise<void> {
  await fs.mkdir(STATE_DIR, { recursive: true });
  await fs.writeFile(STATE_PATH, JSON.stringify(state, null, 2), "utf8");
}

export async function clearState(): Promise<void> {
  try {
    await fs.unlink(STATE_PATH);
  } catch {
    // ignore
  }
}

// ---------------------------------------------------------------------------
// Per-target state (targets/<targetId>.json). The legacy state.json belongs to
// the chatgpt-desktop target and stays readable for backward compatibility.
// ---------------------------------------------------------------------------

export interface TargetState {
  themeId: string;
  appliedAt: string;
  port?: number;
  injectorPid?: number;
  detail?: Record<string, unknown>;
}

function targetStatePath(targetId: string): string {
  return path.join(TARGETS_DIR, `${targetId}.json`);
}

export async function readTargetState(targetId: string): Promise<TargetState | null> {
  try {
    const raw = await fs.readFile(targetStatePath(targetId), "utf8");
    return JSON.parse(raw) as TargetState;
  } catch {
    if (targetId === "chatgpt-desktop" || targetId === "codex-desktop") {
      const legacy = await readState();
      if (legacy) {
        return { themeId: legacy.themeId, appliedAt: legacy.startedAt, port: legacy.port };
      }
    }
    return null;
  }
}

export async function writeTargetState(targetId: string, state: TargetState): Promise<void> {
  await fs.mkdir(TARGETS_DIR, { recursive: true });
  await fs.writeFile(targetStatePath(targetId), JSON.stringify(state, null, 2), "utf8");
}

export async function clearTargetState(targetId: string): Promise<void> {
  try {
    await fs.unlink(targetStatePath(targetId));
  } catch {
    // ignore
  }
}

export async function stopDaemon(): Promise<void> {
  const state = await readState();
  if (state?.injectorPid) {
    try {
      process.kill(state.injectorPid, "SIGTERM");
    } catch {
      // ignore
    }
  }
  await stopOrphanDaemons();
  await clearState();
}

async function stopOrphanDaemons(): Promise<void> {
  if (process.platform !== "win32") return;
  try {
    await fs.access(ORPHAN_SCAN_MARKER);
    return;
  } catch {}
  const script = `$selfPid = ${process.pid}; Get-CimInstance Win32_Process -Filter "Name = 'node.exe'" -ErrorAction SilentlyContinue | Where-Object { $_.ProcessId -ne $selfPid -and $_.CommandLine -match 'cli\\.js"?\\s+daemon\\s+genshin-' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }`;
  try {
    await execFileAsync(powershellExe(), ["-NoProfile", "-NonInteractive", "-Command", script], {
      windowsHide: true,
    });
    await fs.mkdir(STATE_DIR, { recursive: true });
    await fs.writeFile(ORPHAN_SCAN_MARKER, "1", "utf8");
  } catch {}
}

export function getLogPaths(): { stdout: string; stderr: string } {
  return { stdout: LOG_PATH, stderr: ERROR_LOG_PATH };
}

export async function ensureStateDir(): Promise<void> {
  await fs.mkdir(STATE_DIR, { recursive: true });
}

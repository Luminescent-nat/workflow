import fs from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { spawn, execFile } from "node:child_process";
import { promisify } from "node:util";
import {
  applyGenericToSession,
  CdpSession,
  removeGenericFromSession,
  verifyGenericSession,
  waitForTargets,
} from "../injector.js";
import { powershellExe } from "../powershell.js";
import {
  clearTargetState,
  ensureStateDir,
  getLogPaths,
  readTargetState,
  writeTargetState,
} from "../state.js";
import { buildGenericCss } from "../themes.js";
import type { SkinTarget, TargetApplyOptions, TargetStatus, ThemePack } from "../types.js";

const execFileAsync = promisify(execFile);
const __dirname = path.dirname(fileURLToPath(import.meta.url));

export type { SkinTarget };

export interface ElectronCdpTargetConfig {
  id: string;
  displayName: string;
  /** Process base name used with Get-Process (e.g. "Kimi"). */
  processName: string;
  /** Default CDP port for this target (must differ per target). */
  defaultPort: number;
  /** Locate the app executable; null means not found. */
  findExe(): Promise<string | null>;
  /** Extra hint reported by detect() when the exe is missing. */
  installHint?: string;
  /**
   * Optional target-specific CSS appended after the generic skin, for apps
   * whose opaque root containers hide the generic body-level styling
   * (e.g. Kimi's `.page` / `.main-pane`). Parameterized by the theme palette.
   */
  extraCss?: (theme: ThemePack) => string;
}

async function testDebugPort(port: number): Promise<boolean> {
  try {
    const response = await fetch(`http://127.0.0.1:${port}/json/list`);
    if (!response.ok) return false;
    const targets = (await response.json()) as Array<{ type: string }>;
    return targets.some((t) => t.type === "page");
  } catch {
    return false;
  }
}

async function findRunningProcesses(processName: string): Promise<number[]> {
  if (process.platform !== "win32") return [];
  try {
    const { stdout } = await execFileAsync(powershellExe(), [
      "-NoProfile",
      "-Command",
      `Get-Process -Name '${processName}' -ErrorAction SilentlyContinue | Select-Object Id | ConvertTo-Json -Compress`,
    ]);
    const trimmed = stdout.trim();
    if (!trimmed || trimmed === "null") return [];
    const parsed = JSON.parse(trimmed) as Array<{ Id: number }> | { Id: number };
    return (Array.isArray(parsed) ? parsed : [parsed]).map((p) => p.Id);
  } catch {
    return [];
  }
}

async function killProcesses(processName: string): Promise<void> {
  const pids = await findRunningProcesses(processName);
  for (const pid of pids) {
    try {
      process.kill(pid, "SIGTERM");
    } catch {
      // ignore
    }
  }
  await new Promise((resolve) => setTimeout(resolve, 2000));
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

/** Spawn the navigation watchdog daemon for a generic desktop target. */
async function startDaemon(targetId: string, themeId: string, port: number): Promise<number | undefined> {
  const node = process.execPath;
  const script = path.resolve(__dirname, "..", "..", "cli.js");
  const { stdout, stderr } = getLogPaths();
  await ensureStateDir();
  const out = await fs.open(stdout, "a");
  const err = await fs.open(stderr, "a");
  try {
    const child = spawn(node, [script, "daemon", themeId, "--target", targetId, "--port", String(port)], {
      detached: true,
      stdio: ["ignore", out.fd, err.fd],
      windowsHide: true,
    });
    child.unref();
    return child.pid;
  } finally {
    await out.close();
    await err.close();
  }
}

/**
 * Generic Electron desktop target: launch the app with a CDP debug port
 * (or reuse an existing one) and inject the generated generic CSS skin.
 */
export function makeElectronCdpTarget(config: ElectronCdpTargetConfig): SkinTarget {
  const { id, displayName, processName, defaultPort } = config;

  async function status(): Promise<TargetStatus> {
    const exe = await config.findExe();
    const state = await readTargetState(id);
    return {
      id,
      kind: "desktop",
      displayName,
      installed: exe !== null,
      detail: exe ?? config.installHint ?? "executable not found",
      currentTheme: state?.themeId,
    };
  }

  async function ensureDebuggable(port: number, restartIfNeeded: boolean, timeoutMs: number): Promise<void> {
    if (await testDebugPort(port)) return; // reuse an existing debug session

    const running = await findRunningProcesses(processName);
    if (running.length > 0 && !restartIfNeeded) {
      throw new Error(
        `${displayName} is already running without a debug port on ${port}. ` +
          `Close it and retry, or pass --restart-if-needed to restart it automatically.`,
      );
    }
    if (running.length > 0) {
      await killProcesses(processName);
    }

    const exe = await config.findExe();
    if (!exe) {
      throw new Error(`${displayName} executable not found. ${config.installHint ?? ""}`.trim());
    }

    const child = spawn(exe, [`--remote-debugging-port=${port}`], {
      detached: true,
      stdio: "ignore",
      windowsHide: true,
    });
    child.unref();

    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      if (await testDebugPort(port)) return;
      await sleep(400);
    }
    throw new Error(`${displayName} did not expose CDP on port ${port} within ${timeoutMs}ms.`);
  }

  return {
    id,
    kind: "desktop",
    displayName,
    debugPort: defaultPort,

    detect: status,

    extraCss: config.extraCss,

    async apply(theme: ThemePack, options: TargetApplyOptions = {}): Promise<unknown> {
      if (theme.id === "default") {
        return this.remove();
      }
      const port = options.port ?? defaultPort;
      const timeoutMs = options.timeoutMs ?? 30000;

      await ensureDebuggable(port, options.restartIfNeeded ?? false, timeoutMs);

      const css = buildGenericCss(theme) + (config.extraCss?.(theme) ?? "");
      // Accept any page target — Electron apps use file://, https://, app://, etc.
      const targets = await waitForTargets(port, timeoutMs, "");
      let injected = 0;
      for (const target of targets) {
        const session = await new CdpSession(target).open();
        try {
          await applyGenericToSession(session, theme, css);
          injected++;
        } finally {
          session.close();
        }
      }

      await sleep(600);
      let verified: unknown = null;
      try {
        const verifyTargets = await waitForTargets(port, 5000, "");
        for (const target of verifyTargets) {
          const session = await new CdpSession(target).open();
          try {
            const result = await verifyGenericSession(session, theme.id);
            if ((result as { pass: boolean }).pass) {
              verified = result;
              break;
            }
            verified = verified ?? result;
          } finally {
            session.close();
          }
        }
      } catch {
        // verification is best-effort for generic targets
      }

      // Stop any previous watchdog before starting a new one.
      const previous = await readTargetState(id);
      if (previous?.injectorPid) {
        try {
          process.kill(previous.injectorPid, "SIGTERM");
        } catch {
          // already gone
        }
      }
      const injectorPid = await startDaemon(id, theme.id, port);

      await writeTargetState(id, {
        themeId: theme.id,
        appliedAt: new Date().toISOString(),
        port,
        injectorPid,
        detail: { injected, verified },
      });

      return { ok: true, target: id, themeId: theme.id, port, injected, verified };
    },

    async remove(): Promise<unknown> {
      const state = await readTargetState(id);
      if (state?.injectorPid) {
        try {
          process.kill(state.injectorPid, "SIGTERM");
        } catch {
          // already gone
        }
      }
      const port = state?.port ?? defaultPort;
      let removed = false;
      try {
        const targets = await waitForTargets(port, 5000, "");
        for (const target of targets) {
          const session = await new CdpSession(target).open();
          try {
            await removeGenericFromSession(session);
            removed = true;
          } finally {
            session.close();
          }
        }
      } catch {
        // app not running — nothing to clean up in the renderer
      }
      await clearTargetState(id);
      return { ok: true, target: id, removed: state?.themeId ?? null, rendererCleaned: removed };
    },

    async verify(): Promise<unknown> {
      const state = await readTargetState(id);
      if (!state) throw new Error(`No theme applied on target ${id}.`);
      const port = state.port ?? defaultPort;
      const targets = await waitForTargets(port, 10000, "");
      let result: unknown = null;
      for (const target of targets) {
        const session = await new CdpSession(target).open();
        try {
          result = await verifyGenericSession(session, state.themeId);
          if ((result as { pass: boolean }).pass) break;
        } finally {
          session.close();
        }
      }
      return { target: id, themeId: state.themeId, verified: result };
    },
  };
}

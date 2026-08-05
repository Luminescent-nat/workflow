import { execFile, spawn } from "node:child_process";
import fs from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { applyThemeConfig } from "../config-patcher.js";
import { ensureCodexRunning } from "../codex-launcher.js";
import {
  applyToSession,
  CdpSession,
  removeFromSession,
  verifySession,
  waitForTargets,
  waitForVerifiedSession,
} from "../injector.js";
import { powershellExe } from "../powershell.js";
import {
  clearState,
  ensureStateDir,
  getLogPaths,
  readState,
  stopDaemon,
  writeState,
} from "../state.js";
import type { SkinTarget, TargetApplyOptions, TargetStatus, ThemePack, VerifyResult } from "../types.js";

const execFileAsync = promisify(execFile);
const __dirname = path.dirname(fileURLToPath(import.meta.url));

/** Store package names: the app was renamed from Codex to ChatGPT. */
const PACKAGE_NAMES = ["OpenAI.Codex", "OpenAI.ChatGPT-Desktop"];

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function detectInstallLocation(): Promise<string | null> {
  if (process.platform !== "win32") return null;
  for (const packageName of PACKAGE_NAMES) {
    try {
      const { stdout } = await execFileAsync(powershellExe(), [
        "-NoProfile",
        "-Command",
        `(Get-AppxPackage ${packageName} | Sort-Object Version -Descending | Select-Object -First 1).InstallLocation`,
      ]);
      const location = stdout.trim();
      if (location) return location;
    } catch {
      // try next package name
    }
  }
  return null;
}

async function startDaemon(theme: ThemePack, port: number, profilePath: string): Promise<void> {
  const node = process.execPath;
  const script = path.resolve(__dirname, "..", "..", "cli.js");
  const args = [script, "daemon", theme.id, "--port", String(port)];
  if (profilePath) args.push("--profile", profilePath);
  const { stdout, stderr } = getLogPaths();
  await ensureStateDir();
  const out = await fs.open(stdout, "a");
  const err = await fs.open(stderr, "a");
  const child = spawn(node, args, {
    detached: true,
    stdio: ["ignore", out.fd, err.fd],
    windowsHide: true,
  });
  child.unref();
  await writeState({
    themeId: theme.id,
    port,
    injectorPid: child.pid,
    startedAt: new Date().toISOString(),
    profilePath: profilePath || undefined,
  });
}

/**
 * ChatGPT desktop (formerly Codex desktop). Behavior is unchanged from the
 * original codex-theme-switcher flow: config.toml patch + CDP injection of
 * the theme pack's hand-written CSS, plus a watchdog daemon.
 */
export const chatgptDesktopTarget: SkinTarget = {
  id: "chatgpt-desktop",
  kind: "desktop",
  displayName: "ChatGPT 桌面版",
  debugPort: 9335,

  async detect(): Promise<TargetStatus> {
    const location = await detectInstallLocation();
    const state = await readState();
    return {
      id: "chatgpt-desktop",
      kind: "desktop",
      displayName: "ChatGPT 桌面版",
      installed: location !== null,
      detail: location ?? "Appx package OpenAI.Codex / OpenAI.ChatGPT-Desktop not found",
      currentTheme: state?.themeId,
    };
  },

  async apply(theme: ThemePack, options: TargetApplyOptions = {}): Promise<unknown> {
    const port = options.port ?? 9335;
    const timeoutMs = options.timeoutMs ?? 30000;
    const profilePath = options.profilePath ?? "";

    if (theme.id === "default") {
      return this.remove();
    }

    await stopDaemon();
    await applyThemeConfig(theme);

    const launchResult = await ensureCodexRunning({
      port,
      restartExisting: options.restartExisting ?? false,
      restartIfNeeded: options.restartIfNeeded ?? false,
      profilePath,
      timeoutMs,
    });
    console.error(`[codex-theme] Codex ${launchResult.alreadyRunning ? "already running" : "started"} on port ${port}`);

    const targets = await waitForTargets(port, timeoutMs);
    for (const target of targets) {
      const session = await new CdpSession(target).open();
      try {
        await applyToSession(session, theme);
      } finally {
        session.close();
      }
    }

    await sleep(800);
    const verifyTargets = await waitForTargets(port, timeoutMs);
    let verified: VerifyResult | undefined;
    for (const target of verifyTargets) {
      const session = await new CdpSession(target).open();
      try {
        verified = await waitForVerifiedSession(session, theme.id, timeoutMs);
      } finally {
        session.close();
      }
    }

    if (!verified?.pass) {
      console.error("[codex-theme] Warning: verification did not pass.", verified);
    }

    await startDaemon(theme, port, profilePath);

    return { ok: true, themeId: theme.id, port, verified };
  },

  async remove(): Promise<unknown> {
    const state = await readState();
    const activeThemeId = state?.themeId;
    const port = state?.port ?? 9335;

    await stopDaemon();

    try {
      const targets = await waitForTargets(port, 5000);
      for (const target of targets) {
        const session = await new CdpSession(target).open();
        try {
          await removeFromSession(session, activeThemeId ?? "unknown");
        } finally {
          session.close();
        }
      }
    } catch {
      // ignore if the app is not running
    }

    let configRestored = false;
    try {
      const { restoreBackup } = await import("../config-patcher.js");
      await restoreBackup();
      configRestored = true;
    } catch {
      // No backup available; nothing to restore.
    }

    await clearState();
    return { ok: true, removed: activeThemeId ?? null, configRestored };
  },

  async verify(): Promise<unknown> {
    const state = await readState();
    const themeId = state?.themeId;
    if (!themeId) throw new Error("No active theme.");
    const port = state?.port ?? 9335;
    const targets = await waitForTargets(port, 30000);
    let verified: VerifyResult | undefined;
    for (const target of targets) {
      const session = await new CdpSession(target).open();
      try {
        verified = await verifySession(session, themeId);
      } finally {
        session.close();
      }
    }
    return { themeId, verified };
  },
};

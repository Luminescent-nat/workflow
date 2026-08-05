#!/usr/bin/env node
import path from "node:path";
import os from "node:os";
import { fileURLToPath } from "node:url";
import { captureScreenshot, CdpSession, verifySession, waitForTargets } from "./core/injector.js";
import { readState, readTargetState } from "./core/state.js";
import { defaultTheme, listThemeIds, loadTheme } from "./core/themes.js";
import { DEFAULT_TARGET_ID, listTargets, resolveTarget } from "./core/targets/index.js";
import type { SkinTarget, VerifyResult } from "./core/types.js";

const __dirname = path.dirname(fileURLToPath(import.meta.url));

function parseArgs(argv: string[]) {
  const args = {
    command: argv[0] ?? "help",
    themeId: "",
    target: "",
    exportDir: "",
    imagePath: "",
    accent: "",
    port: 9335,
    portExplicit: false,
    restartExisting: false,
    restartIfNeeded: false,
    profilePath: "",
    screenshot: "",
    timeoutMs: 30000,
  };
  for (let i = 1; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--port") {
      args.port = Number(argv[++i]);
      args.portExplicit = true;
    }
    else if (arg === "--target") args.target = argv[++i];
    else if (arg === "--export") args.exportDir = argv[++i];
    else if (arg === "--image") args.imagePath = argv[++i];
    else if (arg === "--accent") args.accent = argv[++i];
    else if (arg === "--restart-existing") args.restartExisting = true;
    else if (arg === "--restart-if-needed") args.restartIfNeeded = true;
    else if (arg === "--profile") args.profilePath = argv[++i];
    else if (arg === "--screenshot") args.screenshot = argv[++i];
    else if (arg === "--timeout-ms") args.timeoutMs = Number(argv[++i]);
    else if (!args.themeId && !arg.startsWith("--")) args.themeId = arg;
  }
  return args;
}

async function cmdTargets() {
  const statuses = await Promise.all(
    listTargets().map((target) =>
      target.detect().catch((error) => ({
        id: target.id,
        kind: target.kind,
        displayName: target.displayName,
        installed: false,
        detail: `detect failed: ${(error as Error).message}`,
      })),
    ),
  );
  console.log(JSON.stringify(statuses, null, 2));
}

async function cmdList(targetId: string) {
  const ids = await listThemeIds();
  const themes = await Promise.all(ids.map((id) => loadTheme(id).catch(() => defaultTheme())));

  let target: SkinTarget | undefined;
  if (targetId) target = resolveTarget(targetId);

  console.log(JSON.stringify(
    themes.map((t) => ({
      id: t.id,
      name: t.manifest.name,
      description: t.manifest.description,
      author: t.manifest.author,
      version: t.manifest.version,
      preview: t.manifest.preview,
      ...(target?.kind === "cli"
        ? { terminal: Boolean(t.manifest.terminal?.scheme) }
        : {}),
    })),
    null,
    2,
  ));
}

async function cmdApply(args: ReturnType<typeof parseArgs>) {
  if (!args.themeId) throw new Error("Usage: apply <themeId> [--target <id>]");
  const theme = await loadTheme(args.themeId);
  const target = resolveTarget(args.target || undefined);

  const result = await target.apply(theme, {
    // Only override the target's own default port when --port was given.
    port: args.portExplicit ? args.port : undefined,
    restartExisting: args.restartExisting,
    restartIfNeeded: args.restartIfNeeded,
    profilePath: args.profilePath || undefined,
    exportDir: args.exportDir || undefined,
    timeoutMs: args.timeoutMs,
  });
  console.log(JSON.stringify(result, null, 2));
}

async function cmdRemove(args: ReturnType<typeof parseArgs>) {
  const target = resolveTarget(args.target || undefined);
  const result = await target.remove();
  console.log(JSON.stringify(result, null, 2));
}

async function cmdVerify(args: ReturnType<typeof parseArgs>) {
  const target = resolveTarget(args.target || undefined);

  if (target.id === DEFAULT_TARGET_ID) {
    // Legacy flow: Codex-specific DOM assertions plus optional screenshot.
    const state = await readState();
    const themeId = state?.themeId;
    if (!themeId) {
      console.error("[codex-theme] No active theme.");
      process.exit(1);
    }
    const targets = await waitForTargets(args.port, args.timeoutMs);
    let verified: VerifyResult | undefined;
    for (const item of targets) {
      const session = await new CdpSession(item).open();
      try {
        verified = await verifySession(session, themeId);
        if (args.screenshot) {
          await captureScreenshot(session, args.screenshot);
        }
      } finally {
        session.close();
      }
    }
    console.log(JSON.stringify({ themeId, verified }, null, 2));
    if (!verified?.pass) process.exit(2);
    return;
  }

  if (!target.verify) throw new Error(`Target ${target.id} does not support verify.`);
  const result = (await target.verify()) as { verified?: { pass?: boolean } };
  console.log(JSON.stringify(result, null, 2));
  if (result?.verified?.pass === false) process.exit(2);
}

async function cmdStatus() {
  const state = await readState();
  const ids = await listThemeIds();
  console.log(JSON.stringify({ state, availableThemes: ids }, null, 2));
}

async function cmdDaemon(themeId: string, targetId: string, port: number, portExplicit: boolean, timeoutMs: number) {
  const { runDaemon, runGenericDaemon } = await import("./daemon.js");
  const target = resolveTarget(targetId || undefined);
  if (target.id === DEFAULT_TARGET_ID) {
    await runDaemon(themeId, port, timeoutMs);
    return;
  }
  if (target.kind !== "desktop") throw new Error(`Target ${target.id} does not use an injection daemon.`);
  const state = await readTargetState(target.id);
  await runGenericDaemon(themeId, target.id, portExplicit ? port : (state?.port ?? port));
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  try {
    switch (args.command) {
      case "targets":
        await cmdTargets();
        break;
      case "list":
        await cmdList(args.target);
        break;
      case "apply":
        await cmdApply(args);
        break;
      case "remove":
        await cmdRemove(args);
        break;
      case "status":
        await cmdStatus();
        break;
      case "verify":
        await cmdVerify(args);
        break;
      case "daemon":
        if (!args.themeId) throw new Error("Usage: daemon <themeId> [--target <id>]");
        await cmdDaemon(args.themeId, args.target, args.port, args.portExplicit, args.timeoutMs);
        break;
      case "create": {
        if (!args.themeId) throw new Error("Usage: create <主题名> --image <图片路径> [--accent #rrggbb]");
        if (!args.imagePath) throw new Error("请用 --image 指定图片路径");
        const { createCustomTheme } = await import("./core/custom-theme.js");
        const result = await createCustomTheme({ name: args.themeId, imagePath: args.imagePath, accent: args.accent || undefined });
        console.log(JSON.stringify(result, null, 2));
        break;
      }
      case "delete-theme": {
        if (!args.themeId) throw new Error("Usage: delete-theme <custom-id>");
        const { deleteCustomTheme } = await import("./core/custom-theme.js");
        console.log(JSON.stringify(await deleteCustomTheme(args.themeId), null, 2));
        break;
      }
      case "shortcut": {
        // 创建带调试端口的桌面快捷方式:用该快捷方式启动应用时皮肤自动生效。
        const target = resolveTarget(args.target || undefined);
        if (target.kind !== "desktop") throw new Error("shortcut 只适用于桌面应用目标。");
        const status = await target.detect();
        if (!status.installed || !status.detail?.toLowerCase().endsWith(".exe")) {
          throw new Error(`${target.displayName} 暂不支持创建启动快捷方式(未找到 exe 路径;MSIX 打包应用请从皮肤管理页直接应用)。`);
        }
        const port = target.debugPort ?? 9335;
        const desktop = path.join(os.homedir(), "Desktop");
        const lnkPath = path.join(desktop, `${target.displayName}(皮肤).lnk`);
        const esc = (s: string) => s.replace(/'/g, "''");
        const script =
          `$s=(New-Object -ComObject WScript.Shell).CreateShortcut('${esc(lnkPath)}');` +
          `$s.TargetPath='${esc(status.detail)}';` +
          `$s.Arguments='--remote-debugging-port=${port}';` +
          `$s.WorkingDirectory='${esc(path.dirname(status.detail))}';$s.Save()`;
        const { execFile } = await import("node:child_process");
        const { promisify } = await import("node:util");
        const { powershellExe } = await import("./core/powershell.js");
        await promisify(execFile)(powershellExe(), ["-NoProfile", "-NonInteractive", "-Command", script], { windowsHide: true });
        console.log(JSON.stringify({ ok: true, target: target.id, shortcut: lnkPath, port }, null, 2));
        break;
      }
      case "help":
      default:
        console.log(`Usage:
  codex-theme targets
  codex-theme list [--target <id>]
  codex-theme apply <themeId> [--target <id>] [--export <dir>] [--port 9335] [--restart-if-needed] [--restart-existing]
  codex-theme remove [--target <id>] [--port 9335]
  codex-theme status
  codex-theme verify [--target <id>] [--port 9335] [--screenshot <path>]
  codex-theme daemon <themeId> [--port 9335]

Targets: chatgpt-desktop (alias: codex-desktop, default), kimi-work, workbuddy,
  claude-desktop, claude-code, codex-cli, kimi-cli
`);
    }
  } catch (error) {
    console.error(`[codex-theme] ${(error as Error).message}`);
    process.exit(1);
  }
}

main();

import fs from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import type { SkinTarget, TargetStatus } from "../types.js";

function localAppData(): string {
  return process.env.LOCALAPPDATA ?? path.join(os.homedir(), "AppData", "Local");
}

const CANDIDATES = [
  path.join(localAppData(), "AnthropicClaude", "claude.exe"),
  path.join(localAppData(), "AnthropicClaude", "Claude.exe"),
  path.join(localAppData(), "Programs", "claude", "Claude.exe"),
  path.join(localAppData(), "Programs", "claude-desktop", "Claude.exe"),
];

async function findClaudeExe(): Promise<string | null> {
  for (const candidate of CANDIDATES) {
    try {
      await fs.access(candidate);
      return candidate;
    } catch {
      // try next
    }
  }
  return null;
}

/**
 * Claude Desktop. Detection only for now: the app is not installed on the
 * reference machine and no injection path has been validated yet.
 */
export const claudeDesktopTarget: SkinTarget = {
  id: "claude-desktop",
  kind: "desktop",
  displayName: "Claude 桌面版",

  async detect(): Promise<TargetStatus> {
    const exe = await findClaudeExe();
    return {
      id: "claude-desktop",
      kind: "desktop",
      displayName: "Claude 桌面版",
      installed: exe !== null,
      detail: exe ?? "not_installed",
    };
  },

  async apply(): Promise<never> {
    const exe = await findClaudeExe();
    if (!exe) {
      throw new Error("Claude 桌面版未安装（未找到标准安装路径），无法应用主题。");
    }
    throw new Error("Claude 桌面版暂不支持换肤（注入路径尚未验证）。");
  },

  async remove(): Promise<unknown> {
    return { ok: true, removed: null, note: "nothing managed by this tool" };
  },
};

import type { SkinTarget } from "../types.js";
import { chatgptDesktopTarget } from "./chatgpt-desktop.js";
import { claudeDesktopTarget } from "./claude-desktop.js";
import { makeCliTarget } from "./cli-target.js";
import { kimiDesktopTarget } from "./kimi-desktop.js";
import { workbuddyTarget } from "./workbuddy.js";

const TARGET_LIST: SkinTarget[] = [
  chatgptDesktopTarget,
  kimiDesktopTarget,
  workbuddyTarget,
  claudeDesktopTarget,
  makeCliTarget({ id: "claude-code", displayName: "Claude Code (CLI)", cliName: "Claude Code", command: "claude" }),
  makeCliTarget({ id: "codex-cli", displayName: "Codex CLI", cliName: "Codex CLI", command: "codex" }),
  makeCliTarget({ id: "kimi-cli", displayName: "Kimi CLI", cliName: "Kimi CLI", command: "kimi" }),
];

/** Backward-compatible aliases; codex-desktop is the old name of the ChatGPT app. */
const ALIASES: Record<string, string> = {
  "codex-desktop": "chatgpt-desktop",
};

const REGISTRY = new Map<string, SkinTarget>();
for (const target of TARGET_LIST) {
  REGISTRY.set(target.id, target);
}
for (const [alias, id] of Object.entries(ALIASES)) {
  const target = REGISTRY.get(id);
  if (target) REGISTRY.set(alias, target);
}

export const DEFAULT_TARGET_ID = "chatgpt-desktop";

export function listTargets(): SkinTarget[] {
  return TARGET_LIST;
}

export function resolveTarget(id: string | undefined): SkinTarget {
  const target = REGISTRY.get(id ?? DEFAULT_TARGET_ID);
  if (!target) {
    throw new Error(`Unknown target "${id}". Available: ${TARGET_LIST.map((t) => t.id).join(", ")}`);
  }
  return target;
}

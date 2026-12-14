import { Compass, ShieldCheck, Terminal, CodeXml, FileText } from "lucide-react";
import type { DeliveryRun, TeamNode } from "@/ipc";
import { cliNames } from "@/components/TeamCanvas";

export const cliLabel = (node: TeamNode) =>
  node.external?.program.split(/[\\/]/).pop() || cliNames[node.agent.tool];

export function MemberIcon({ node }: { node: TeamNode }) {
  const Icon =
    node.role === "leader"
      ? Compass
      : node.role === "reviewer"
        ? ShieldCheck
        : node.agent.tool === "codex"
          ? CodeXml
          : node.agent.tool === "kimi"
            ? FileText
            : Terminal;
  return (
    <span className={`desk-icon desk-${node.role} desk-${node.agent.tool}`}>
      <Icon size={17} />
    </span>
  );
}

export const readJson = <T,>(key: string, fallback: T): T => {
  try {
    const value = localStorage.getItem(key);
    return value ? (JSON.parse(value) as T) : fallback;
  } catch {
    return fallback;
  }
};
export const writeJson = (key: string, value: unknown) => {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Storage can be unavailable in restricted webviews; the live form remains usable.
  }
};
export const removeStored = (key: string) => {
  try {
    localStorage.removeItem(key);
  } catch {
    // See writeJson: persistence is best-effort and never blocks a real IPC result.
  }
};

export const resultKey = (run: Pick<DeliveryRun, "status" | "assurance">) =>
  run.assurance ? `desk.${run.assurance}` : `delivery.status.${run.status}`;

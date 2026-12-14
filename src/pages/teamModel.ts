import type { Provider, TeamDesign, TeamNode, Tool } from "@/ipc";

/** Lay out each dependency level in a column, keeping the existing vertical order. */
export function arrangeTeam(design: TeamDesign): TeamDesign {
  const pending = new Set(design.nodes.map((n) => n.id));
  const layers: TeamNode[][] = [];
  while (pending.size) {
    const layer = design.nodes
      .filter(
        (n) =>
          pending.has(n.id) &&
          !design.edges.some((e) => e.to === n.id && pending.has(e.from)),
      )
      .sort((a, b) => a.y - b.y);
    if (!layer.length) return design;
    layers.push(layer);
    layer.forEach((n) => pending.delete(n.id));
  }
  const height = Math.max(...layers.map((l) => l.length));
  const positions = new Map(
    layers.flatMap((layer, i) =>
      layer.map(
        (n, j) =>
          [
            n.id,
            { x: 272 * i, y: 134 * (j + (height - layer.length) / 2) },
          ] as const,
      ),
    ),
  );
  return {
    ...design,
    nodes: design.nodes.map((n) => ({ ...n, ...positions.get(n.id) })),
  };
}

export function teamAgent(tool: Tool, providers: Provider[]) {
  const provider = providers.find((p) => p.tool === tool && p.active);
  return {
    tool,
    provider_id: provider?.id ?? "@local",
    model: provider?.model ?? null,
    instructions: "",
    input_price_per_million: 0,
    output_price_per_million: 0,
  };
}

export function initialTeam(
  providers: Provider[],
  t: (key: string) => string,
  directories: string[] = [],
): TeamDesign {
  const node = (
    id: string,
    role: TeamNode["role"],
    tool: Tool,
    x: number,
    y: number,
  ): TeamNode => ({
    id,
    name: t("studio." + id),
    role,
    agent: teamAgent(tool, providers),
    external: null,
    directory: "",
    x,
    y,
  });
  const nodes = [
    node("chief", "leader", "claude", 0, 67),
    node("frontend", "worker", "claude", 272, 0),
    node("backend", "worker", "codex", 272, 134),
    node("docs", "worker", "kimi", 544, 67),
    node("audit", "reviewer", "claude", 816, 67),
  ];
  const hints: Record<string, string[]> = {
    frontend: ["frontend", "web", "client", "src"],
    backend: ["backend", "server", "api", "src-tauri"],
    docs: ["docs", "documentation"],
  };
  for (const n of nodes)
    n.directory = hints[n.id]?.find((p) => directories.includes(p)) ?? "";
  return {
    nodes,
    // Documentation should describe the two actual implementations, not guess in parallel.
    edges: [
      { from: "chief", to: "frontend" },
      { from: "chief", to: "backend" },
      { from: "frontend", to: "docs" },
      { from: "backend", to: "docs" },
      { from: "docs", to: "audit" },
    ],
    verification_command: null,
    budget: {
      max_cost_usd: 5,
      max_tokens: 200000,
      max_attempts: 2,
      stage_timeout_secs: 900,
    },
  };
}

export const profiles: Record<
  string,
  { args: string[]; key_env: string; home_env: string }
> = {
  gemini: {
    args: ["--approval-mode", "auto_edit", "-p", "{prompt}"],
    key_env: "GEMINI_API_KEY",
    home_env: "",
  },
  opencode: { args: ["run", "{prompt}"], key_env: "", home_env: "" },
  aider: {
    args: [
      "--yes-always",
      "--no-auto-commits",
      "--no-git",
      "--message",
      "{prompt}",
    ],
    key_env: "",
    home_env: "",
  },
  custom: { args: [], key_env: "", home_env: "" },
};

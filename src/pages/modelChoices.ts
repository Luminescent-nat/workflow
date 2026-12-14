import type {
  ExternalCli,
  ModelProfile,
  Provider,
  TeamNode,
  TeamTool,
  Tool,
} from "@/ipc";
import { cliNames } from "@/components/TeamCanvas";
import { profiles as externalPresets } from "./teamModel";

export type Route = {
  key: string;
  tool: TeamTool;
  provider_id: string;
  label: string;
  cli: string;
  external: ExternalCli | null;
  defaultModel: string | null;
};
export type Choice = {
  route: Route;
  model: string | null;
  name: string;
  profile?: ModelProfile;
  source: "cli" | "provider" | "personal" | "default" | "current";
};

export function externalId(e: ExternalCli) {
  return JSON.stringify([e.program, e.key_env, e.key_target ?? "", e.home_env]);
}
export function routeKey(tool: string, id: string) {
  return JSON.stringify([tool, id]);
}
export function nodeRoute(n: TeamNode) {
  return routeKey(
    n.agent.tool,
    n.external ? externalId(n.external) : n.agent.provider_id,
  );
}
export function modelKey(c: Pick<Choice, "route" | "model">) {
  return JSON.stringify([c.route.key, c.model]);
}
export function routesFor(
  node: TeamNode,
  nodes: TeamNode[],
  providers: Provider[],
  localLabel: string,
): Route[] {
  const routes: Route[] = [];
  for (const tool of ["claude", "codex", "kimi"] as Tool[]) {
    for (const p of [
      { id: "@local", name: localLabel, model: null },
      ...providers.filter((p) => p.tool === tool),
    ]) {
      routes.push({
        key: routeKey(tool, p.id),
        tool,
        provider_id: p.id,
        label: p.name,
        cli: cliNames[tool],
        external: null,
        defaultModel: p.model,
      });
    }
  }
  if (node.role === "worker") {
    for (const n of [node, ...nodes]) {
      if (!n.external || routes.some((r) => r.key === nodeRoute(n))) continue;
      routes.push({
        key: nodeRoute(n),
        tool: "external",
        provider_id: externalId(n.external),
        label: n.external.key_env || localLabel,
        cli: n.external.program.split(/[\\/]/).pop() || "CLI",
        external: n.external,
        defaultModel: null,
      });
    }
  }
  return routes;
}

export function applyChoice(
  node: TeamNode,
  route: Route,
  model: string | null,
  profile?: ModelProfile,
): TeamNode {
  let external = route.external ? structuredClone(route.external) : null;
  if (
    external &&
    external.program in externalPresets &&
    external.program !== "custom"
  ) {
    external.args = external.args.filter(
      (v, i, a) =>
        v !== "{model}" && !(v === "--model" && a[i + 1] === "{model}"),
    );
    if (model)
      external.args.splice(
        external.program === "opencode" && external.args[0] === "run" ? 1 : 0,
        0,
        "--model",
        "{model}",
      );
  }
  const same = nodeRoute(node) === route.key && node.agent.model === model;
  return {
    ...node,
    external,
    agent: {
      ...node.agent,
      tool: route.tool,
      provider_id: external ? "" : route.provider_id,
      model,
      input_price_per_million: profile
        ? (profile.input_price_per_million ?? 0)
        : same
          ? node.agent.input_price_per_million
          : 0,
      output_price_per_million: profile
        ? (profile.output_price_per_million ?? 0)
        : same
          ? node.agent.output_price_per_million
          : 0,
    },
  };
}

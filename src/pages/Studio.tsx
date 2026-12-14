import { useEffect, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "react-router-dom";
import {
  ArrowRight,
  ArrowUpRight,
  Cable,
  ChevronDown,
  CircleDot,
  FolderOpen,
  GitBranch,
  History,
  Layers3,
  ListTree,
  Loader2,
  Plus,
  Save,
  Send,
  SlidersHorizontal,
  Workflow,
  X,
} from "lucide-react";
import {
  ipc,
  type DeliveryRun,
  type Provider,
  type TeamDesign,
  type TeamNode,
  type Workspace,
} from "@/ipc";
import { useI18n } from "@/i18n";
import { useToast } from "@/components/Toast";
import { TeamCanvas } from "@/components/TeamCanvas";
import ConfirmButton from "@/components/ConfirmButton";
import NodeInspector from "./NodeInspector";
import ModelLibrary from "./ModelLibrary";
import ModelRoster from "./ModelRoster";
import "@/models.css";
import { resultKey } from "./roomUtils";
import { arrangeTeam, initialTeam, teamAgent } from "./teamModel";
import "@/studio.css";

const live = (r: DeliveryRun) =>
  ["queued", "planning", "working", "verifying", "reviewing"].includes(
    r.status,
  );
type Draft = { design: TeamDesign; task: string; dirty: boolean };

function Editor({
  workspace,
  providers,
  saved,
  runs,
  scopeHints,
}: {
  workspace?: Workspace;
  providers: Provider[];
  saved?: TeamDesign | null;
  runs: DeliveryRun[];
  scopeHints: string[];
}) {
  const { t } = useI18n();
  const toast = useToast();
  const qc = useQueryClient();
  const msg = (ok: boolean, text: string) => toast.push({ ok, text });
  const draftKey = ["studio-draft", workspace?.id];
  const [restored] = useState(() => qc.getQueryData<Draft>(draftKey));
  const [design, setDesign] = useState<TeamDesign>(() => {
    if (restored) return restored.design;
    if (saved)
      return {
        ...saved,
        nodes: saved.nodes.map((n) =>
          n.agent.provider_id || n.agent.tool === "external"
            ? n
            : {
                ...n,
                agent: {
                  ...n.agent,
                  provider_id: teamAgent(n.agent.tool, providers).provider_id,
                },
              },
        ),
      };
    return initialTeam(providers, t, scopeHints);
  });
  const [selected, setSelected] = useState("");
  const [view, setView] = useState<"roster" | "graph">(() =>
    localStorage.getItem("studio.designView") === "graph" ? "graph" : "roster",
  );
  const [assigning, setAssigning] = useState("");
  const assignee = design.nodes.find((n) => n.id === assigning);
  const switchView = (v: "roster" | "graph") => {
    setView(v);
    localStorage.setItem("studio.designView", v);
    setSelected("");
    setSelectedEdge(null);
    setSettings(false);
  };
  const [selectedEdge, setSelectedEdge] = useState<
    TeamDesign["edges"][number] | null
  >(null);
  const [task, setTask] = useState(restored?.task ?? "");
  const [settings, setSettings] = useState(false);
  const [dirty, setDirty] = useState(restored?.dirty ?? false);
  const [error, setError] = useState("");
  const [published, setPublished] = useState("");
  const [tracking, setTracking] = useState(false);
  const [layoutVersion, setLayoutVersion] = useState(0);
  useEffect(() => {
    const key = ["studio-draft", workspace?.id];
    if (dirty || task) qc.setQueryData<Draft>(key, { design, task, dirty });
    else qc.removeQueries({ queryKey: key, exact: true });
  }, [workspace?.id, dirty, task, design, qc]);
  const update = (f: (d: TeamDesign) => TeamDesign) => {
    setDirty(true);
    setError("");
    setDesign(f);
  };
  const node = design.nodes.find((n) => n.id === selected);
  const leader = design.nodes.find((n) => n.role === "leader");
  const localRuns = runs.filter(
    (r) => r.workspace_id === workspace?.id && r.team,
  );
  const recent = localRuns.find((r) => r.id === published) ?? localRuns[0];
  const watching = tracking ? recent : undefined;
  const importProvider = async (tool: "claude" | "kimi" | "codex") => {
    const p = await ipc.importCurrentProvider(tool);
    if (!p.key?.trim()) throw new Error(t("studio.needKey"));
    const existing = providers.find(
      (v) => v.tool === tool && v.base_url === p.base_url && v.key === p.key,
    );
    const result = existing ?? (await ipc.upsertProvider(p));
    await qc.invalidateQueries({ queryKey: ["studio-providers"] });
    await qc.invalidateQueries({ queryKey: ["providers", tool] });
    return result;
  };
  const save = useMutation({
    mutationFn: () => ipc.saveTeamDesign(workspace!.id, design),
    onSuccess: () => {
      setDirty(false);
      qc.setQueryData(["team-design", workspace!.id], design);
      msg(true, t("studio.saved"));
    },
    onError: (e) => setError(String(e)),
  });
  const publish = useMutation({
    mutationFn: async () => {
      await ipc.saveTeamDesign(workspace!.id, design);
      qc.setQueryData(["team-design", workspace!.id], design);
      return ipc.publishTeamTask(workspace!.id, task.trim(), design);
    },
    onSuccess: (run) => {
      setDirty(false);
      setTask("");
      setPublished(run.id);
      setTracking(true);
      setError("");
      setSelected("");
      setSettings(false);
      qc.setQueryData<DeliveryRun[]>(["deliveries"], (old) => [
        run,
        ...(old ?? []).filter((r) => r.id !== run.id),
      ]);
      void qc.invalidateQueries({ queryKey: ["deliveries"] });
      msg(true, t("studio.published"));
    },
    onError: (e) => setError(String(e)),
  });
  const busy = publish.isPending || save.isPending;
  const focus = (id: string) => {
    setSelected(id);
    setSelectedEdge(null);
    setSettings(false);
  };
  const add = () => {
    const id = "worker-" + crypto.randomUUID();
    const member: TeamNode = {
      id,
      name: t("studio.newWorker"),
      role: "worker",
      agent: teamAgent("claude", providers),
      external: null,
      directory: "",
      x: 272,
      y: Math.max(...design.nodes.map((n) => n.y)) + 134,
    };
    const reviewer = design.nodes.find((n) => n.role === "reviewer")!;
    update((d) => ({
      ...d,
      nodes: [...d.nodes, member],
      edges: [
        ...d.edges,
        { from: leader!.id, to: id },
        { from: id, to: reviewer.id },
      ],
    }));
    focus(id);
  };
  const connect = (from: string, to: string) => {
    if (design.edges.some((e) => e.from === from && e.to === to)) return;
    const reaching = (id: string, seen = new Set<string>()): boolean => {
      if (id === from) return true;
      if (seen.has(id)) return false;
      seen.add(id);
      return design.edges.some((e) => e.from === id && reaching(e.to, seen));
    };
    if (reaching(to)) {
      setError(t("studio.cycle"));
      return;
    }
    update((d) => ({ ...d, edges: [...d.edges, { from, to }] }));
  };
  const remove = () => {
    update((d) => ({
      ...d,
      nodes: d.nodes.filter((n) => n.id !== selected),
      edges: d.edges.filter((e) => e.from !== selected && e.to !== selected),
    }));
    setSelected("");
  };
  const duplicate = (source: TeamNode) => {
    const id = "worker-" + crypto.randomUUID();
    const copy = {
      ...structuredClone(source),
      id,
      name: source.name.slice(0, 54) + " · " + (design.nodes.length - 1),
      y: Math.max(...design.nodes.map((n) => n.y)) + 134,
    };
    update((d) => ({
      ...d,
      nodes: [...d.nodes, copy],
      edges: [
        ...d.edges,
        ...d.edges
          .filter((e) => e.from === source.id || e.to === source.id)
          .map((e) => ({
            from: e.from === source.id ? id : e.from,
            to: e.to === source.id ? id : e.to,
          })),
      ],
    }));
    focus(id);
  };
  const selectEdge = (from: string, to: string) => {
    setSelected("");
    setSettings(false);
    setSelectedEdge({ from, to });
  };
  return (
    <div className="studio-body">
      {watching?.team ? (
        <div className="studio-board">
          <div className="studio-board-head">
            <div>
              <CircleDot size={16} />
              <h2>{t("studio.execution")}</h2>
              <span className="studio-count">
                {t(resultKey(watching))}
              </span>
            </div>
            <div>
              <button onClick={() => setTracking(false)}>
                {t("studio.backDesign")}
              </button>
            </div>
          </div>
          <TeamCanvas
            key={watching.id}
            design={watching.team}
            active={watching.active_nodes}
          />
          <div className="studio-board-foot">
            <span>{watching.title}</span>
            <Link to={"/?run=" + watching.id}>{t("desk.title")} ↗</Link>
            <Link to={"/deliveries?run=" + watching.id}>
              {t("delivery.tab.evidence")} ↗
            </Link>
          </div>
          {watching.error && <p className="studio-error">{watching.error}</p>}
        </div>
      ) : (
        <div className="studio-board">
          <div className="studio-board-head">
            <div>
              <div
                className="model-view-switch"
                role="group"
                aria-label={t("models.designView")}
              >
                <button
                  aria-pressed={view === "roster"}
                  onClick={() => switchView("roster")}
                >
                  <ListTree size={15} />
                  {t("models.roster")}
                </button>
                <button
                  aria-pressed={view === "graph"}
                  onClick={() => switchView("graph")}
                >
                  <Workflow size={15} />
                  {t("studio.board")}
                </button>
              </div>
              <span className="studio-count">
                {t("studio.nodes", { n: design.nodes.length })}
              </span>
            </div>
            <div>
              <button
                onClick={add}
                disabled={busy || design.nodes.length >= 10}
              >
                <Plus size={15} />
                {t("studio.addNode")}
              </button>
              {view === "graph" && (
                <button
                  disabled={busy}
                  onClick={() => {
                    update(arrangeTeam);
                    setLayoutVersion((v) => v + 1);
                  }}
                >
                  <Workflow size={15} />
                  {t("studio.arrange")}
                </button>
              )}
              <button
                disabled={busy}
                onClick={() => {
                  setSettings(!settings);
                  setSelected("");
                  setSelectedEdge(null);
                }}
                aria-pressed={settings}
              >
                <SlidersHorizontal size={15} />
                {t("studio.rules")}
              </button>
            </div>
          </div>
          <div className="studio-graph-area">
            {view === "roster" ? (
              <ModelRoster
                nodes={design.nodes}
                providers={providers}
                onEdit={focus}
                onChoose={setAssigning}
              />
            ) : (
              <TeamCanvas
                key={layoutVersion}
                design={design}
                selected={selected}
                onSelect={focus}
                onConnect={connect}
                onEdge={selectEdge}
                onMove={(positions) =>
                  update((d) => ({
                    ...d,
                    nodes: d.nodes.map((n) =>
                      positions.has(n.id)
                        ? { ...n, ...positions.get(n.id)! }
                        : n,
                    ),
                  }))
                }
              />
            )}
            {node && (
              <NodeInspector
                onChoose={() => setAssigning(node.id)}
                node={node}
                providers={providers}
                onChange={(changed) =>
                  update((d) => ({
                    ...d,
                    nodes: d.nodes.map((n) =>
                      n.id === changed.id ? changed : n,
                    ),
                  }))
                }
                onClose={() => setSelected("")}
                onRemove={remove}
                canRemove={node.role === "worker" && design.nodes.length > 3}
                onError={setError}
                onImport={importProvider}
                onDuplicate={
                  node.role === "worker" && design.nodes.length < 10
                    ? () => duplicate(node)
                    : undefined
                }
              />
            )}
            {settings && (
              <aside className="studio-inspector">
                <header>
                  <span>
                    <SlidersHorizontal size={15} />
                    {t("studio.rules")}
                  </span>
                  <button
                    aria-label={t("common.close")}
                    onClick={() => setSettings(false)}
                  >
                    <X size={17} />
                  </button>
                </header>
                <label>
                  {t("delivery.verification")}
                  <input
                    placeholder="npm test"
                    value={design.verification_command ?? ""}
                    onChange={(e) =>
                      update((d) => ({
                        ...d,
                        verification_command: e.target.value || null,
                      }))
                    }
                  />
                </label>
                {(
                  [
                    "max_tokens",
                    "max_cost_usd",
                    "max_attempts",
                    "stage_timeout_secs",
                  ] as const
                ).map((key, i) => (
                  <label key={key}>
                    {t(
                      "delivery." +
                        ["maxTokens", "maxCost", "maxAttempts", "timeout"][i],
                    )}
                    <input
                      type="number"
                      min={i === 3 ? 30 : i === 1 ? 0.000001 : 1}
                      step={i === 1 ? "any" : 1}
                      value={design.budget[key] ?? ""}
                      onChange={(e) => {
                        const value = e.target.value;
                        update((d) => ({
                          ...d,
                          budget: {
                            ...d.budget,
                            [key]: value === "" && i < 2 ? null : Number(value),
                          },
                        }));
                      }}
                    />
                  </label>
                ))}
                <p className="studio-hint">{t("studio.budgetHelp")}</p>
                <button
                  className="studio-action"
                  onClick={() => setSettings(false)}
                >
                  {t("studio.done")}
                </button>
              </aside>
            )}
            {selectedEdge && (
              <div className="studio-edge-panel">
                <Cable size={14} />
                <span>
                  {design.nodes.find((n) => n.id === selectedEdge.from)?.name} →{" "}
                  {design.nodes.find((n) => n.id === selectedEdge.to)?.name}
                </span>
                <ConfirmButton
                  confirmLabel={t("common.confirmDelete")}
                  cancelLabel={t("common.cancel")}
                  onConfirm={() => {
                    update((d) => ({
                      ...d,
                      edges: d.edges.filter(
                        (e) =>
                          e.from !== selectedEdge.from ||
                          e.to !== selectedEdge.to,
                      ),
                    }));
                    setSelectedEdge(null);
                  }}
                >
                  {t("studio.unlink")}
                </ConfirmButton>
                <button
                  onClick={() => setSelectedEdge(null)}
                  aria-label={t("common.close")}
                >
                  <X size={14} />
                </button>
              </div>
            )}
          </div>
          <div className="studio-board-foot">
            <span>
              {view === "graph" ? (
                <>
                  <Cable size={14} />
                  {t("studio.wiring")}
                </>
              ) : (
                <>
                  <Layers3 size={14} />
                  {t("models.assignmentHelp")}
                </>
              )}
            </span>
            <button disabled={!workspace || busy} onClick={() => save.mutate()}>
              <Save size={14} />
              {save.isPending ? t("studio.saving") : t("studio.save")}
              {dirty && <b aria-label={t("studio.unsaved")}>·</b>}
            </button>
          </div>
        </div>
      )}
      {assignee && (
        <ModelLibrary
          key={assignee.id}
          node={assignee}
          nodes={design.nodes}
          providers={providers}
          onClose={() => setAssigning("")}
          onApply={(changed) => {
            update((d) => ({
              ...d,
              nodes: d.nodes.map((n) => (n.id === changed.id ? changed : n)),
            }));
            setAssigning("");
          }}
        />
      )}
      <form
        className="studio-composer"
        onSubmit={(e) => {
          e.preventDefault();
          if (workspace && task.trim() && !busy) publish.mutate();
        }}
      >
        <div className="studio-compose-label">
          <span>
            <Send size={16} />
            {t("studio.task")}
          </span>
          <small>→ {leader?.name}</small>
        </div>
        <textarea
          aria-label={t("studio.task")}
          value={task}
          maxLength={4000}
          onChange={(e) => setTask(e.target.value)}
          placeholder={t("studio.taskHint")}
          rows={2}
        />
        <div className="studio-compose-foot">
          <span>
            <GitBranch size={14} />
            {design.verification_command || t("studio.reviewGate")}
          </span>
          <button
            type="submit"
            className="studio-publish"
            disabled={!workspace || !task.trim() || busy}
          >
            {publish.isPending ? (
              <Loader2 className="animate-spin" size={15} />
            ) : (
              <ArrowRight size={16} />
            )}
            {t("studio.publish")}
          </button>
        </div>
      </form>
      {error && (
        <div role="alert" className="studio-error">
          {error}
        </div>
      )}
      {recent && (
        <button className="studio-recent" onClick={() => setTracking(true)}>
          <span>
            <CircleDot size={15} />
            {t("studio.latest")} · {recent.title}
          </span>
          <span>
            {t(resultKey(recent))} <ArrowUpRight size={15} />
          </span>
        </button>
      )}
    </div>
  );
}

export default function Studio() {
  const { t } = useI18n();
  const qc = useQueryClient();
  const toast = useToast();
  const workspaces = useQuery({
    queryKey: ["workspaces"],
    queryFn: ipc.listWorkspaces,
  });
  const providers = useQuery({
    queryKey: ["studio-providers"],
    queryFn: async () =>
      (
        await Promise.all(
          (["claude", "codex", "kimi"] as const).map((tool) =>
            ipc.listProviders(tool),
          ),
        )
      ).flat(),
  });
  const runs = useQuery({
    queryKey: ["deliveries"],
    queryFn: ipc.listDeliveryRuns,
    refetchInterval: (q) => (q.state.data?.some(live) ? 1500 : false),
  });
  const [requested, setRequested] = useState(
    () => localStorage.getItem("studio.workspace") ?? "",
  );
  const workspace =
    workspaces.data?.find((w) => w.id === requested) ?? workspaces.data?.[0];
  const choose = (id: string) => {
    localStorage.setItem("studio.workspace", id);
    setRequested(id);
  };
  const saved = useQuery({
    queryKey: ["team-design", workspace?.id],
    queryFn: () => ipc.teamDesign(workspace!.id),
    enabled: !!workspace,
  });
  const hints = useQuery({
    queryKey: ["team-directories", workspace?.id],
    queryFn: () => ipc.teamDirectories(workspace!.id),
    enabled: !!workspace,
  });
  const register = useMutation({
    mutationFn: async () => {
      const path = await ipc.pickDirectory();
      if (!path) return null;
      const existing = workspaces.data?.find((w) => w.project_path === path);
      if (existing) return existing;
      return ipc.upsertWorkspace({
        id: "",
        name: path.split(/[\\/]/).filter(Boolean).pop() || path,
        project_path: path,
        tool: "both",
        provider_id: null,
        claude_provider_id: null,
        codex_provider_id: null,
        kimi_provider_id: null,
        model: null,
      });
    },
    onSuccess: async (ws) => {
      if (ws) {
        await qc.invalidateQueries({ queryKey: ["workspaces"] });
        choose(ws.id);
      }
    },
    onError: (e) => toast.push({ ok: false, text: String(e) }),
  });
  const loading =
    workspaces.isLoading ||
    providers.isLoading ||
    (workspace && (saved.isLoading || hints.isLoading));
  const error = workspaces.error || providers.error || saved.error;
  return (
    <div className="studio-page">
      <header className="studio-header">
        <div className="studio-brand-icon">
          <Layers3 size={22} />
        </div>
        <div>
          <h1>{t("studio.title")}</h1>
          <p>{t("studio.subtitle")}</p>
        </div>
        <Link to="/deliveries" className="studio-history">
          <History size={15} />
          {t("nav.delivery")}
        </Link>
      </header>
      <div className="studio-project">
        <div>
          <FolderOpen size={16} />
          <span>{t("delivery.workspace")}</span>
          {workspace && (
            <>
              <select
                aria-label={t("delivery.workspace")}
                value={workspace.id}
                onChange={(e) => choose(e.target.value)}
              >
                {workspaces.data?.map((w) => (
                  <option key={w.id} value={w.id}>
                    {w.name}
                  </option>
                ))}
              </select>
              <ChevronDown size={12} />
            </>
          )}
        </div>
        <button onClick={() => register.mutate()} disabled={register.isPending}>
          <Plus size={15} />
          {t("studio.openProject")}
        </button>
      </div>
      {loading ? (
        <div className="studio-loading">
          <Loader2 className="animate-spin" />
        </div>
      ) : error ? (
        <div role="alert" className="studio-error">
          {String(error)}
        </div>
      ) : (
        <Editor
          key={workspace?.id ?? "empty"}
          workspace={workspace}
          providers={providers.data ?? []}
          saved={saved.data}
          scopeHints={hints.data ?? []}
          runs={runs.data ?? []}
        />
      )}
    </div>
  );
}

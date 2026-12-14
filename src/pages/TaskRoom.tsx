import { useEffect, useMemo, useState } from "react";
import { useMutation, useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useSearchParams } from "react-router-dom";
import {
  ArrowUpRight,
  CircleAlert,
  FolderOpen,
  History,
  Inbox,
  Loader2,
  Plus,
  RefreshCw,
  TerminalSquare,
} from "lucide-react";
import { useToast } from "@/components/Toast";
import { useI18n } from "@/i18n";
import { ipc, type DeliveryRun } from "@/ipc";
import { resultKey } from "./roomUtils";
import { initialTeam } from "./teamModel";
import Conversation, { isActive } from "./Conversation";
import TaskBrief, { type BriefSeed } from "./TaskBrief";
import Modal from "@/components/Modal";
import "./task-room.css";

function RetryError({ error, retry }: { error: unknown; retry: () => void }) {
  const { t } = useI18n();
  return (
    <div className="room-error" role="alert">
      <CircleAlert size={17} />
      <span>{String(error)}</span>
      <button className="desk-button" onClick={retry}>
        <RefreshCw size={13} />
        {t("room.retry")}
      </button>
    </div>
  );
}

export default function TaskRoom() {
  const { t } = useI18n();
  const toast = useToast();
  const qc = useQueryClient();
  const [search] = useSearchParams();
  const [requestedWorkspace, setRequestedWorkspace] = useState(
    () => localStorage.getItem("studio.workspace") ?? "",
  );
  const [selectedId, setSelectedId] = useState(() => search.get("run") ?? "");
  const [brief, setBrief] = useState<BriefSeed>();
  const [terminal, setTerminal] = useState(false);
  const [tool, setTool] = useState("claude");
  const workspaces = useQuery({ queryKey: ["workspaces"], queryFn: ipc.listWorkspaces });
  const runs = useQuery({
    queryKey: ["deliveries"],
    queryFn: ipc.listDeliveryRuns,
    refetchInterval: (query) => (query.state.data?.some(isActive) ? 1500 : false),
  });
  const providers = useQuery({
    queryKey: ["studio-providers"],
    queryFn: async () =>
      (
        await Promise.all((["claude", "codex", "kimi"] as const).map((tool) => ipc.listProviders(tool)))
      ).flat(),
  });
  const linkedWorkspace = runs.data?.find((r) => r.team && r.id === selectedId)?.workspace_id;
  const workspace =
    workspaces.data?.find((item) => item.id === (linkedWorkspace ?? requestedWorkspace)) ??
    workspaces.data?.[0];
  const teamRuns = useMemo(
    () => (runs.data ?? []).filter((run) => run.team && run.workspace_id === workspace?.id),
    [runs.data, workspace?.id],
  );
  const selected =
    teamRuns.find((run) => run.id === selectedId) ??
    teamRuns.find(
      (run) => run.id === localStorage.getItem(`task-room.selected.${workspace?.id ?? "none"}`),
    ) ??
    teamRuns.find(isActive) ??
    teamRuns[0];
  const activeRuns = useMemo(
    () => (runs.data ?? []).filter((r) => r.team && isActive(r) && r.id !== selected?.id),
    [runs.data, selected?.id],
  );
  const activeRooms = useQueries({
    queries: activeRuns.map((run) => ({
      queryKey: ["task-room", run.id, "live"],
      queryFn: () => ipc.taskRoom(run.id),
      refetchInterval: 1500,
    })),
  });
  const selectedRoom = useQuery({
    // A fresh terminal read captures final delivery receipts even when polling has just stopped.
    queryKey: ["task-room", selected?.id, selected && !isActive(selected) ? "final" : "live"],
    queryFn: () => ipc.taskRoom(selected!.id),
    enabled: !!selected,
    refetchInterval: () => (selected && isActive(selected) ? 1500 : false),
  });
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
  const fallbackDesign = useMemo(
    () => initialTeam(providers.data ?? [], t, hints.data),
    [providers.data, hints.data, t],
  );
  const design = saved.data ?? fallbackDesign;

  useEffect(() => {
    if (selected && selected.id !== selectedId && !runs.isLoading) setSelectedId(selected.id);
    if (selected && workspace) {
      try {
        localStorage.setItem("studio.workspace", workspace.id);
        localStorage.setItem(`task-room.selected.${workspace.id}`, selected.id);
      } catch {
        // Selection remains in memory when webview storage is unavailable.
      }
    }
  }, [selected, selectedId, workspace, runs.isLoading]);

  const chooseWorkspace = (id: string) => {
    localStorage.setItem("studio.workspace", id);
    setRequestedWorkspace(id);
    setSelectedId("");
  };
  const selectRun = (id: string) => setSelectedId(id);
  const waiting = activeRuns.filter(
    (_, i) =>
      activeRooms[i]?.data?.waiting_node && workspaces.data?.some((w) => w.id === activeRuns[i].workspace_id),
  );
  const waitingFor = (id: string) =>
    selected?.id === id ? !!selectedRoom.data?.waiting_node : waiting.some((r) => r.id === id);
  const groups = [
    { key: "room.attention", items: teamRuns.filter((r) => isActive(r) && waitingFor(r.id)) },
    { key: "room.activeTasks", items: teamRuns.filter((r) => isActive(r) && !waitingFor(r.id)) },
    { key: "room.recentTasks", items: teamRuns.filter((r) => !isActive(r)) },
  ];
  const register = useMutation({
    mutationFn: async () => {
      const path = await ipc.pickDirectory();
      if (!path) return null;
      const existing = workspaces.data?.find((item) => item.project_path === path);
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
    onSuccess: async (created) => {
      if (created) {
        await qc.invalidateQueries({ queryKey: ["workspaces"] });
        chooseWorkspace(created.id);
      }
    },
    onError: (error) => toast.push({ ok: false, text: String(error) }),
  });
  const launch = useMutation({
    mutationFn: (tool: string) => ipc.launchWorkspace(workspace!.id, tool),
    onSuccess: () => {
      setTerminal(false);
      toast.push({ ok: true, text: t("room.terminalStarted") });
    },
    onError: (error) => toast.push({ ok: false, text: String(error) }),
  });
  const published = (run: DeliveryRun) => {
    void qc.cancelQueries({ queryKey: ["deliveries"] });
    qc.setQueryData<DeliveryRun[]>(["deliveries"], (old) => [
      run,
      ...(old ?? []).filter((item) => item.id !== run.id),
    ]);
    setSelectedId(run.id);
    setBrief(undefined);
    void qc.invalidateQueries({ queryKey: ["deliveries"] });
  };
  const pageError = workspaces.error || runs.error || providers.error || saved.error || hints.error;

  const ready = !!workspace && !pageError && !saved.isLoading && !providers.isLoading && !hints.isLoading;
  const open = () => {
    if (ready) setBrief({ design, firstUse: !saved.data });
  };
  return (
    <div className="task-room-page">
      <header className="room-project-bar">
        <div className="room-project-select">
          <FolderOpen size={17} />
          <select
            aria-label={t("room.project")}
            title={workspace?.project_path}
            disabled={!workspace}
            value={workspace?.id ?? ""}
            onChange={(e) => chooseWorkspace(e.target.value)}
          >
            {!workspace && <option value="">{t("room.noProject")}</option>}
            {workspaces.data?.map((w) => (
              <option key={w.id} value={w.id}>
                {w.name}
              </option>
            ))}
          </select>
          <button
            aria-label={t("room.openProject")}
            title={t("room.openProject")}
            disabled={register.isPending}
            onClick={() => register.mutate()}
          >
            {register.isPending ? <Loader2 size={15} className="animate-spin" /> : <Plus size={16} />}
          </button>
        </div>
        {selected && (
          <select
            className="desk-tasks"
            aria-label={t("room.tasks")}
            value={selected.id}
            onChange={(e) => selectRun(e.target.value)}
          >
            {groups
              .filter((g) => g.items.length)
              .map((group) => (
                <optgroup label={t(group.key)} key={group.key}>
                  {group.items.map((r) => (
                    <option value={r.id} key={r.id}>
                      {r.title || r.objective} ·{" "}
                      {t(waitingFor(r.id) ? "room.needsYou" : resultKey(r))} ·{" "}
                      {r.created_at.slice(0, 10)} {new Date(r.created_at).toLocaleTimeString()}
                    </option>
                  ))}
                </optgroup>
              ))}
          </select>
        )}
        {waiting.length > 0 && (
          <button
            className="desk-attention"
            title={waiting[0].title}
            onClick={() => selectRun(waiting[0].id)}
          >
            <CircleAlert size={14} />
            {t("room.needsYou")} {waiting.length}
          </button>
        )}
        <div className="desk-actions">
          <Link to="/deliveries" title={t("nav.delivery")} aria-label={t("nav.delivery")}>
            <History size={16} />
            <span>{t("nav.delivery")}</span>
          </Link>
          <button
            title={t("room.independentTerminal")}
            aria-label={t("room.independentTerminal")}
            disabled={!workspace}
            onClick={() => setTerminal(true)}
          >
            <TerminalSquare size={17} />
          </button>
          {selected && (
            <button className="room-primary" onClick={open} disabled={!ready}>
              <Plus size={15} />
              {t("room.newTask")}
            </button>
          )}
        </div>
      </header>
      {pageError && (
        <RetryError
          error={pageError}
          retry={() => {
            void workspaces.refetch();
            void runs.refetch();
            void providers.refetch();
            if (workspace) {
              void saved.refetch();
              void hints.refetch();
            }
          }}
        />
      )}
      {runs.isLoading || workspaces.isLoading || selectedRoom.isLoading ? (
        <div className="room-loading">
          <Loader2 size={22} className="animate-spin" />
          {t("room.loadingRoom")}
        </div>
      ) : !selected ? (
        <div className="room-empty-main">
          <div>
            <Inbox size={32} />
            <h2>{t(workspace ? "room.welcomeTitle" : "room.openProject")}</h2>
            <p>{t(workspace ? "room.emptyDescription" : "desk.first")}</p>
            <button
              className="room-primary"
              disabled={workspace ? !ready : register.isPending}
              onClick={() => (workspace ? open() : register.mutate())}
            >
              <Plus size={16} />
              {t(workspace ? "room.newTask" : "room.openProject")}
            </button>
            <Link to="/team-settings">
              {t("nav.teamSettings")} <ArrowUpRight size={14} />
            </Link>
          </div>
        </div>
      ) : selectedRoom.error ? (
        <RetryError error={selectedRoom.error} retry={() => void selectedRoom.refetch()} />
      ) : selectedRoom.data ? (
        <Conversation
          key={selected.id}
          run={selected}
          room={selectedRoom.data}
          onRoom={(snapshot) => {
            const key = ["task-room", selected.id, "live"];
            void qc.cancelQueries({ queryKey: key });
            qc.setQueryData(key, snapshot);
          }}
          onAgain={(unused) => setBrief({ source: selected, design: selected.team!, unused })}
        />
      ) : null}
      {brief && workspace && (
        <TaskBrief
          key={workspace.id}
          workspace={workspace}
          seed={brief}
          providers={providers.data ?? []}
          onClose={() => setBrief(undefined)}
          onPublished={published}
        />
      )}
      <Modal open={terminal} title={t("room.independentTerminal")} onClose={() => setTerminal(false)}>
        <div className="desk-terminal">
          <b>{workspace?.project_path}</b>
          <p>{t("room.independentHelp")}</p>
          <select aria-label={t("room.terminalTool")} value={tool} onChange={(e) => setTool(e.target.value)}>
            <option value="claude">Claude Code</option>
            <option value="codex">Codex</option>
            <option value="kimi">Kimi Code</option>
          </select>
          <button
            className="room-primary"
            disabled={launch.isPending || !workspace}
            onClick={() => launch.mutate(tool)}
          >
            {launch.isPending ? <Loader2 size={15} className="animate-spin" /> : <ArrowUpRight size={14} />}
            {t("room.openIndependent")}
          </button>
        </div>
      </Modal>
    </div>
  );
}

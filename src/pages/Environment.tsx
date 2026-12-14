import { useEffect, useRef, useState } from "react";
import { Link } from "react-router-dom";
import { useQuery, useMutation, useQueryClient } from "@tanstack/react-query";
import {
  RefreshCw,
  CheckCircle2,
  XCircle,
  Download,
  ArrowUpCircle,
  Trash2,
  Loader2,
  Shield,
  Cpu,
  Terminal,
  ExternalLink,
  ChevronRight,
  Play,
  FolderKanban,
} from "lucide-react";
import { openUrl } from "@tauri-apps/plugin-opener";
import clsx from "clsx";
import PageHeader from "@/components/PageHeader";
import Button from "@/components/Button";
import ConfirmButton from "@/components/ConfirmButton";
import QuickStart from "@/components/QuickStart";
import { useToast } from "@/components/Toast";
import { ipc, type ToolStatus } from "@/ipc";
import { useI18n, useLocal } from "@/i18n";

type ActionKind = "install" | "uninstall" | "update";

const categoryIcons: Record<string, typeof Cpu> = {
  runtime: Cpu,
  cli: Terminal,
  desktop: Shield,
};

/** 总览 CLI 状态卡:工具 -> 环境检测列表中的 key。 */
const CLI_CARDS = [
  { tool: "claude" as const, envKey: "claude", label: "Claude" },
  { tool: "codex" as const, envKey: "codex", label: "Codex" },
  { tool: "kimi" as const, envKey: "kimi_cli", label: "Kimi" },
];

function formatVersion(v: string | null, fallback: string): string {
  if (!v) return fallback;
  const clean = v.trim();
  return /^v?\d/.test(clean) ? `v${clean.replace(/^v/, "")}` : clean;
}

function ToolRow({
  t,
  onAction,
  pendingTarget,
  busy,
}: {
  t: ToolStatus;
  onAction: (kind: ActionKind) => void;
  pendingTarget: string | undefined;
  busy: boolean;
}) {
  const { t: tr } = useI18n();
  const local = useLocal();
  const isPending = pendingTarget != null && pendingTarget === t.install_target;
  const displayName = local(`env.tool.${t.key}.name`, t.name);
  const displayNote = t.note ? local(`env.tool.${t.key}.note`, t.note) : null;
  const notInstalledText = tr("common.notInstalled");
  const installedText = tr("common.installed");
  const availableVersion = t.available_version ?? tr("environment.tool.versionUnknown");
  const hasUpdate = t.installed && t.available_version != null && t.version !== t.available_version;
  const versionLabel = t.installed ? formatVersion(t.version, installedText) : notInstalledText;

  return (
    <div className="group flex items-start justify-between gap-3 border-b border-[var(--brand-100)] px-4 py-3 transition-colors last:border-0 hover:bg-[var(--brand-50)]/60">
      <div className="flex min-w-0 flex-1 items-start gap-3">
        <div
          className={clsx(
            "mt-1.5 h-2 w-2 shrink-0 rounded-full",
            t.installed ? "bg-emerald-500" : "bg-[var(--brand-300)]",
          )}
        />
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
            <span className="text-sm font-medium text-[var(--brand-900)]">{displayName}</span>
            <span className="text-xs text-[var(--brand-500)]">{versionLabel}</span>
            {hasUpdate && (
              <span className="shrink-0 rounded-full bg-amber-50 px-1.5 py-0.5 text-[11px] font-medium text-amber-600">
                → v{availableVersion}
              </span>
            )}
          </div>
          {displayNote && <div className="mt-0.5 text-xs text-[var(--brand-400)]">{displayNote}</div>}
        </div>
      </div>
      <div className="flex shrink-0 items-center gap-1.5">
        {t.install_target == null ? (
          <span className="pill pill-muted">{tr("common.notApplicable")}</span>
        ) : t.installed ? (
          <>
            {hasUpdate && (
              <Button variant="default" size="sm" disabled={busy} onClick={() => onAction("update")}>
                {isPending ? <Loader2 className="animate-spin" size={13} /> : <ArrowUpCircle size={13} />}
                {tr("common.update")}
              </Button>
            )}
            <ConfirmButton
              variant="ghost"
              size="sm"
              busy={busy}
              confirmLabel={tr("common.confirmUninstall")}
              cancelLabel={tr("common.cancel")}
              onConfirm={() => onAction("uninstall")}
            >
              <Trash2 size={13} />
            </ConfirmButton>
          </>
        ) : (
          <>
            <Button variant="primary" size="sm" disabled={busy} onClick={() => onAction("install")}>
              {isPending ? <Loader2 className="animate-spin" size={13} /> : <Download size={13} />}
              {tr("common.install")}
            </Button>
            {t.key === "codex_desktop" && (
              <Button
                variant="default"
                size="sm"
                onClick={() => void openUrl("ms-windows-store://pdp/?ProductId=9PLM9XGG6VKS")}
              >
                <ExternalLink size={13} />
                {local("env.openStorePage", "打开商店页面")}
              </Button>
            )}
          </>
        )}
      </div>
    </div>
  );
}

export default function Environment() {
  const { t } = useI18n();
  const toast = useToast();
  const qc = useQueryClient();
  const { data, isLoading, isFetching } = useQuery({ queryKey: ["env"], queryFn: ipc.detectEnvironment });
  const { data: appInfo } = useQuery({ queryKey: ["appInfo"], queryFn: ipc.appInfo });
  const { data: claudeProv } = useQuery({ queryKey: ["providers", "claude"], queryFn: () => ipc.listProviders("claude") });
  const { data: codexProv } = useQuery({ queryKey: ["providers", "codex"], queryFn: () => ipc.listProviders("codex") });
  const { data: kimiProv } = useQuery({ queryKey: ["providers", "kimi"], queryFn: () => ipc.listProviders("kimi") });
  const { data: workspaces } = useQuery({ queryKey: ["workspaces"], queryFn: ipc.listWorkspaces });
  const refreshTimer = useRef<number | null>(null);

  // 长任务反馈:显示已进行秒数,避免用户在 npm 级安装时以为卡死。
  const [elapsed, setElapsed] = useState(0);

  useEffect(
    () => () => {
      if (refreshTimer.current != null) window.clearInterval(refreshTimer.current);
    },
    [],
  );

  /** 操作后自动刷新环境状态:覆盖长安装(约 2 分钟)后停止。 */
  const startAutoRefresh = () => {
    if (refreshTimer.current != null) window.clearInterval(refreshTimer.current);
    let ticks = 0;
    refreshTimer.current = window.setInterval(() => {
      ticks += 1;
      qc.invalidateQueries({ queryKey: ["env"] });
      if (ticks >= 40 && refreshTimer.current != null) {
        window.clearInterval(refreshTimer.current);
        refreshTimer.current = null;
      }
    }, 3000);
  };

  const mutation = useMutation({
    mutationFn: ({ kind, target }: { kind: ActionKind; target: string }) =>
      kind === "install" ? ipc.installTool(target) : kind === "uninstall" ? ipc.uninstallTool(target) : ipc.updateTool(target),
    onSuccess: (out) => {
      if (out.success) {
        toast.push({ ok: true, text: t("environment.actionSuccess") });
      } else {
        const full = out.stderr || out.stdout || t("environment.unknownError");
        toast.push({
          ok: false,
          text: t("environment.actionFailed", { error: full.split("\n")[0].slice(0, 120) }),
          details: full,
        });
      }
      qc.invalidateQueries({ queryKey: ["env"] });
      startAutoRefresh();
    },
    onError: (e) => toast.push({ ok: false, text: String(e) }),
  });

  const launch = useMutation({
    mutationFn: ({ id, tool }: { id: string; tool: string }) => ipc.launchWorkspace(id, tool),
    onSuccess: () => toast.push({ ok: true, text: t("workspaces.launchSuccess") }),
    onError: (e) => toast.push({ ok: false, text: String(e) }),
  });

  // 操作进行中的秒数计时。
  useEffect(() => {
    if (!mutation.isPending) {
      setElapsed(0);
      return;
    }
    const start = Date.now();
    const id = window.setInterval(() => setElapsed(Math.floor((Date.now() - start) / 1000)), 1000);
    return () => window.clearInterval(id);
  }, [mutation.isPending]);

  const tools = data ?? [];
  const node = tools.find((t) => t.key === "node");
  const npm = tools.find((t) => t.key === "npm");
  const minimalOk = !!node?.installed && !!npm?.installed;
  const pendingTarget = mutation.isPending ? mutation.variables?.target : undefined;

  const groups = (["runtime", "cli"] as const).map((cat) => ({
    cat,
    items: tools.filter((t) => t.category === cat),
  }));

  // 总览数据
  const allProviders = [...(claudeProv ?? []), ...(codexProv ?? []), ...(kimiProv ?? [])];
  const cliInstalledCount = CLI_CARDS.filter((c) => tools.find((x) => x.key === c.envKey)?.installed).length;
  const workspaceList = workspaces ?? [];
  const checks = [
    { ok: minimalOk, label: t("dashboard.checkRuntime"), to: "/environment" },
    { ok: cliInstalledCount > 0, label: t("dashboard.checkCli"), to: "/environment" },
    { ok: allProviders.length > 0, label: t("dashboard.checkProvider"), to: "/providers" },
    { ok: workspaceList.length > 0, label: t("dashboard.checkWorkspace"), to: "/workspaces" },
  ];

  return (
    <>
      <PageHeader
        title={t("environment.title")}
        description={t("environment.description")}
        actions={
          <Button
            variant="default"
            size="sm"
            onClick={() => qc.invalidateQueries({ queryKey: ["env"] })}
            disabled={isFetching}
          >
            <RefreshCw size={13} className={isFetching ? "animate-spin" : ""} />
            {t("environment.refresh")}
          </Button>
        }
      />

      <div className="space-y-4 px-6 py-5">
        <QuickStart
          runtimeOk={minimalOk}
          rechecking={isFetching}
          onRecheck={() => qc.invalidateQueries({ queryKey: ["env"] })}
        />

        {/* 状态栏 */}
        <div className="surface-card p-4">
          <div className="flex flex-col gap-4 sm:flex-row sm:items-center">
            <div className="flex items-center gap-3">
              <div
                className={clsx(
                  "flex h-10 w-10 shrink-0 items-center justify-center rounded-xl",
                  minimalOk
                    ? "bg-emerald-50 text-emerald-600"
                    : "bg-amber-50 text-amber-600",
                )}
              >
                {minimalOk ? <CheckCircle2 size={20} /> : <XCircle size={20} />}
              </div>
              <div className="min-w-0">
                <div className="text-sm font-semibold text-[var(--brand-900)]">
                  {minimalOk ? t("environment.ready") : t("environment.incomplete")}
                </div>
                <div className="text-xs text-[var(--brand-500)]">
                  {minimalOk ? t("environment.readyDesc") : t("environment.incompleteDesc")}
                </div>
              </div>
            </div>

            <div className="flex flex-col gap-3 sm:ml-auto sm:flex-row sm:items-center">
              <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs">
                <div className="flex items-center gap-1.5">
                  <span className="text-[var(--brand-400)]">{t("environment.version.current")}</span>
                  <span className="font-semibold text-[var(--brand-800)]">v{appInfo?.version ?? "—"}</span>
                </div>
                <div className="flex items-center gap-1.5">
                  <span className="text-[var(--brand-400)]">{t("environment.version.update")}</span>
                  <span className="font-semibold text-[var(--brand-800)]">
                    v{appInfo?.update_version ?? "—"}
                    {appInfo && appInfo.update_version === appInfo.version && (
                      <span className="ml-1 text-[10px] text-emerald-600">
                        ({t("environment.version.currentBuild")})
                      </span>
                    )}
                  </span>
                </div>
              </div>
              {!minimalOk && node && !node.installed && (
                <Button
                  variant="primary"
                  size="sm"
                  disabled={mutation.isPending}
                  onClick={() => mutation.mutate({ kind: "install", target: "node" })}
                >
                  {pendingTarget === "node" ? <Loader2 className="animate-spin" size={13} /> : <Download size={13} />}
                  {t("environment.installNode")}
                </Button>
              )}
            </div>
          </div>
          {mutation.isPending && (
            <div className="mt-3 flex items-center gap-2 border-t border-[var(--brand-100)] pt-3 text-xs text-[var(--brand-500)]">
              <Loader2 className="animate-spin" size={13} />
              {t("environment.running", { s: elapsed })}
            </div>
          )}
        </div>

        {/* CLI 状态卡 */}
        <section>
          <div className="mb-2 flex items-center gap-2">
            <div className="flex h-6 w-6 items-center justify-center rounded-lg bg-[var(--brand-100)] text-[var(--brand-500)]">
              <Terminal size={13} />
            </div>
            <h2 className="text-xs font-semibold uppercase tracking-wider text-[var(--brand-600)]">
              {t("dashboard.cliStatus")}
            </h2>
            <div className="section-divider" />
          </div>
          <div className="grid gap-3 sm:grid-cols-3">
            {CLI_CARDS.map((c) => {
              const status = tools.find((x) => x.key === c.envKey);
              const installed = !!status?.installed;
              const providers = c.tool === "claude" ? claudeProv : c.tool === "codex" ? codexProv : kimiProv;
              const active = (providers ?? []).find((p) => p.active);
              return (
                <div key={c.tool} className="surface-card p-4">
                  <div className="flex items-center gap-2">
                    <div className={clsx("h-2 w-2 rounded-full", installed ? "bg-emerald-500" : "bg-[var(--brand-300)]")} />
                    <span className="text-sm font-semibold text-[var(--brand-900)]">{c.label}</span>
                    <span className="text-xs text-[var(--brand-500)]">
                      {installed ? formatVersion(status?.version ?? null, t("common.installed")) : t("common.notInstalled")}
                    </span>
                  </div>
                  <div className="mt-2 flex items-center justify-between gap-2">
                    <div className="min-w-0 truncate text-xs text-[var(--brand-500)]">
                      {t("dashboard.activeProvider")}:{" "}
                      <span className={clsx("font-medium", active ? "text-[var(--brand-800)]" : "text-amber-600")}>
                        {active?.name ?? t("dashboard.noProvider")}
                      </span>
                    </div>
                    <Link to="/providers">
                      <Button variant="default" size="sm">{t("dashboard.configure")}</Button>
                    </Link>
                  </div>
                </div>
              );
            })}
          </div>
        </section>

        <div className="grid gap-4 lg:grid-cols-2">
          {/* 设置完成度 */}
          <div className="surface-card p-4">
            <div className="mb-3 flex items-center gap-2">
              <div className="flex h-6 w-6 items-center justify-center rounded-lg bg-[var(--brand-100)] text-[var(--brand-500)]">
                <CheckCircle2 size={13} />
              </div>
              <h2 className="text-xs font-semibold uppercase tracking-wider text-[var(--brand-600)]">
                {t("dashboard.checklist")}
              </h2>
              <span className="pill pill-muted">{checks.filter((c) => c.ok).length}/{checks.length}</span>
            </div>
            <div className="space-y-1">
              {checks.map((c) => (
                <Link
                  key={c.label}
                  to={c.to}
                  className="flex items-center gap-2 rounded-lg px-2 py-1.5 text-xs transition-colors hover:bg-[var(--brand-50)]"
                >
                  {c.ok ? (
                    <CheckCircle2 size={14} className="shrink-0 text-emerald-600" />
                  ) : (
                    <XCircle size={14} className="shrink-0 text-[var(--brand-300)]" />
                  )}
                  <span className={c.ok ? "text-[var(--brand-700)]" : "text-[var(--brand-500)]"}>{c.label}</span>
                  <ChevronRight size={12} className="ml-auto text-[var(--brand-300)]" />
                </Link>
              ))}
            </div>
          </div>

          {/* 最近工作区 */}
          <div className="surface-card p-4">
            <div className="mb-3 flex items-center gap-2">
              <div className="flex h-6 w-6 items-center justify-center rounded-lg bg-[var(--brand-100)] text-[var(--brand-500)]">
                <FolderKanban size={13} />
              </div>
              <h2 className="text-xs font-semibold uppercase tracking-wider text-[var(--brand-600)]">
                {t("dashboard.recent")}
              </h2>
              <Link to="/workspaces" className="ml-auto">
                <Button variant="ghost" size="sm">{t("dashboard.manage")}</Button>
              </Link>
            </div>
            {workspaceList.length === 0 ? (
              <div className="py-3 text-xs text-[var(--brand-400)]">{t("dashboard.recentEmpty")}</div>
            ) : (
              <div className="space-y-1">
                {workspaceList.slice(0, 3).map((w) => (
                  <div key={w.id} className="flex items-center gap-2 rounded-lg px-2 py-1.5 hover:bg-[var(--brand-50)]">
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-xs font-semibold text-[var(--brand-800)]">{w.name}</div>
                      <div className="truncate font-mono text-[10px] text-[var(--brand-400)]">{w.project_path}</div>
                    </div>
                    {([
                      { tool: "claude", label: "Claude", show: w.tool === "claude" || w.tool === "both" },
                      { tool: "codex", label: "Codex", show: w.tool === "codex" || w.tool === "both" },
                      { tool: "kimi", label: "Kimi", show: w.tool === "kimi" },
                    ] as const).filter((b) => b.show).map((b) => (
                      <Button
                        key={b.tool}
                        variant="primary"
                        size="sm"
                        disabled={launch.isPending}
                        onClick={() => launch.mutate({ id: w.id, tool: b.tool })}
                      >
                        <Play size={12} /> {b.label}
                      </Button>
                    ))}
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>

        {/* 工具列表 */}
        {isLoading ? (
          <div className="surface-card flex items-center justify-center gap-2 py-8 text-sm text-[var(--brand-500)]">
            <Loader2 className="animate-spin" size={16} /> {t("environment.checking")}
          </div>
        ) : (
          <div className="space-y-5">
            <div className="flex items-center gap-2">
              <div className="flex h-6 w-6 items-center justify-center rounded-lg bg-[var(--brand-100)] text-[var(--brand-500)]">
                <Cpu size={13} />
              </div>
              <h2 className="text-xs font-semibold uppercase tracking-wider text-[var(--brand-600)]">
                {t("environment.toolList")}
              </h2>
              <div className="section-divider" />
            </div>
            {groups.map((g) => {
              const Icon = categoryIcons[g.cat] || Terminal;
              const installedCount = g.items.filter((i) => i.installed).length;
              return (
                <section key={g.cat}>
                  <div className="mb-2 flex items-center gap-2">
                    <div className="flex h-6 w-6 items-center justify-center rounded-lg bg-[var(--brand-100)] text-[var(--brand-500)]">
                      <Icon size={13} />
                    </div>
                    <h2 className="text-xs font-semibold uppercase tracking-wider text-[var(--brand-600)]">
                      {t(`environment.category.${g.cat}`)}
                    </h2>
                    <span className="pill pill-muted">{installedCount}/{g.items.length}</span>
                    <div className="section-divider" />
                  </div>
                  <div className="surface-card overflow-hidden">
                    {g.items.map((t) => (
                      <ToolRow
                        key={t.key}
                        t={t}
                        pendingTarget={pendingTarget}
                        busy={mutation.isPending}
                        onAction={(kind) => {
                          if (t.install_target) mutation.mutate({ kind, target: t.install_target });
                        }}
                      />
                    ))}
                  </div>
                </section>
              );
            })}
          </div>
        )}
      </div>
    </>
  );
}

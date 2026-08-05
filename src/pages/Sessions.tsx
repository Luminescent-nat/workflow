import { useEffect, useRef, useState } from "react";
import { useQuery, useMutation } from "@tanstack/react-query";
import { useVirtualizer } from "@tanstack/react-virtual";
import { Loader2, FileDown, MessageSquare, Clock, Upload, Trash2 } from "lucide-react";
import clsx from "clsx";
import PageHeader from "@/components/PageHeader";
import Button from "@/components/Button";
import { useToast } from "@/components/Toast";
import { ipc, type SessionInfo } from "@/ipc";
import { useI18n } from "@/i18n";

const TOOL_STORAGE_KEY = "ui.sessions.tool";
const SOURCE_STORAGE_KEY = "ui.sessions.source";
const THINKING_STORAGE_KEY = "ui.sessions.thinking";

function fmtSize(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

interface PreviewState {
  session: SessionInfo;
  text: string;
  nextOffset: number | null;
}

export default function Sessions() {
  const { t } = useI18n();
  const toast = useToast();
  const [tool, setToolState] = useState(() => localStorage.getItem(TOOL_STORAGE_KEY) ?? "claude");
  const { data: sourcesData } = useQuery({ queryKey: ["conversationSources"], queryFn: ipc.listConversationSources });
  const { data: workspaces } = useQuery({ queryKey: ["workspaces"], queryFn: ipc.listWorkspaces });
  const sources = sourcesData ?? [];
  const source = sources.find((s) => s.id === tool);
  const workspaceList = workspaces ?? [];
  const [sessionSource, setSessionSourceState] = useState(() => localStorage.getItem(SOURCE_STORAGE_KEY) ?? "global");
  const workspaceCapable = source?.workspace_dir_name != null;
  const selectedWorkspace = workspaceCapable && sessionSource !== "global" ? workspaceList.find((w) => w.id === sessionSource) ?? null : null;
  const { data: joinedDir } = useQuery({
    queryKey: ["joinPath", selectedWorkspace?.project_path, source?.workspace_dir_name],
    queryFn: () => ipc.joinPath([selectedWorkspace!.project_path, ".aiconsole", source!.workspace_dir_name!]),
    enabled: selectedWorkspace != null && source?.workspace_dir_name != null,
  });
  const configDir = selectedWorkspace ? joinedDir : undefined;
  const sessionsQuery = useQuery({
    queryKey: ["sessions", tool, configDir],
    queryFn: () => ipc.listSessions(tool, configDir),
    enabled: !selectedWorkspace || configDir != null,
  });
  const { data, refetch } = sessionsQuery;
  const isLoading = sessionsQuery.isLoading || (selectedWorkspace != null && configDir == null);
  const [thinking, setThinkingState] = useState(() => localStorage.getItem(THINKING_STORAGE_KEY) === "1");
  const [search, setSearch] = useState("");
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [confirmPath, setConfirmPath] = useState<string | null>(null);
  const [confirmBatch, setConfirmBatch] = useState(false);
  const [preview, setPreview] = useState<PreviewState | null>(null);
  const previewKeyRef = useRef<string | null>(null);
  const listRef = useRef<HTMLDivElement>(null);

  const setThinking = (v: boolean) => {
    setThinkingState(v);
    localStorage.setItem(THINKING_STORAGE_KEY, v ? "1" : "0");
  };
  const setSessionSource = (v: string) => {
    setSessionSourceState(v);
    localStorage.setItem(SOURCE_STORAGE_KEY, v);
  };

  const exportM = useMutation({
    mutationFn: async (s: SessionInfo) => {
      const dir = await ipc.pickExportDir(s.cwd ?? undefined);
      if (dir == null) return null;
      return ipc.exportSession(tool, s.path, thinking, dir);
    },
    onSuccess: (out) => { if (out) toast.push({ ok: true, text: t("sessions.exported", { path: out }) }); },
    onError: (e) => toast.push({ ok: false, text: String(e) }),
  });
  const del = useMutation({
    mutationFn: (path: string) => ipc.deleteSession(path),
    onSuccess: (_r, path) => {
      setConfirmPath(null);
      setSelected((cur) => { const next = new Set(cur); next.delete(path); return next; });
      if (preview?.session.path === path) { setPreview(null); previewKeyRef.current = null; }
      toast.push({ ok: true, text: t("sessions.deleted") });
      refetch();
    },
    onError: (e) => toast.push({ ok: false, text: String(e) }),
  });
  /** 载入第一页预览。 */
  const previewM = useMutation({
    mutationFn: (s: SessionInfo) => ipc.previewSession(tool, s.path, thinking),
    onSuccess: (chunk, s) => setPreview({ session: s, text: chunk.text, nextOffset: chunk.next_offset }),
    onError: (e) => toast.push({ ok: false, text: String(e) }),
  });
  /** 追加下一页预览(长会话分片加载)。 */
  const loadMoreM = useMutation({
    mutationFn: (offset: number) => ipc.previewSession(tool, preview!.session.path, thinking, offset),
    onSuccess: (chunk) =>
      setPreview((cur) => (cur ? { ...cur, text: cur.text + chunk.text, nextOffset: chunk.next_offset } : cur)),
    onError: (e) => toast.push({ ok: false, text: String(e) }),
  });
  const batchExportM = useMutation({
    mutationFn: async (paths: string[]) => {
      const dir = await ipc.pickExportDir(undefined);
      if (dir == null) return null;
      for (const p of paths) {
        await ipc.exportSession(tool, p, thinking, dir);
      }
      return { dir, n: paths.length };
    },
    onSuccess: (r) => {
      if (r) {
        setSelected(new Set());
        toast.push({ ok: true, text: t("sessions.batchExported", { n: r.n, path: r.dir }) });
      }
    },
    onError: (e) => toast.push({ ok: false, text: String(e) }),
  });
  const batchDel = useMutation({
    mutationFn: async (paths: string[]) => {
      for (const p of paths) {
        await ipc.deleteSession(p);
      }
      return paths.length;
    },
    onSuccess: (n) => {
      setConfirmBatch(false);
      setSelected(new Set());
      setPreview(null);
      previewKeyRef.current = null;
      toast.push({ ok: true, text: t("sessions.batchDeleted", { n }) });
      refetch();
    },
    onError: (e) => toast.push({ ok: false, text: String(e) }),
  });
  const importM = useMutation({
    mutationFn: async () => {
      const file = await ipc.pickFile(["json"]);
      if (file == null) return null;
      return ipc.importChatgpt(file);
    },
    onSuccess: (n) => {
      if (n != null) {
        toast.push({ ok: true, text: t("sessions.imported", { n }) });
        refetch();
      }
    },
    onError: (e) => toast.push({ ok: false, text: String(e) }),
  });

  const list = data ?? [];
  const q = search.trim().toLowerCase();
  const filtered = q ? list.filter((s) => s.title.toLowerCase().includes(q)) : list;

  // 仅在来源/目录/思考开关(或列表首次就绪)变化时自动预览第一条;点击卡片手动预览。
  useEffect(() => {
    if (isLoading) return;
    const sessions = data ?? [];
    if (sessions.length === 0) {
      previewKeyRef.current = null;
      setPreview(null);
      return;
    }
    const key = `${tool}|${configDir ?? ""}|${thinking}`;
    if (previewKeyRef.current === key) return;
    previewKeyRef.current = key;
    const current = preview?.session;
    const next = current && sessions.some((s) => s.path === current.path) ? current : sessions[0];
    previewM.mutate(next);
  }, [data, isLoading, thinking, tool, configDir, preview, previewM]);

  const toggleSelect = (path: string) =>
    setSelected((cur) => {
      const next = new Set(cur);
      if (next.has(path)) {
        next.delete(path);
      } else {
        next.add(path);
      }
      return next;
    });

  const switchTool = (id: string) => {
    setToolState(id);
    localStorage.setItem(TOOL_STORAGE_KEY, id);
    setSelected(new Set());
    setConfirmPath(null);
    setConfirmBatch(false);
  };

  /** 会话卡片虚拟滚动:长历史列表只渲染可视区。 */
  const virtualizer = useVirtualizer({
    count: filtered.length,
    getScrollElement: () => listRef.current,
    estimateSize: () => 118,
    overscan: 8,
  });

  return (
    <>
      <PageHeader title={t("sessions.title")} description={t("sessions.description")} />
      <div className="px-6 py-5">
        <div className="mb-4 flex flex-wrap items-center gap-2.5">
          <div className="inline-flex rounded-lg border border-[var(--brand-200)] bg-white p-0.5">
            {sources.map((s) => (
              <button key={s.id} onClick={() => switchTool(s.id)} className={clsx("rounded-md px-3 py-1 text-xs font-semibold transition-all", tool === s.id ? "bg-[var(--accent-600)] text-white shadow-sm" : "text-[var(--brand-500)] hover:bg-[var(--brand-50)]")}>
                {s.name}
              </button>
            ))}
          </div>
          {workspaceCapable && (
            <select className="form-input w-auto" value={sessionSource} onChange={(e) => { setPreview(null); setSessionSource(e.target.value); setSelected(new Set()); setConfirmPath(null); setConfirmBatch(false); }}>
              <option value="global">{t("sessions.globalHistory")}</option>
              {workspaceList.map((w) => <option key={w.id} value={w.id}>{t("sessions.workspaceSource", { name: w.name })}</option>)}
            </select>
          )}
          <label className="flex items-center gap-2 rounded-lg border border-[var(--brand-200)] bg-white px-3 py-1.5 text-xs text-[var(--brand-700)]">
            <input type="checkbox" checked={thinking} onChange={(e) => setThinking(e.target.checked)} className="rounded border-[var(--brand-300)]" />
            {t("sessions.includeThinking")}
          </label>
          <input className="form-input w-44" value={search} onChange={(e) => setSearch(e.target.value)} placeholder={t("sessions.search")} />
          {configDir && <span className="text-[11px] text-[var(--brand-400)]">{t("sessions.source")}{configDir}</span>}
        </div>
        {tool === "chatgpt" && (
          <div className="mb-4 flex flex-wrap items-center gap-2.5 rounded-xl border border-[var(--brand-200)] bg-white px-3 py-2.5">
            <Button variant="default" size="sm" disabled={importM.isPending} onClick={() => importM.mutate()}>
              {importM.isPending ? <Loader2 className="animate-spin" size={13} /> : <Upload size={13} />}
              {t("sessions.importChatgpt")}
            </Button>
            <span className="text-[11px] text-[var(--brand-400)]">{t("sessions.importHint")}</span>
          </div>
        )}
        {selected.size > 0 && (
          <div className="mb-4 flex flex-wrap items-center gap-2 rounded-xl border border-[var(--accent-100)] bg-[var(--accent-50)] px-3 py-2">
            <span className="mr-1 text-xs font-semibold text-[var(--accent-700)]">{t("sessions.selected", { n: selected.size })}</span>
            <Button variant="default" size="sm" disabled={batchExportM.isPending || batchDel.isPending} onClick={() => batchExportM.mutate([...selected])}>
              {batchExportM.isPending ? <Loader2 className="animate-spin" size={13} /> : <FileDown size={13} />}
              {t("sessions.batchExport")}
            </Button>
            {confirmBatch ? (
              <>
                <Button variant="danger" size="sm" disabled={batchDel.isPending} onClick={() => batchDel.mutate([...selected])}>
                  {batchDel.isPending && <Loader2 className="animate-spin" size={13} />}
                  {t("common.confirmDelete")}
                </Button>
                <Button variant="ghost" size="sm" onClick={() => setConfirmBatch(false)}>{t("common.cancel")}</Button>
              </>
            ) : (
              <Button variant="ghost" size="sm" disabled={batchExportM.isPending} onClick={() => setConfirmBatch(true)}>
                <Trash2 size={13} /> {t("sessions.batchDelete")}
              </Button>
            )}
          </div>
        )}
        {isLoading ? (
          <div className="text-sm text-[var(--brand-500)]">{t("common.loading")}</div>
        ) : filtered.length === 0 ? (
          <div className="empty-state">
            <MessageSquare size={36} className="mb-2 text-[var(--brand-300)]" />
            {list.length === 0 ? t("sessions.empty", { tool: source?.name ?? tool }) : t("sessions.searchEmpty")}
          </div>
        ) : (
          <div className="grid gap-4 lg:grid-cols-[minmax(340px,1fr)_minmax(360px,42%)]">
            <div ref={listRef} className="max-h-[calc(100vh-200px)] min-h-[420px] overflow-auto pr-1">
              <div style={{ height: virtualizer.getTotalSize(), position: "relative" }}>
                {virtualizer.getVirtualItems().map((vi) => {
                  const s = filtered[vi.index];
                  const active = preview?.session.path === s.path;
                  return (
                    <div
                      key={s.path}
                      data-index={vi.index}
                      ref={virtualizer.measureElement}
                      style={{ position: "absolute", top: 0, left: 0, width: "100%", transform: `translateY(${vi.start}px)` }}
                      className="pb-2"
                    >
                      <div
                        role="button"
                        tabIndex={0}
                        onClick={() => previewM.mutate(s)}
                        onKeyDown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); previewM.mutate(s); } }}
                        className={clsx("surface-card cursor-pointer p-3 transition-all duration-150 hover:shadow-sm", active && "border-[var(--accent-500)] ring-1 ring-[var(--accent-100)] shadow-sm")}
                      >
                        <div className="min-w-0">
                          <div className="flex items-center gap-2">
                            <input
                              type="checkbox"
                              checked={selected.has(s.path)}
                              onClick={(e) => e.stopPropagation()}
                              onChange={() => toggleSelect(s.path)}
                              className="shrink-0 rounded border-[var(--brand-300)]"
                            />
                            <div className={clsx("h-2 w-2 rounded-full", active ? "bg-[var(--accent-600)]" : "bg-[var(--brand-300)]")} />
                            <div className="truncate text-sm font-semibold text-[var(--brand-800)]">{s.title}</div>
                          </div>
                          <div className="mt-1 flex items-center gap-1 text-[11px] text-[var(--brand-400)]">
                            <Clock size={10} />
                            {s.modified} · {fmtSize(s.size)}
                          </div>
                        </div>
                        <div className="mt-3 flex flex-wrap items-center gap-1.5">
                          <Button variant="default" size="sm" disabled={exportM.isPending} onClick={(e) => { e.stopPropagation(); exportM.mutate(s); }}>
                            {exportM.isPending && exportM.variables?.path === s.path ? <Loader2 className="animate-spin" size={13} /> : <FileDown size={13} />}
                            {t("sessions.exportMd")}
                          </Button>
                          {confirmPath === s.path ? (
                            <>
                              <Button variant="danger" size="sm" disabled={del.isPending} onClick={(e) => { e.stopPropagation(); del.mutate(s.path); }}>{t("common.confirmDelete")}</Button>
                              <Button variant="ghost" size="sm" onClick={(e) => { e.stopPropagation(); setConfirmPath(null); }}>{t("common.cancel")}</Button>
                            </>
                          ) : (
                            <Button variant="ghost" size="sm" onClick={(e) => { e.stopPropagation(); setConfirmPath(s.path); }}><Trash2 size={13} /></Button>
                          )}
                        </div>
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
            <aside className="surface-card max-h-[calc(100vh-200px)] min-h-[420px] overflow-hidden">
              <div className="flex h-11 items-center justify-between border-b border-[var(--brand-100)] px-4">
                <div className="min-w-0">
                  <div className="truncate text-sm font-semibold text-[var(--brand-800)]">{preview?.session.title ?? t("sessions.previewTitle")}</div>
                  {preview && <div className="truncate text-[11px] text-[var(--brand-400)]">{preview.session.path}</div>}
                </div>
              </div>
              <div className="h-[calc(100%-2.75rem)] overflow-auto bg-[var(--brand-50)]/50 p-4">
                {preview ? (
                  <>
                    <pre className="whitespace-pre-wrap break-words text-sm leading-6 text-[var(--brand-800)]">{preview.text || t("sessions.emptySession")}</pre>
                    {preview.nextOffset != null && (
                      <div className="mt-3 flex justify-center border-t border-[var(--brand-100)] pt-3">
                        <Button
                          variant="default"
                          size="sm"
                          disabled={loadMoreM.isPending}
                          onClick={() => loadMoreM.mutate(preview.nextOffset!)}
                        >
                          {loadMoreM.isPending && <Loader2 className="animate-spin" size={13} />}
                          {t("sessions.loadMore")}
                        </Button>
                      </div>
                    )}
                  </>
                ) : (
                  <div className="flex h-full items-center justify-center text-xs text-[var(--brand-400)]">{t("sessions.previewHint")}</div>
                )}
              </div>
            </aside>
          </div>
        )}
      </div>
    </>
  );
}

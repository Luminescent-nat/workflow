import { useState } from "react";
import { useQuery, useMutation, useQueryClient } from "@tanstack/react-query";
import { AlertTriangle, CheckCircle2, ChevronDown, Download, Loader2, Pencil, Plus, Trash2, Copy, ListOrdered, Users, Terminal, Shield, BookOpen, Command, X } from "lucide-react";
import clsx from "clsx";
import PageHeader from "@/components/PageHeader";
import Button from "@/components/Button";
import Modal from "@/components/Modal";
import ConfirmButton from "@/components/ConfirmButton";
import { useToast } from "@/components/Toast";
import { ipc, type RolePack, type TemplateFile, type WorkflowStep } from "@/ipc";
import { categoryLabel, sortedCategories, ROLE_CATEGORY_ORDER } from "@/roleCategories";
import { useI18n, useLocal } from "@/i18n";

type RoleTarget = "claude" | "codex" | "kimi";

const ROLE_TARGETS: RoleTarget[] = ["claude", "codex", "kimi"];
const scopeFor = (target: RoleTarget) =>
  target === "claude" ? "global" : target === "codex" ? "codex-global" : "kimi-global";
const targetLabel = (target: RoleTarget) =>
  target === "claude" ? "Claude" : target === "codex" ? "Codex" : "Kimi";
const targetApplied = (pack: RolePack, target: RoleTarget) =>
  target === "claude" ? pack.claude_applied : target === "codex" ? pack.codex_applied : (pack.kimi_applied ?? false);
const targetHome = (target: RoleTarget) =>
  target === "claude" ? "~/.claude" : target === "codex" ? "~/.codex" : "~/.kimi-code";
const targetMemoryFile = (target: RoleTarget) =>
  target === "claude" ? "CLAUDE.md" : "AGENTS.md";
const applySuccessKey = (target: RoleTarget) =>
  target === "claude" ? "roles.applyClaudeSuccess" : target === "codex" ? "roles.applyCodexSuccess" : "roles.applyKimiSuccess";

const SELECTED_STORAGE_KEY = "ui.roles.selected";

/** 新建角色包时由名称自动生成 id:转小写、非 [a-z0-9] 折叠为 -。 */
const slugify = (s: string) =>
  s.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");

const emptyPack = (): RolePack => ({
  id: "", name: "", description: "", category: ROLE_CATEGORY_ORDER[0],
  steps: [], agents: [], commands: [], memory: null,
  applied: false, claude_applied: false, codex_applied: false, kimi_applied: false,
});

function StatusPill({ active, label }: { active: boolean; label: string }) {
  return (
    <span className={clsx("pill", active ? "pill-success" : "pill-muted")}>
      {active && <CheckCircle2 size={9} />}
      {label}
    </span>
  );
}

function RoleListItem({ pack, selected, confirming, deleting, onSelect, onEdit, onDeleteAsk, onDeleteConfirm, onDeleteCancel }: {
  pack: RolePack; selected: boolean; confirming: boolean; deleting: boolean;
  onSelect: () => void; onEdit: () => void;
  onDeleteAsk: () => void; onDeleteConfirm: () => void; onDeleteCancel: () => void;
}) {
  const { t } = useI18n();
  const local = useLocal();
  const isUser = pack.source === "user";
  return (
    <div
      role="button"
      tabIndex={0}
      onClick={onSelect}
      onKeyDown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); onSelect(); } }}
      className={clsx(
        "surface-card w-full cursor-pointer p-3.5 text-left transition-all duration-150",
        selected
          ? "border-[var(--accent-500)] ring-1 ring-[var(--accent-100)] shadow-sm"
          : "surface-card-hover",
      )}
    >
      <div className="flex min-w-0 items-center gap-2">
        <div className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg bg-[var(--brand-100)] text-[var(--brand-500)]">
          <Users size={13} />
        </div>
        <span className="min-w-0 truncate text-sm font-semibold text-[var(--brand-900)]">{local(`catalog.role.${pack.id}.name`, pack.name)}</span>
        {isUser && (
          <span className="shrink-0 rounded-md bg-[var(--accent-50)] px-1.5 py-0.5 text-[10px] font-bold text-[var(--accent-700)]">{t("roles.customBadge")}</span>
        )}
      </div>
      <div className="mt-1 line-clamp-2 text-[11px] leading-4 text-[var(--brand-500)]">{local(`catalog.role.${pack.id}.description`, pack.description)}</div>
      <div className="mt-2 flex items-center gap-2.5">
        {ROLE_TARGETS.map((target) => (
          <span
            key={target}
            className="flex items-center gap-1"
            title={t(targetApplied(pack, target) ? "roles.targetApplied" : "roles.targetNotApplied", { target: targetLabel(target) })}
          >
            <span className={clsx("h-1.5 w-1.5 rounded-full", targetApplied(pack, target) ? "bg-emerald-500" : "bg-[var(--brand-300)]")} />
            <span className="text-[10px] font-medium text-[var(--brand-400)]">{targetLabel(target)}</span>
          </span>
        ))}
      </div>
      <div className="mt-1.5 flex items-center justify-between gap-2">
        <span className="text-[10px] font-medium text-[var(--brand-400)]">
          {pack.agents.length} agents · {pack.commands.length} commands · {pack.memory ? t("roles.memory") : t("roles.noMemory")}
        </span>
        {isUser && (
          <span className="flex shrink-0 items-center gap-1" onClick={(e) => e.stopPropagation()}>
            {confirming ? (
              <>
                <Button variant="danger" size="sm" disabled={deleting} onClick={onDeleteConfirm}>{t("common.confirmDelete")}</Button>
                <Button variant="ghost" size="sm" onClick={onDeleteCancel}>{t("common.cancel")}</Button>
              </>
            ) : (
              <>
                <Button variant="ghost" size="sm" title={t("common.edit")} onClick={onEdit}><Pencil size={12} /></Button>
                <Button variant="ghost" size="sm" title={t("common.remove")} onClick={onDeleteAsk}><Trash2 size={12} /></Button>
              </>
            )}
          </span>
        )}
      </div>
    </div>
  );
}

function GuideCard({ pack, target, onClose }: { pack: RolePack; target: RoleTarget; onClose: () => void }) {
  const { t } = useI18n();
  return (
    <div className="mb-4 rounded-xl border border-[var(--accent-100)] bg-[var(--accent-50)] px-4 py-3 animate-fade-in">
      <div className="flex items-center justify-between gap-2">
        <div className="text-xs font-semibold text-[var(--accent-700)]">
          {t("roles.guide.title", { name: pack.name, target: targetLabel(target) })}
        </div>
        <button
          onClick={onClose}
          className="flex h-6 w-6 shrink-0 items-center justify-center rounded-lg text-[var(--accent-400)] transition-colors hover:bg-[var(--accent-100)] hover:text-[var(--accent-700)]"
        >
          <X size={13} />
        </button>
      </div>
      {pack.steps.length > 0 && (
        <ol className="mt-2 space-y-1.5">
          {pack.steps.map((s, i) => (
            <li key={`${i}-${s.name}`} className="flex items-center gap-2">
              <span className="flex h-4 w-4 shrink-0 items-center justify-center rounded-full bg-[var(--accent-100)] text-[9px] font-bold text-[var(--accent-700)]">{i + 1}</span>
              <span className="text-xs font-medium text-[var(--brand-700)]">{s.name}</span>
              {s.command && (
                <span className="rounded-md bg-white px-1.5 py-0.5 font-mono text-[10px] font-semibold text-[var(--accent-700)]">/{s.command}</span>
              )}
            </li>
          ))}
        </ol>
      )}
      <div className="mt-2 text-[11px] leading-4 text-[var(--brand-500)]">{t("roles.guide.hint")}</div>
    </div>
  );
}

function RolePackEditor({ draft, isNew, submitting, onChange, onSubmit }: {
  draft: RolePack; isNew: boolean; submitting: boolean;
  onChange: (p: RolePack) => void; onSubmit: () => void;
}) {
  const { t } = useI18n();
  const local = useLocal();
  const [idTouched, setIdTouched] = useState(!isNew);
  const set = (patch: Partial<RolePack>) => onChange({ ...draft, ...patch });
  const setStep = (i: number, patch: Partial<WorkflowStep>) =>
    set({ steps: draft.steps.map((s, j) => (j === i ? { ...s, ...patch } : s)) });
  const setAgent = (i: number, patch: Partial<TemplateFile>) =>
    set({ agents: draft.agents.map((a, j) => (j === i ? { ...a, ...patch } : a)) });
  const setCommand = (i: number, patch: Partial<TemplateFile>) =>
    set({ commands: draft.commands.map((c, j) => (j === i ? { ...c, ...patch } : c)) });
  const labelCls = "mb-1.5 block text-xs font-semibold text-[var(--brand-700)]";
  return (
    <form onSubmit={(e) => { e.preventDefault(); onSubmit(); }} className="max-h-[75vh] space-y-4 overflow-y-auto pr-1">
      <div className="grid gap-3 sm:grid-cols-2">
        <label className="block">
          <span className={labelCls}>{t("roles.editor.name")}</span>
          <input
            className="form-input" value={draft.name} required
            onChange={(e) => {
              const name = e.target.value;
              if (isNew && !idTouched) onChange({ ...draft, name, id: slugify(name) });
              else set({ name });
            }}
          />
        </label>
        <label className="block">
          <span className={labelCls}>{t("roles.editor.id")}</span>
          <input
            className="form-input font-mono" value={draft.id} required disabled={!isNew}
            onChange={(e) => { setIdTouched(true); set({ id: e.target.value }); }}
          />
        </label>
      </div>
      <div className="grid gap-3 sm:grid-cols-2">
        <label className="block">
          <span className={labelCls}>{t("roles.editor.category")}</span>
          <select className="form-input" value={draft.category} onChange={(e) => set({ category: e.target.value })}>
            {ROLE_CATEGORY_ORDER.map((c) => <option key={c} value={c}>{categoryLabel(local, c)}</option>)}
          </select>
        </label>
        <label className="block">
          <span className={labelCls}>{t("roles.editor.description")}</span>
          <input className="form-input" value={draft.description} onChange={(e) => set({ description: e.target.value })} />
        </label>
      </div>

      <div>
        <span className={labelCls}>{t("roles.editor.steps")}</span>
        <div className="space-y-1.5">
          {draft.steps.map((s, i) => (
            <div key={i} className="flex items-center gap-1.5">
              <input className="form-input" placeholder={t("roles.editor.stepName")} value={s.name} onChange={(e) => setStep(i, { name: e.target.value })} />
              <input className="form-input" placeholder={t("roles.editor.stepDesc")} value={s.description} onChange={(e) => setStep(i, { description: e.target.value })} />
              <input className="form-input w-28 shrink-0 font-mono" placeholder={t("roles.editor.stepCommand")} value={s.command ?? ""} onChange={(e) => setStep(i, { command: e.target.value || null })} />
              <Button type="button" variant="ghost" size="sm" onClick={() => set({ steps: draft.steps.filter((_, j) => j !== i) })}><Trash2 size={12} /></Button>
            </div>
          ))}
        </div>
        <Button type="button" variant="default" size="sm" className="mt-1.5" onClick={() => set({ steps: [...draft.steps, { name: "", description: "", command: null }] })}>
          <Plus size={12} /> {t("roles.editor.addStep")}
        </Button>
      </div>

      <div>
        <span className={labelCls}>{t("roles.editor.agents")}</span>
        <div className="space-y-1.5">
          {draft.agents.map((a, i) => (
            <div key={i} className="flex items-start gap-1.5">
              <input className="form-input w-32 shrink-0 font-mono" placeholder={t("roles.editor.fileName")} value={a.name} onChange={(e) => setAgent(i, { name: e.target.value })} />
              <textarea className="form-input font-mono" rows={3} placeholder={t("roles.editor.content")} value={a.content} onChange={(e) => setAgent(i, { content: e.target.value })} />
              <Button type="button" variant="ghost" size="sm" onClick={() => set({ agents: draft.agents.filter((_, j) => j !== i) })}><Trash2 size={12} /></Button>
            </div>
          ))}
        </div>
        <Button type="button" variant="default" size="sm" className="mt-1.5" onClick={() => set({ agents: [...draft.agents, { name: "", content: "" }] })}>
          <Plus size={12} /> {t("roles.editor.addAgent")}
        </Button>
      </div>

      <div>
        <span className={labelCls}>{t("roles.editor.commands")}</span>
        <div className="space-y-1.5">
          {draft.commands.map((c, i) => (
            <div key={i} className="flex items-start gap-1.5">
              <input className="form-input w-32 shrink-0 font-mono" placeholder={t("roles.editor.fileName")} value={c.name} onChange={(e) => setCommand(i, { name: e.target.value })} />
              <textarea className="form-input font-mono" rows={3} placeholder={t("roles.editor.content")} value={c.content} onChange={(e) => setCommand(i, { content: e.target.value })} />
              <Button type="button" variant="ghost" size="sm" onClick={() => set({ commands: draft.commands.filter((_, j) => j !== i) })}><Trash2 size={12} /></Button>
            </div>
          ))}
        </div>
        <Button type="button" variant="default" size="sm" className="mt-1.5" onClick={() => set({ commands: [...draft.commands, { name: "", content: "" }] })}>
          <Plus size={12} /> {t("roles.editor.addCommand")}
        </Button>
      </div>

      <label className="block">
        <span className={labelCls}>{t("roles.editor.memory")}</span>
        <textarea className="form-input font-mono" rows={4} value={draft.memory ?? ""} onChange={(e) => set({ memory: e.target.value || null })} />
      </label>

      <div className="flex justify-end gap-2 pt-2">
        <Button type="submit" variant="primary" disabled={submitting}>
          {submitting && <Loader2 className="animate-spin" size={13} />}
          {t("common.save")}
        </Button>
      </div>
    </form>
  );
}

function RoleDetails({ pack, busy, onApply, onRemove }: {
  pack: RolePack | null; busy: boolean; onApply: (t: RoleTarget) => void; onRemove: (t: RoleTarget) => void;
}) {
  const { t } = useI18n();
  const local = useLocal();
  const [expanded, setExpanded] = useState<string | null>(null);
  const toggleExpanded = (key: string) => setExpanded((cur) => (cur === key ? null : key));
  if (!pack) {
    return (
      <div className="empty-state">
        <Shield size={36} className="mb-2 text-[var(--brand-300)]" />
        {t("roles.noPacks")}
      </div>
    );
  }
  return (
    <div className="surface-card min-w-0 overflow-hidden">
      <div className="border-b border-[var(--brand-100)] px-5 py-4">
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <div className="flex h-9 w-9 items-center justify-center rounded-xl bg-[var(--brand-100)] text-[var(--brand-600)]">
            <BookOpen size={16} />
          </div>
          <h2 className="text-sm font-semibold text-[var(--brand-900)]">{local(`catalog.role.${pack.id}.name`, pack.name)}</h2>
          {ROLE_TARGETS.map((target) => (
            <StatusPill key={target} active={targetApplied(pack, target)} label={t(targetApplied(pack, target) ? "roles.targetApplied" : "roles.targetNotApplied", { target: targetLabel(target) })} />
          ))}
        </div>
        <p className="mt-1.5 text-xs leading-5 text-[var(--brand-600)]">{local(`catalog.role.${pack.id}.description`, pack.description)}</p>
      </div>

      <div className="grid gap-3 border-b border-[var(--brand-100)] p-5 lg:grid-cols-3">
        {ROLE_TARGETS.map((target) => (
          <div key={target} className="surface-card bg-[var(--brand-50)]/60 p-4">
            <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <div className="flex h-7 w-7 items-center justify-center rounded-lg bg-white text-[var(--brand-600)] shadow-xs">
                  <Command size={13} />
                </div>
                <div className="text-sm font-semibold text-[var(--brand-800)]">{targetLabel(target)}</div>
              </div>
              <StatusPill active={targetApplied(pack, target)} label={targetApplied(pack, target) ? t("roles.applied") : t("roles.notApplied")} />
            </div>
            <div className="mb-3 rounded-lg bg-white px-3 py-2 text-xs leading-5 text-[var(--brand-500)] shadow-xs">
              {target === "kimi"
                ? t("roles.writeTargetKimi", { home: targetHome(target) })
                : t("roles.writeTarget", {
                    home: targetHome(target),
                    memory: pack.memory ? t("roles.memorySuffix", { file: targetMemoryFile(target) }) : "",
                  })}
            </div>
            <div className="grid grid-cols-2 gap-2">
              <Button className="justify-center" variant="primary" size="sm" disabled={busy} onClick={() => onApply(target)}>
                <Download size={13} /> {t("common.apply")}
              </Button>
              <ConfirmButton
                className="justify-center"
                variant="danger"
                size="sm"
                busy={busy}
                confirmLabel={t("common.confirmRemove")}
                cancelLabel={t("common.cancel")}
                onConfirm={() => onRemove(target)}
              >
                <Trash2 size={13} /> {t("common.remove")}
              </ConfirmButton>
            </div>
          </div>
        ))}
      </div>

      {pack.steps.length > 0 && (
        <section className="border-b border-[var(--brand-100)] p-5">
          <h3 className="mb-3 flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wider text-[var(--brand-400)]">
            <ListOrdered size={11} /> {local("roles.steps", "工作流步骤")}
          </h3>
          <ol className="space-y-2.5">
            {pack.steps.map((s, i) => (
              <li key={`${i}-${s.name}`} className="flex items-start gap-2.5">
                <div className="mt-0.5 flex h-5 w-5 shrink-0 items-center justify-center rounded-full bg-[var(--accent-100)] text-[10px] font-bold text-[var(--accent-700)]">
                  {i + 1}
                </div>
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="text-xs font-semibold text-[var(--brand-800)]">{s.name}</span>
                    {s.command && (
                      <span className="rounded-md bg-[var(--accent-50)] px-1.5 py-0.5 font-mono text-[10px] font-semibold text-[var(--accent-700)]">/{s.command}</span>
                    )}
                  </div>
                  <div className="mt-0.5 text-[11px] leading-4 text-[var(--brand-500)]">{s.description}</div>
                </div>
              </li>
            ))}
          </ol>
        </section>
      )}

      <div className="grid gap-4 p-5 xl:grid-cols-2">
        <section className="min-w-0">
          <h3 className="mb-2 flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wider text-[var(--brand-400)]">
            <Users size={11} /> Agents
          </h3>
          <div className="space-y-1.5">
            {pack.agents.map((a) => {
              const open = expanded === `agent:${a.name}`;
              return (
                <div key={a.name} className="rounded-lg bg-[var(--brand-50)]">
                  <button type="button" onClick={() => toggleExpanded(`agent:${a.name}`)} className="flex w-full items-center gap-2 px-3 py-2 text-left">
                    <div className="h-1.5 w-1.5 shrink-0 rounded-full bg-emerald-400" />
                    <div className="break-all font-mono text-xs font-semibold text-[var(--brand-700)]">{a.name}</div>
                    <ChevronDown size={12} className={clsx("ml-auto shrink-0 text-[var(--brand-400)] transition-transform", open && "rotate-180")} />
                  </button>
                  {open && (
                    <pre className="max-h-64 overflow-auto whitespace-pre-wrap break-words px-3 pb-2.5 text-[11px] leading-4 text-[var(--brand-500)]">{a.content}</pre>
                  )}
                </div>
              );
            })}
          </div>
          <div className="mt-2 text-[11px] leading-4 text-[var(--brand-400)]">{t("roles.agentsClaudeOnly")}</div>
        </section>

        <section className="min-w-0">
          <h3 className="mb-2 flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wider text-[var(--brand-400)]">
            <Terminal size={11} /> Commands
          </h3>
          {pack.commands.length === 0 ? (
            <div className="rounded-lg border border-dashed border-[var(--brand-200)] p-4 text-xs text-[var(--brand-400)]">{t("roles.noCommands")}</div>
          ) : (
            <div className="space-y-1.5">
              {pack.commands.map((c) => {
                const open = expanded === `command:${c.name}`;
                return (
                  <div key={c.name} className="rounded-lg bg-[var(--accent-50)]">
                    <button type="button" onClick={() => toggleExpanded(`command:${c.name}`)} className="flex w-full items-center gap-2 px-3 py-2 text-left">
                      <div className="h-1.5 w-1.5 shrink-0 rounded-full bg-[var(--accent-500)]" />
                      <div className="break-all font-mono text-xs font-semibold text-[var(--accent-700)]">/{c.name}</div>
                      <ChevronDown size={12} className={clsx("ml-auto shrink-0 text-[var(--accent-400)] transition-transform", open && "rotate-180")} />
                    </button>
                    {open && (
                      <pre className="max-h-64 overflow-auto whitespace-pre-wrap break-words px-3 pb-2.5 text-[11px] leading-4 text-[var(--accent-700)]">{c.content}</pre>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </section>
      </div>
    </div>
  );
}

export default function Roles() {
  const { t } = useI18n();
  const local = useLocal();
  const toast = useToast();
  const qc = useQueryClient();
  const { data, isLoading } = useQuery({ queryKey: ["roles"], queryFn: ipc.listRoles });
  const [draft, setDraft] = useState<RolePack | null>(null);
  const [draftIsNew, setDraftIsNew] = useState(true);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [guide, setGuide] = useState<{ pack: RolePack; target: RoleTarget } | null>(null);

  // 派生数据与选中状态声明在前,避免 mutations 闭包引用后声明变量(TDZ 隐患)。
  const packs = data?.packs ?? [];
  const installers = data?.installers ?? [];
  const loadErrors = data?.errors ?? [];
  const [selectedId, setSelectedIdState] = useState<string | null>(() =>
    localStorage.getItem(SELECTED_STORAGE_KEY),
  );
  const setSelectedId = (id: string | null) => {
    setSelectedIdState(id);
    if (id) localStorage.setItem(SELECTED_STORAGE_KEY, id);
    else localStorage.removeItem(SELECTED_STORAGE_KEY);
  };

  const invalidate = () => qc.invalidateQueries({ queryKey: ["roles"] });
  const apply = useMutation({
    mutationFn: ({ id, target }: { id: string; target: RoleTarget }) => ipc.applyRole(id, scopeFor(target)),
    onSuccess: (_v, vars) => {
      toast.push({ ok: true, text: t(applySuccessKey(vars.target)) });
      const pack = packs.find((p) => p.id === vars.id);
      if (pack) setGuide({ pack, target: vars.target });
      invalidate();
    },
    onError: (e) => toast.push({ ok: false, text: String(e) }),
  });
  const remove = useMutation({
    mutationFn: ({ id, target }: { id: string; target: RoleTarget }) => ipc.removeRole(id, scopeFor(target)),
    onSuccess: () => { toast.push({ ok: true, text: t("roles.removed") }); invalidate(); },
    onError: (e) => toast.push({ ok: false, text: String(e) }),
  });
  const save = useMutation({
    mutationFn: (p: RolePack) => ipc.saveUserRole(p),
    onSuccess: (_v, p) => {
      setDraft(null);
      setSelectedId(p.id);
      toast.push({ ok: true, text: t("roles.editor.saved") });
      invalidate();
    },
    onError: (e) => toast.push({ ok: false, text: String(e) }),
  });
  const del = useMutation({
    mutationFn: (id: string) => ipc.deleteUserRole(id),
    onSuccess: (_v, id) => {
      setConfirmDeleteId(null);
      if (selectedId === id) setSelectedId(null);
      if (guide?.pack.id === id) setGuide(null);
      toast.push({ ok: true, text: t("roles.editor.deleted") });
      invalidate();
    },
    onError: (e) => toast.push({ ok: false, text: String(e) }),
  });
  const busy = apply.isPending || remove.isPending;

  const copy = async (cmd: string) => {
    try { await navigator.clipboard.writeText(cmd); toast.push({ ok: true, text: t("roles.copySuccess") }); }
    catch { toast.push({ ok: false, text: t("roles.copyFailed") }); }
  };

  const selectedPack = packs.find((p) => p.id === selectedId) ?? packs[0] ?? null;
  const packsByCategory = sortedCategories(packs.map((p) => p.category)).map((cat) => ({
    cat,
    packs: packs.filter((p) => p.category === cat),
  }));

  return (
    <>
      <PageHeader
        title={t("roles.title")}
        description={t("roles.description")}
        actions={
          <Button variant="primary" size="sm" onClick={() => { setDraft(emptyPack()); setDraftIsNew(true); }}>
            <Plus size={13} /> {t("roles.new")}
          </Button>
        }
      />
      <div className="overflow-x-hidden px-6 py-5">
        {loadErrors.length > 0 && (
          <div className="mb-4 flex items-start gap-2 rounded-xl border border-amber-200 bg-amber-50 px-4 py-2.5 text-xs text-amber-700 animate-fade-in">
            <AlertTriangle size={13} className="mt-0.5 shrink-0" />
            <div className="min-w-0">
              <div className="font-semibold">{t("roles.loadErrors")}</div>
              {loadErrors.map((e, i) => <div key={i} className="mt-0.5 break-all font-mono text-[11px]">{e}</div>)}
            </div>
          </div>
        )}
        {guide && <GuideCard pack={guide.pack} target={guide.target} onClose={() => setGuide(null)} />}

        {isLoading ? (
          <div className="text-sm text-[var(--brand-500)]">{t("common.loading")}</div>
        ) : (
          <>
            {/* master-detail:两列各自限高并独立滚动,页面滚动只留给底部官方框架区,
                避免左列过长时右列被拉伸成空白。 */}
            <div className="grid max-w-7xl gap-4 lg:grid-cols-[300px_minmax(0,1fr)] lg:items-start">
              <aside className="flex min-w-0 flex-col lg:max-h-[calc(100vh-160px)]">
                <div className="mb-2 flex shrink-0 items-center gap-2">
                  <div className="flex h-6 w-6 items-center justify-center rounded-lg bg-[var(--brand-100)] text-[var(--brand-500)]"><Users size={13} /></div>
                  <h2 className="text-[11px] font-semibold uppercase tracking-wider text-[var(--brand-400)]">{t("roles.customPacks")}</h2>
                  <div className="section-divider" />
                </div>
                <div className="space-y-4 lg:min-h-0 lg:flex-1 lg:overflow-y-auto lg:pr-1">
                  {packsByCategory.map((group) => (
                    <div key={group.cat}>
                      <div className="mb-1.5 flex items-center gap-2">
                        <h3 className="shrink-0 text-[11px] font-semibold uppercase tracking-wider text-[var(--brand-400)]">{categoryLabel(local, group.cat)}</h3>
                        <div className="section-divider" />
                      </div>
                      <div className="space-y-2">
                        {group.packs.map((p) => (
                          <RoleListItem
                            key={p.id}
                            pack={p}
                            selected={selectedPack?.id === p.id}
                            confirming={confirmDeleteId === p.id}
                            deleting={del.isPending}
                            onSelect={() => {
                              setSelectedId(p.id);
                              if (guide && guide.pack.id !== p.id) setGuide(null);
                            }}
                            onEdit={() => { setDraft({ ...p }); setDraftIsNew(false); }}
                            onDeleteAsk={() => setConfirmDeleteId(p.id)}
                            onDeleteConfirm={() => del.mutate(p.id)}
                            onDeleteCancel={() => setConfirmDeleteId(null)}
                          />
                        ))}
                      </div>
                    </div>
                  ))}
                </div>
              </aside>
              <div className="min-w-0 lg:max-h-[calc(100vh-160px)] lg:overflow-y-auto">
                <RoleDetails
                  key={selectedPack?.id ?? "empty"}
                  pack={selectedPack}
                  busy={busy}
                  onApply={(target) => { if (!selectedPack) return; apply.mutate({ id: selectedPack.id, target }); }}
                  onRemove={(target) => { if (!selectedPack) return; remove.mutate({ id: selectedPack.id, target }); }}
                />
              </div>
            </div>

            <div className="mt-6">
              <div className="mb-2 flex items-center gap-2">
                <div className="flex h-6 w-6 items-center justify-center rounded-lg bg-[var(--brand-100)] text-[var(--brand-500)]"><Terminal size={13} /></div>
                <h2 className="text-[11px] font-semibold uppercase tracking-wider text-[var(--brand-400)]">{t("roles.officialFrameworks")}</h2>
                <div className="section-divider" />
              </div>
              <div className="w-full max-w-5xl space-y-2">
                {installers.map((it) => (
                  <div key={it.id} className="surface-card surface-card-hover flex min-w-0 flex-col gap-3 p-4 md:flex-row md:items-center md:justify-between">
                    <div className="min-w-0">
                      <div className="text-sm font-semibold text-[var(--brand-800)]">{it.name}</div>
                      <div className="mt-0.5 text-xs text-[var(--brand-500)]">{local(`catalog.installer.${it.id}.description`, it.description)}</div>
                      <div className="mt-1 flex items-center gap-1.5 truncate font-mono text-[11px] text-[var(--brand-400)]">
                        <div className="h-1.5 w-1.5 rounded-full bg-[var(--brand-300)]" />
                        {it.command}
                      </div>
                    </div>
                    <Button variant="default" size="sm" onClick={() => copy(it.command)}>
                      <Copy size={13} /> {t("common.copy")}
                    </Button>
                  </div>
                ))}
              </div>
            </div>
          </>
        )}
      </div>
      <Modal
        open={draft !== null}
        title={draftIsNew ? t("roles.editor.newTitle") : t("roles.editor.editTitle")}
        onClose={() => setDraft(null)}
        size="xl"
      >
        {draft && (
          <RolePackEditor
            draft={draft}
            isNew={draftIsNew}
            submitting={save.isPending}
            onChange={setDraft}
            onSubmit={() => save.mutate(draft)}
          />
        )}
      </Modal>
    </>
  );
}

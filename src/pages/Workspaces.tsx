import { useState } from "react";
import { useQuery, useMutation, useQueryClient } from "@tanstack/react-query";
import { Plus, Play, Pencil, Trash2, Loader2, FolderKanban, HardDrive, AlertTriangle, CheckCircle2 } from "lucide-react";
import clsx from "clsx";
import PageHeader from "@/components/PageHeader";
import Button from "@/components/Button";
import Modal from "@/components/Modal";
import { useToast } from "@/components/Toast";
import { ipc, type Workspace, type Provider, type RolePack, type SkillItem } from "@/ipc";
import { categoryLabel, sortedCategories } from "@/roleCategories";
import { useI18n, useLocal } from "@/i18n";

const emptyWs = (): Workspace => ({
  id: "", name: "", project_path: "", tool: "claude",
  provider_id: null, claude_provider_id: null, codex_provider_id: null, kimi_provider_id: null,
  model: null, skills: ["code-reviewer", "git-commit", "debugging"], role_id: "fullstack-team",
});

function WorkspaceForm({ draft, providers, roles, skills, submitting, onChange, onSubmit }: {
  draft: Workspace; providers: Provider[]; roles: RolePack[]; skills: SkillItem[];
  submitting: boolean; onChange: (w: Workspace) => void; onSubmit: () => void;
}) {
  const { t } = useI18n();
  const local = useLocal();
  const set = (patch: Partial<Workspace>) => onChange({ ...draft, ...patch });
  const claudeProvs = providers.filter((p) => p.tool === "claude");
  const codexProvs = providers.filter((p) => p.tool === "codex");
  const kimiProvs = providers.filter((p) => p.tool === "kimi");
  const showClaude = draft.tool === "claude" || draft.tool === "both";
  const showCodex = draft.tool === "codex" || draft.tool === "both";
  const showKimi = draft.tool === "kimi";
  const noClaudeProv = showClaude && claudeProvs.length === 0;
  const noCodexProv = showCodex && codexProvs.length === 0;
  const noKimiProv = showKimi && kimiProvs.length === 0;
  const claudeUnset = showClaude && claudeProvs.length > 0 && !draft.claude_provider_id;
  const codexUnset = showCodex && codexProvs.length > 0 && !draft.codex_provider_id;
  const kimiUnset = showKimi && kimiProvs.length > 0 && !draft.kimi_provider_id;
  return (
    <form onSubmit={(e) => { e.preventDefault(); onSubmit(); }} className="space-y-4">
      {(noClaudeProv || noCodexProv || noKimiProv) && (
        <div className="flex items-start gap-2 rounded-xl border border-amber-200 bg-amber-50 px-3 py-2 text-xs text-amber-700">
          <AlertTriangle size={13} className="mt-0.5 shrink-0" />
          <div>{noClaudeProv && <div>{t("workspaces.noClaudeProvider")}</div>}{noCodexProv && <div>{t("workspaces.noCodexProvider")}</div>}{noKimiProv && <div>{t("workspaces.noKimiProvider")}</div>}</div>
        </div>
      )}
      {(claudeUnset || codexUnset || kimiUnset) && (
        <div className="flex items-start gap-2 rounded-xl border border-sky-200 bg-sky-50 px-3 py-2 text-xs text-sky-700">
          <CheckCircle2 size={13} className="mt-0.5 shrink-0" />
          {t("workspaces.globalProviderHelp")}
        </div>
      )}
      <label className="block">
        <span className="mb-1.5 block text-xs font-semibold text-[var(--brand-700)]">{t("workspaces.name")}</span>
        <input className="form-input" value={draft.name} onChange={(e) => set({ name: e.target.value })} required />
      </label>
      <label className="block">
        <span className="mb-1.5 block text-xs font-semibold text-[var(--brand-700)]">{t("workspaces.projectPath")}</span>
        <div className="flex gap-2">
          <input className="form-input" value={draft.project_path} onChange={(e) => set({ project_path: e.target.value })} required placeholder="D:\\path\\to\\project" />
          <Button type="button" variant="default" size="sm" onClick={async () => { const dir = await ipc.pickDirectory(draft.project_path || undefined); if (dir) set({ project_path: dir }); }}>{t("common.browse")}</Button>
        </div>
      </label>
      <label className="block">
        <span className="mb-1.5 block text-xs font-semibold text-[var(--brand-700)]">{t("workspaces.tool")}</span>
        <select className="form-input" value={draft.tool} onChange={(e) => set({ tool: e.target.value as Workspace["tool"] })}>
          <option value="claude">Claude</option>
          <option value="codex">Codex</option>
          <option value="kimi">Kimi</option>
          <option value="both">{t("common.both")}</option>
        </select>
      </label>
      {showClaude && (
        <label className="block">
          <span className="mb-1.5 block text-xs font-semibold text-[var(--brand-700)]">{t("workspaces.claudeProvider")}</span>
          <select className="form-input" value={draft.claude_provider_id ?? ""} onChange={(e) => set({ claude_provider_id: e.target.value || null })}>
            <option value="">{t("common.globalDefault")}</option>
            {claudeProvs.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
          </select>
        </label>
      )}
      {showCodex && (
        <label className="block">
          <span className="mb-1.5 block text-xs font-semibold text-[var(--brand-700)]">{t("workspaces.codexProvider")}</span>
          <select className="form-input" value={draft.codex_provider_id ?? ""} onChange={(e) => set({ codex_provider_id: e.target.value || null })}>
            <option value="">{t("common.globalDefault")}</option>
            {codexProvs.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
          </select>
        </label>
      )}
      {showKimi && (
        <label className="block">
          <span className="mb-1.5 block text-xs font-semibold text-[var(--brand-700)]">{t("workspaces.kimiProvider")}</span>
          <select className="form-input" value={draft.kimi_provider_id ?? ""} onChange={(e) => set({ kimi_provider_id: e.target.value || null })}>
            <option value="">{t("common.globalDefault")}</option>
            {kimiProvs.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
          </select>
        </label>
      )}
      <label className="block">
        <span className="mb-1.5 block text-xs font-semibold text-[var(--brand-700)]">{t("workspaces.modelOptional")}</span>
        <input className="form-input" value={draft.model ?? ""} onChange={(e) => set({ model: e.target.value || null })} placeholder={t("workspaces.modelPlaceholder")} />
      </label>
      <label className="block">
        <span className="mb-1.5 block text-xs font-semibold text-[var(--brand-700)]">{t("workspaces.roleOptional")}</span>
        <select className="form-input" value={draft.role_id ?? ""} onChange={(e) => set({ role_id: e.target.value || null })}>
          <option value="">{t("common.doNotApply")}</option>
          {sortedCategories(roles.map((r) => r.category)).map((cat) => (
            <optgroup key={cat} label={categoryLabel(local, cat)}>
              {roles.filter((r) => r.category === cat).map((r) => <option key={r.id} value={r.id}>{local(`catalog.role.${r.id}.name`, r.name)}</option>)}
            </optgroup>
          ))}
        </select>
      </label>
      {skills.length > 0 && (
        <div>
          <span className="mb-1.5 block text-xs font-semibold text-[var(--brand-700)]">{t("workspaces.skillsOptional")}</span>
          <div className="flex flex-wrap gap-1.5">
            {skills.map((s) => {
              const checked = draft.skills.includes(s.id);
              return (
                <label key={s.id} className={clsx("flex cursor-pointer items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-xs font-medium transition-all", checked ? "border-[var(--accent-600)] bg-[var(--accent-600)] text-white" : "border-[var(--brand-200)] bg-white text-[var(--brand-600)] hover:border-[var(--brand-300)]")}>
                  <input type="checkbox" checked={checked} onChange={() => set({ skills: checked ? draft.skills.filter((x) => x !== s.id) : [...draft.skills, s.id] })} className="hidden" />
                  {local(`catalog.skill.${s.id}.name`, s.name)}
                </label>
              );
            })}
          </div>
        </div>
      )}
      <div className="flex justify-end gap-2 pt-2">
        <Button type="submit" variant="primary" disabled={submitting}>
          {submitting && <Loader2 className="animate-spin" size={13} />}
          {t("common.save")}
        </Button>
      </div>
    </form>
  );
}

export default function Workspaces() {
  const { t } = useI18n();
  const local = useLocal();
  const toast = useToast();
  const qc = useQueryClient();
  const { data: workspaces, isLoading } = useQuery({ queryKey: ["workspaces"], queryFn: ipc.listWorkspaces });
  const { data: claudeProv } = useQuery({ queryKey: ["providers", "claude"], queryFn: () => ipc.listProviders("claude") });
  const { data: codexProv } = useQuery({ queryKey: ["providers", "codex"], queryFn: () => ipc.listProviders("codex") });
  const { data: kimiProv } = useQuery({ queryKey: ["providers", "kimi"], queryFn: () => ipc.listProviders("kimi") });
  const { data: rolesView } = useQuery({ queryKey: ["roles"], queryFn: ipc.listRoles });
  const { data: skillList } = useQuery({ queryKey: ["skills"], queryFn: ipc.listSkills });
  const [draft, setDraft] = useState<Workspace | null>(null);
  const [confirmId, setConfirmId] = useState<string | null>(null);

  const providers = [...(claudeProv ?? []), ...(codexProv ?? []), ...(kimiProv ?? [])];
  const roles = rolesView?.packs ?? [];
  const skills = skillList ?? [];
  const invalidate = () => qc.invalidateQueries({ queryKey: ["workspaces"] });

  const upsert = useMutation({
    mutationFn: (w: Workspace) => ipc.upsertWorkspace(w),
    onSuccess: () => { setDraft(null); invalidate(); },
    onError: (e) => toast.push({ ok: false, text: String(e) }),
  });
  const del = useMutation({
    mutationFn: (id: string) => ipc.deleteWorkspace(id),
    onSuccess: () => { setConfirmId(null); invalidate(); },
    onError: (e) => toast.push({ ok: false, text: String(e) }),
  });
  const launch = useMutation({
    mutationFn: ({ id, tool }: { id: string; tool: string }) => ipc.launchWorkspace(id, tool),
    onSuccess: () => toast.push({ ok: true, text: t("workspaces.launchSuccess") }),
    onError: (e) => toast.push({ ok: false, text: String(e) }),
  });

  const list = workspaces ?? [];
  const provName = (id: string | null) => providers.find((p) => p.id === id)?.name;
  const roleName = (id: string | null) => {
    const role = roles.find((r) => r.id === id);
    return role ? local(`catalog.role.${role.id}.name`, role.name) : null;
  };
  const skillName = (id: string) => {
    const skill = skills.find((s) => s.id === id);
    return skill ? local(`catalog.skill.${skill.id}.name`, skill.name) : id;
  };

  return (
    <>
      <PageHeader
        title={t("workspaces.title")}
        description={t("workspaces.description")}
        actions={
          <Button variant="primary" size="sm" onClick={() => setDraft(emptyWs())}>
            <Plus size={13} /> {t("workspaces.add")}
          </Button>
        }
      />
      <div className="px-6 py-5">
        {isLoading ? (
          <div className="text-sm text-[var(--brand-500)]">{t("common.loading")}</div>
        ) : list.length === 0 ? (
          <div className="empty-state">
            <FolderKanban size={36} className="mb-2 text-[var(--brand-300)]" />
            {t("workspaces.empty")}
          </div>
        ) : (
          <div className="space-y-3">
            {list.map((w) => (
              <div key={w.id} className="surface-card surface-card-hover p-4">
                <div className="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between">
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-sm font-semibold text-[var(--brand-900)]">{w.name}</span>
                      <span className="rounded-md bg-[var(--brand-100)] px-2 py-0.5 text-[10px] font-bold uppercase tracking-wider text-[var(--brand-600)]">{w.tool}</span>
                    </div>
                    <div className="mt-1.5 flex items-center gap-1 truncate font-mono text-[11px] text-[var(--brand-400)]">
                      <HardDrive size={11} />
                      {w.project_path}
                    </div>
                    <div className="mt-1 text-xs text-[var(--brand-500)]">
                      {[
                        (w.tool === "claude" || w.tool === "both") && t("workspaces.providerLine", { tool: "Claude", provider: provName(w.claude_provider_id ?? w.provider_id) ?? t("common.globalDefault") }),
                        (w.tool === "codex" || w.tool === "both") && t("workspaces.providerLine", { tool: "Codex", provider: provName(w.codex_provider_id ?? w.provider_id) ?? t("common.globalDefault") }),
                        w.tool === "kimi" && t("workspaces.providerLine", { tool: "Kimi", provider: provName(w.kimi_provider_id ?? w.provider_id) ?? t("common.globalDefault") }),
                      ].filter(Boolean).join(" · ")}
                      {w.model ? ` · ${w.model}` : ""}
                      {w.role_id ? ` · ${t("workspaces.roleLine", { role: roleName(w.role_id) ?? w.role_id })}` : ""}
                    </div>
                    {w.skills.length > 0 && (
                      <div className="mt-2 flex flex-wrap gap-1">
                        {w.skills.map((id) => <span key={id} className="rounded-md bg-[var(--accent-50)] px-2 py-0.5 text-[11px] font-medium text-[var(--accent-700)]">{skillName(id)}</span>)}
                      </div>
                    )}
                  </div>
                  <div className="flex shrink-0 flex-wrap items-center justify-end gap-1.5">
                    {([
                      { tool: "claude", label: "Claude", show: w.tool === "claude" || w.tool === "both" },
                      { tool: "codex", label: "Codex", show: w.tool === "codex" || w.tool === "both" },
                      { tool: "kimi", label: "Kimi", show: w.tool === "kimi" },
                    ] as const).filter((b) => b.show).map((b) => (
                      <Button key={b.tool} variant="primary" size="sm" disabled={launch.isPending} onClick={() => launch.mutate({ id: w.id, tool: b.tool })}><Play size={13} /> {b.label}</Button>
                    ))}
                    <Button variant="ghost" size="sm" onClick={() => setDraft(w)}><Pencil size={13} /></Button>
                    {confirmId === w.id ? (
                      <>
                        <Button variant="danger" size="sm" disabled={del.isPending} onClick={() => del.mutate(w.id)}>{t("common.confirmDelete")}</Button>
                        <Button variant="ghost" size="sm" onClick={() => setConfirmId(null)}>{t("common.cancel")}</Button>
                      </>
                    ) : (
                      <Button variant="ghost" size="sm" onClick={() => setConfirmId(w.id)}><Trash2 size={13} /></Button>
                    )}
                  </div>
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
      <Modal open={draft !== null} title={draft?.id ? t("workspaces.editTitle") : t("workspaces.addTitle")} onClose={() => setDraft(null)} size="lg">
        {draft && <WorkspaceForm draft={draft} providers={providers} roles={roles} skills={skills} submitting={upsert.isPending} onChange={setDraft} onSubmit={() => upsert.mutate(draft)} />}
      </Modal>
    </>
  );
}

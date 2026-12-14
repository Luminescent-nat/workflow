import { resultKey } from "./roomUtils";
import { useEffect, useMemo, useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Activity, Bot, CheckCircle2, Clock, Code2, Download, FileText, ListChecks, Loader2, Play, Plus, ShieldCheck, Trash2, Wallet, XCircle } from "lucide-react";
import clsx from "clsx";
import PageHeader from "@/components/PageHeader";
import Button from "@/components/Button";
import Modal from "@/components/Modal";
import ConfirmButton from "@/components/ConfirmButton";
import { SubprojectPicker } from "@/components/SubprojectPicker";
import { TeamCanvas } from "@/components/TeamCanvas";
import ProviderModelInput from "@/components/ProviderModelInput";
import "@/studio.css";
import { GraphCanvas } from "@/components/GraphCanvas";
import { useToast } from "@/components/Toast";
import { ipc, type AgentSpec, type DeliveryRun, type DeliveryStatus, type NewDeliveryRun, type Provider, type StageEvidence, type Tool, type Workspace } from "@/ipc";
import { useI18n } from "@/i18n";

const ACTIVE: DeliveryStatus[] = ["queued", "planning", "working", "verifying", "reviewing"];
const TERMINAL: DeliveryStatus[] = ["passed", "failed", "budget_exceeded", "interrupted"];

/** 只有存在活跃运行才轮询;静止历史不持续刷新。 */
export function hasActiveRun(runs: DeliveryRun[]): boolean {
  return runs.some((r) => ACTIVE.includes(r.status));
}
const STATUS_CLASS: Record<DeliveryStatus, string> = {
  queued: "pill-muted", planning: "pill-info", working: "pill-info", verifying: "pill-warning", reviewing: "pill-warning",
  passed: "pill-success", failed: "pill-danger", budget_exceeded: "pill-danger", interrupted: "pill-muted",
};

function agent(tool: Tool, providers: Provider[]): AgentSpec {
  const provider = providers.find((p) => p.tool === tool) ?? providers[0];
  return { tool: provider?.tool ?? tool, provider_id: provider?.id ?? "", model: provider?.model ?? null, instructions: "", input_price_per_million: 0, output_price_per_million: 0 };
}

function blankDraft(workspaces: Workspace[], providers: Provider[]): NewDeliveryRun {
  return {
    title: "", objective: "", workspace_id: workspaces[0]?.id ?? "", acceptance_criteria: [], verification_command: null,
    leader: agent("claude", providers), worker: agent("codex", providers), reviewer: agent("kimi", providers),
    budget: { max_tokens: 200_000, max_cost_usd: 10, max_attempts: 2, stage_timeout_secs: 900 },
  };
}

function RoleEditor({ title, icon: Icon, value, providers, onChange }: {
  title: string; icon: typeof Bot; value: AgentSpec; providers: Provider[]; onChange: (agent: AgentSpec) => void;
}) {
  const { t } = useI18n();
  const matching = providers.filter((p) => p.tool === value.tool);
  const changeTool = (tool: Tool) => {
    const provider = providers.find((p) => p.tool === tool);
    onChange({ ...value, input_price_per_million: 0, output_price_per_million: 0, tool, provider_id: provider?.id ?? "", model: provider?.model ?? null });
  };
  const changeProvider = (id: string) => {
    const provider = providers.find((p) => p.id === id);
    onChange({ ...value, input_price_per_million: 0, output_price_per_million: 0, provider_id: id, model: provider?.model ?? null });
  };
  return <section className="rounded-xl border border-[var(--brand-200)] bg-white p-4">
    <div className="mb-3 flex items-center gap-2"><span className="flex h-7 w-7 items-center justify-center rounded-lg bg-[var(--accent-50)] text-[var(--accent-700)]"><Icon size={14} /></span><h3 className="text-sm font-semibold text-[var(--brand-900)]">{title}</h3></div>
    <div className="grid gap-3 md:grid-cols-3">
      <label><span className="form-label">CLI</span><select className="form-input" value={value.tool} onChange={(e) => changeTool(e.target.value as Tool)}><option value="claude">Claude Code</option><option value="codex">Codex</option><option value="kimi">Kimi Code</option></select></label>
      <label><span className="form-label">{t("delivery.provider")}</span><select className="form-input" value={value.provider_id} onChange={(e) => changeProvider(e.target.value)} required><option value="">{t("delivery.selectProvider")}</option>{matching.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}</select></label>
      <ProviderModelInput value={value} onChange={onChange}/>
    </div>
    <label className="mt-3 block"><span className="form-label">{t("delivery.instructions")}</span><textarea className="form-input min-h-16 resize-y" value={value.instructions} onChange={(e) => onChange({ ...value, instructions: e.target.value })} placeholder={t("delivery.instructionsPlaceholder")} /></label>
    <details className="mt-2"><summary className="cursor-pointer text-xs font-medium text-[var(--brand-500)]">{t("delivery.pricing")}</summary><div className="mt-2 grid gap-3 sm:grid-cols-2"><label><span className="form-label">{t("delivery.inputPrice")}</span><input className="form-input" type="number" min="0" step="0.01" value={value.input_price_per_million} onChange={(e) => onChange({ ...value, input_price_per_million: Number(e.target.value) })} /></label><label><span className="form-label">{t("delivery.outputPrice")}</span><input className="form-input" type="number" min="0" step="0.01" value={value.output_price_per_million} onChange={(e) => onChange({ ...value, output_price_per_million: Number(e.target.value) })} /></label></div></details>
  </section>;
}

function NewDelivery({ open, onClose, workspaces, providers, onCreated }: {
  open: boolean; onClose: () => void; workspaces: Workspace[]; providers: Provider[]; onCreated: (id: string) => void;
}) {
  const { t } = useI18n();
  const toast = useToast();
  const newItem = () => ({ input: blankDraft(workspaces, providers), criteria: "" });
  const [items, setItems] = useState(() => [newItem()]);
  const [index, setIndex] = useState(0);
  const { input: draft, criteria: criteriaText } = items[index];
  const setDraft = (input: NewDeliveryRun) => setItems((all) => all.map((item, i) => i === index ? { ...item, input } : item));
  const setCriteriaText = (criteria: string) => setItems((all) => all.map((item, i) => i === index ? { ...item, criteria } : item));
  useEffect(() => {
    if (open) { setItems([newItem()]); setIndex(0); }
  }, [open]);
  const mutation = useMutation({
    mutationFn: async (inputs: NewDeliveryRun[]) => inputs.length === 1 ? [await ipc.startDelivery(inputs[0])] : ipc.startDeliveryBatch(inputs),
    onSuccess: (runs) => { onCreated(runs[0].id); onClose(); toast.push({ ok: true, text: t("delivery.started") }); },
    onError: (error) => toast.push({ ok: false, text: String(error) }),
  });
  const ready = items.every(({ input, criteria }) => input.title.trim() && input.objective.trim() && criteria.trim() &&
    input.workspace_id && input.leader.provider_id && input.worker.provider_id && input.reviewer.provider_id);
  const submit = () => {
    if (!ready || mutation.isPending) return;
    mutation.mutate(items.map(({ input, criteria }) => ({
      ...input, acceptance_criteria: criteria.split("\n").map((s) => s.trim()).filter(Boolean),
    })));
  };
  const add = () => {
    const item = newItem();
    item.input.workspace_id = workspaces.find((w) => items.every(({ input }) => input.workspace_id !== w.id))?.id ?? "";
    setItems([...items, item]);
    setIndex(items.length);
  };
  const remove = () => {
    setItems(items.filter((_, i) => i !== index));
    setIndex(Math.max(0, index - 1));
  };
  return <Modal open={open} title={t("delivery.newTitle")} onClose={onClose} size="2xl"><form className="space-y-5" onSubmit={(e) => { e.preventDefault(); submit(); }}>
    <SubprojectPicker labels={items.map(({ input }, i) => input.title.trim() || t("delivery.projectN", { n: i + 1 }))}
      selected={index} onSelect={setIndex} onAdd={add} onRemove={remove}
      groupLabel={t("delivery.subprojects")} addLabel={t("delivery.addProject")} removeLabel={t("delivery.removeProject")} />
    {items.length > 1 && <p className="form-help">{t("delivery.batchHelp")}</p>}
    {workspaces.length === 0 && <div className="rounded-xl border border-amber-200 bg-amber-50 p-3 text-xs text-amber-700">{t("delivery.needWorkspace")} <Link className="font-semibold underline" to="/workspaces">{t("nav.workspaces")}</Link></div>}
    {providers.length === 0 && <div className="rounded-xl border border-amber-200 bg-amber-50 p-3 text-xs text-amber-700">{t("delivery.needProviders")} <Link className="font-semibold underline" to="/providers">{t("nav.providers")}</Link></div>}
    <div className="grid gap-3 md:grid-cols-2"><label><span className="form-label">{t("delivery.title")}</span><input autoComplete="off" className="form-input" value={draft.title} onChange={(e) => setDraft({ ...draft, title: e.target.value })} required maxLength={120} placeholder={t("delivery.titlePlaceholder")} /></label><label><span className="form-label">{t("delivery.workspace")}</span><select className="form-input" value={draft.workspace_id} onChange={(e) => setDraft({ ...draft, workspace_id: e.target.value })} required><option value="">{t("delivery.selectWorkspace")}</option>{workspaces.map((w) => <option key={w.id} value={w.id}>{w.name} · {w.project_path}</option>)}</select></label></div>
    <label className="block"><span className="form-label">{t("delivery.objective")}</span><textarea className="form-input min-h-24 resize-y" value={draft.objective} onChange={(e) => setDraft({ ...draft, objective: e.target.value })} required placeholder={t("delivery.objectivePlaceholder")} /></label>
    <label className="block"><span className="form-label">{t("delivery.criteria")}</span><textarea className="form-input min-h-24 resize-y" value={criteriaText} onChange={(e) => setCriteriaText(e.target.value)} required placeholder={t("delivery.criteriaPlaceholder")} /><span className="form-help">{t("delivery.criteriaHelp")}</span></label>
    <label className="block"><span className="form-label">{t("delivery.verification")}</span><input className="form-input font-mono" value={draft.verification_command ?? ""} onChange={(e) => setDraft({ ...draft, verification_command: e.target.value || null })} placeholder="npm test && npm run build" /><span className="form-help">{t("delivery.verificationHelp")}</span></label>
    <section className="rounded-xl border border-[var(--brand-200)] bg-[var(--brand-50)]/60 p-4"><div className="mb-3 flex items-center gap-2"><Wallet size={15} className="text-[var(--accent-600)]" /><h3 className="text-sm font-semibold">{t("delivery.budget")}</h3></div><div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-4"><label><span className="form-label">{t("delivery.maxTokens")}</span><input className="form-input" type="number" min="1" step="1" value={draft.budget.max_tokens ?? ""} onChange={(e) => setDraft({ ...draft, budget: { ...draft.budget, max_tokens: e.target.value ? Number(e.target.value) : null } })} /></label><label><span className="form-label">{t("delivery.maxCost")}</span><input className="form-input" type="number" min="0.000001" step="any" value={draft.budget.max_cost_usd ?? ""} onChange={(e) => setDraft({ ...draft, budget: { ...draft.budget, max_cost_usd: e.target.value ? Number(e.target.value) : null } })} /></label><label><span className="form-label">{t("delivery.maxAttempts")}</span><input className="form-input" type="number" min="1" max="5" value={draft.budget.max_attempts} onChange={(e) => setDraft({ ...draft, budget: { ...draft.budget, max_attempts: Number(e.target.value) } })} /></label><label><span className="form-label">{t("delivery.timeout")}</span><input className="form-input" type="number" min="30" max="7200" step="1" value={draft.budget.stage_timeout_secs} onChange={(e) => setDraft({ ...draft, budget: { ...draft.budget, stage_timeout_secs: Number(e.target.value) } })} /></label></div><p className="mt-2 text-[11px] text-[var(--brand-500)]">{t("delivery.budgetHelp")}</p></section>
    <div className="space-y-3"><RoleEditor title="Leader" icon={ListChecks} value={draft.leader} providers={providers} onChange={(leader) => setDraft({ ...draft, leader })} /><RoleEditor title="Worker" icon={Code2} value={draft.worker} providers={providers} onChange={(worker) => setDraft({ ...draft, worker })} /><RoleEditor title="Reviewer" icon={ShieldCheck} value={draft.reviewer} providers={providers} onChange={(reviewer) => setDraft({ ...draft, reviewer })} /></div>
    <div className="rounded-xl border border-sky-200 bg-sky-50 p-3 text-xs leading-5 text-sky-800">{t("delivery.permissionWarning")}</div>
    <div className="sticky bottom-0 -mx-1 flex justify-end gap-2 border-t border-[var(--brand-100)] bg-white px-1 pb-1 pt-3"><Button type="button" onClick={onClose}>{t("common.cancel")}</Button><Button type="submit" variant="primary" disabled={!ready || !criteriaText.trim() || mutation.isPending}>{mutation.isPending ? <Loader2 size={14} className="animate-spin" /> : <Play size={14} />}{items.length === 1 ? t("delivery.start") : t("delivery.dispatchN", { n: items.length })}</Button></div>
  </form></Modal>;
}

function StatusPill({ run }: { run: DeliveryRun }) {
  const {status} = run;
  const { t } = useI18n();
  return <span className={clsx("pill", run.assurance && run.assurance !== "verified" ? "pill-warning" : STATUS_CLASS[status])}>{ACTIVE.includes(status) && <Loader2 size={10} className="animate-spin" />}{t(resultKey(run))}</span>;
}

function Metric({ label, value, detail }: { label: string; value: string; detail?: string }) {
  return <div className="surface-card px-4 py-3"><div className="text-[11px] font-medium text-[var(--brand-500)]">{label}</div><div className="mt-1 text-lg font-semibold tracking-tight text-[var(--brand-900)]">{value}</div>{detail && <div className="mt-0.5 text-[10px] text-[var(--brand-400)]">{detail}</div>}</div>;
}

function BudgetPanel({ run }: { run: DeliveryRun }) {
  const { t } = useI18n();
  const tokenPct = run.budget.max_tokens ? Math.min(100, run.usage.total_tokens / run.budget.max_tokens * 100) : 0;
  const costPct = run.budget.max_cost_usd ? Math.min(100, (run.estimated_cost_usd ?? 0) / run.budget.max_cost_usd * 100) : 0;
  return <section className="surface-card p-4"><div className="mb-3 flex items-center gap-2"><Wallet size={15} className="text-[var(--accent-600)]" /><h3 className="text-sm font-semibold">{t("delivery.budgetEvidence")}</h3>{!run.usage_complete && <span className="pill pill-warning ml-auto">{t("delivery.usageIncomplete")}</span>}</div><div className="grid gap-4 sm:grid-cols-2"><div><div className="mb-1 flex justify-between text-xs"><span>Token</span><span className="font-mono">{run.usage.reported ? run.usage.total_tokens.toLocaleString() : t("delivery.unknown")} / {run.budget.max_tokens?.toLocaleString() ?? "∞"}</span></div><div className="h-1.5 overflow-hidden rounded-full bg-[var(--brand-100)]"><div className={clsx("h-full rounded-full", tokenPct >= 100 ? "bg-red-500" : "bg-[var(--accent-500)]")} style={{ width: `${tokenPct}%` }} /></div><div className="mt-1 text-[10px] text-[var(--brand-400)]">{t("delivery.inputOutput", { input: run.usage.breakdown_reported ? run.usage.input_tokens.toLocaleString() : "—", output: run.usage.breakdown_reported ? run.usage.output_tokens.toLocaleString() : "—" })}</div></div><div><div className="mb-1 flex justify-between text-xs"><span>USD</span><span className="font-mono">{run.estimated_cost_usd == null ? t("delivery.unknownCost") : `$${run.estimated_cost_usd.toFixed(4)}`} / {run.budget.max_cost_usd == null ? "∞" : `$${run.budget.max_cost_usd}`}</span></div><div className="h-1.5 overflow-hidden rounded-full bg-[var(--brand-100)]"><div className={clsx("h-full rounded-full", costPct >= 100 ? "bg-red-500" : "bg-emerald-500")} style={{ width: `${costPct}%` }} /></div><div className="mt-1 text-[10px] text-[var(--brand-400)]">{!run.cost_complete && <strong>{t("delivery.partialCost")} · </strong>}{t("delivery.costBasis")}</div></div></div></section>;
}

function StageCard({ stage }: { stage: StageEvidence }) {
  const { t } = useI18n();
  const title = t(`delivery.stage.${stage.kind}`);
  return <article className="rounded-xl border border-[var(--brand-200)] bg-white"><div className="flex flex-wrap items-center gap-2 border-b border-[var(--brand-100)] px-4 py-3">{stage.success ? <CheckCircle2 size={15} className="text-emerald-600" /> : <XCircle size={15} className="text-red-600" />}<span className="text-sm font-semibold">{title}</span><span className="pill pill-muted">{stage.tool}{stage.model ? ` · ${stage.model}` : ""}</span><span className="ml-auto text-[11px] text-[var(--brand-400)]">{(stage.duration_ms / 1000).toFixed(1)}s · exit {stage.exit_code ?? "—"}</span></div><div className="space-y-3 p-4">{stage.final_text && <pre className="max-h-80 overflow-auto whitespace-pre-wrap break-words rounded-lg bg-[var(--brand-50)] p-3 font-sans text-xs leading-5 text-[var(--brand-700)]">{stage.final_text}</pre>}{stage.kind === "verification" && <pre className="max-h-60 overflow-auto whitespace-pre-wrap break-words rounded-lg bg-slate-900 p-3 font-mono text-[11px] leading-5 text-slate-100">{stage.stdout}{stage.stderr}</pre>}<div className="flex flex-wrap gap-3 text-[10px] text-[var(--brand-400)]"><span>{t("delivery.stageTokens", { n: stage.usage.reported ? stage.usage.total_tokens.toLocaleString() : t("delivery.unknown") })}</span>{stage.kind !== "verification" && <span>{stage.estimated_cost_usd == null ? t("delivery.unknownCost") : `$${stage.estimated_cost_usd.toFixed(6)}`}</span>}<span>{stage.started_at.slice(0, 19).replace("T", " ")}</span></div><details><summary className="cursor-pointer text-xs font-medium text-[var(--brand-500)]">{t("delivery.rawEvidence")}</summary><div className="mt-2 space-y-2"><EvidenceBlock title="Prompt" text={stage.prompt} /><EvidenceBlock title="stdout" text={stage.stdout} /><EvidenceBlock title="stderr" text={stage.stderr} /></div></details></div></article>;
}

function EvidenceBlock({ title, text }: { title: string; text: string }) {
  return <div><div className="mb-1 text-[10px] font-semibold uppercase tracking-wide text-[var(--brand-400)]">{title}</div><pre className="max-h-64 overflow-auto whitespace-pre-wrap break-words rounded-lg bg-slate-950 p-3 font-mono text-[10px] leading-4 text-slate-200">{text || "(empty)"}</pre></div>;
}

function RunDetail({ run, siblings, onSelect, onDeleted }: { run: DeliveryRun; siblings: DeliveryRun[]; onSelect: (id: string) => void; onDeleted: () => void }) {
  const { t } = useI18n();
  const toast = useToast();
  const [tab, setTab] = useState<"overview" | "graph" | "evidence" | "diff">("overview");
  const exportMutation = useMutation({ mutationFn: async () => { const dir = await ipc.pickDirectory(run.workspace_path); if (!dir) return null; return ipc.exportDelivery(run.id, dir); }, onSuccess: (path) => { if (path) toast.push({ ok: true, text: t("delivery.exported", { path }) }); }, onError: (e) => toast.push({ ok: false, text: String(e) }) });
  const deleteMutation = useMutation({ mutationFn: () => ipc.deleteDelivery(run.id), onSuccess: () => { onDeleted(); toast.push({ ok: true, text: t("delivery.deleted") }); }, onError: (e) => toast.push({ ok: false, text: String(e) }) });
  const stages = [run.plan, ...run.attempts.flatMap((a) => [a.worker, ...(a.members ?? []).map((m) => m.evidence), ...(a.exchanges ?? []).map((e) => e.answer), a.verification, a.review])].filter((s): s is StageEvidence => s != null);
  return <div className="min-w-0 space-y-4"><section className="surface-card p-5"><div className="flex flex-col gap-3 sm:flex-row sm:items-start"><div className="min-w-0"><div className="flex flex-wrap items-center gap-2"><h2 className="text-lg font-semibold tracking-tight text-[var(--brand-900)]">{run.title}</h2><StatusPill run={run} /></div><div className="mt-1 truncate font-mono text-[11px] text-[var(--brand-400)]">{run.workspace_path}</div></div><div className="flex shrink-0 gap-2 sm:ml-auto">{run.team && <Link className="self-center text-sm font-semibold text-emerald-800" to={`/?run=${run.id}`}>{t('desk.title')} ↗</Link>}<Button size="sm" disabled={exportMutation.isPending} onClick={() => exportMutation.mutate()}><Download size={13} />{t("delivery.export")}</Button><ConfirmButton size="sm" label={t("common.confirmDelete")} disabled={!TERMINAL.includes(run.status)} busy={deleteMutation.isPending} confirmLabel={t("common.confirmDelete")} cancelLabel={t("common.cancel")} onConfirm={() => deleteMutation.mutate()}><Trash2 size={13} /></ConfirmButton></div></div>{run.error && <div className="mt-3 rounded-lg border border-red-200 bg-red-50 px-3 py-2 text-xs text-red-700">{run.error}</div>}<div className="mt-4 flex flex-wrap gap-x-5 gap-y-2 text-xs text-[var(--brand-500)]"><span>{t("delivery.attempts", { n: run.current_attempt, max: run.budget.max_attempts })}</span><span>{t("delivery.created")} {run.created_at.slice(0, 19).replace("T", " ")}</span><span>{t("delivery.roles", { leader: run.leader.tool, worker: [run.worker.tool, run.worker.model].filter(Boolean).join(" / "), reviewer: run.reviewer.tool })}</span></div></section>{siblings.length > 0 && <section className="surface-card p-4">
    <h3 className="mb-2 text-sm font-semibold">{t("delivery.sameBatch")}</h3>
    <div className="flex flex-wrap gap-2">{siblings.map((sibling) =>
      <button type="button" key={sibling.id} onClick={() => onSelect(sibling.id)} aria-pressed={sibling.id === run.id}
        className={clsx("flex items-center gap-2 rounded-md border px-3 py-2 text-xs", sibling.id === run.id && "bg-[var(--accent-50)]")}>
        <span>{sibling.title} · {[sibling.worker.tool, sibling.worker.model].filter(Boolean).join(" / ")}</span>
        <StatusPill run={sibling} />
      </button>)}</div>
  </section>}<BudgetPanel run={run} /><div className="flex gap-1 border-b border-[var(--brand-200)]">{(["overview", "graph", "evidence", "diff"] as const).map((key) => <button key={key} onClick={() => setTab(key)} className={clsx("border-b-2 px-4 py-2 text-xs font-semibold", tab === key ? "border-[var(--accent-600)] text-[var(--accent-700)]" : "border-transparent text-[var(--brand-500)]")}>{t(`delivery.tab.${key}`)}{key === "evidence" ? ` (${stages.length})` : ""}</button>)}</div>{tab === "overview" && <div className="space-y-4"><section className="surface-card p-4"><h3 className="mb-2 text-sm font-semibold">{t("delivery.objective")}</h3><p className="whitespace-pre-wrap text-xs leading-5 text-[var(--brand-600)]">{run.objective}</p><h3 className="mb-2 mt-4 text-sm font-semibold">{t("delivery.criteria")}</h3><ul className="space-y-1.5">{run.acceptance_criteria.map((criterion, i) => <li key={i} className="flex gap-2 text-xs text-[var(--brand-600)]"><ListChecks size={14} className="mt-0.5 shrink-0 text-[var(--accent-500)]" />{criterion}</li>)}</ul>{run.verification_command && <div className="mt-4 rounded-lg bg-slate-900 px-3 py-2 font-mono text-xs text-slate-100">$ {run.verification_command}</div>}</section>{run.attempts.length > 0 && <section className="surface-card divide-y divide-[var(--brand-100)]">{run.attempts.map((attempt) => <div key={attempt.number} className="p-4"><div className="flex items-center gap-2"><span className="text-xs font-semibold">{t("delivery.attemptN", { n: attempt.number })}</span>{attempt.passed ? <span className="pill pill-success">PASS</span> : <span className="pill pill-warning">{ACTIVE.includes(run.status) && attempt.number === run.current_attempt && !attempt.feedback ? t(`delivery.status.${run.status}`) : "REWORK"}</span>}</div>{attempt.feedback && <p className="mt-2 whitespace-pre-wrap text-xs leading-5 text-[var(--brand-500)]">{attempt.feedback}</p>}</div>)}</section>}</div>}{tab === "evidence" && <div className="space-y-3">{stages.length === 0 ? <div className="empty-state"><Activity size={28} className="mb-2" />{t("delivery.noEvidence")}</div> : stages.map((stage) => {
    const member = run.attempts.flatMap(a=>a.members??[]).find(m=>m.evidence.id===stage.id);
    return <div key={stage.id}>{member && <h3 className="mb-1 text-xs font-semibold">{member.name}</h3>}<StageCard stage={stage}/></div>;
  })}</div>}{tab === "graph" && (run.team ? <TeamCanvas design={run.team} active={run.active_nodes}/> : <GraphPanel run={run} />)}{tab === "diff" && <pre className="max-h-[70vh] overflow-auto whitespace-pre-wrap break-words rounded-xl bg-slate-950 p-4 font-mono text-[11px] leading-5 text-slate-200">{run.final_diff || run.initial_diff || t("delivery.noDiff")}</pre>}</div>;
}

/** 流程图标签页：拉取后端交付图并高亮当前执行节点，只读展示。 */
function GraphPanel({ run }: { run: DeliveryRun }) {
  const { data: graph } = useQuery({
    queryKey: ["delivery-graph", run.id],
    queryFn: () => ipc.deliveryGraph(run.id),
  });
  if (!graph) {
    return <div className="empty-state"><Loader2 size={26} className="mb-2 animate-spin" /></div>;
  }
  return <GraphCanvas graph={graph} activeNodeId={activeNode(run)} />;
}

/** 按运行状态推断当前执行中的图节点，用于画布高亮。 */
function activeNode(run: DeliveryRun): string | null {
  switch (run.status) {
    case "planning": return "leader";
    case "working": return "worker";
    case "verifying": return "verify";
    case "reviewing": return "reviewer";
    default: return null;
  }
}

export default function Delivery() {
  const [search] = useSearchParams();
  const { t } = useI18n();
  const qc = useQueryClient();
  const { data: runs = [] } = useQuery({ queryKey: ["deliveries"], queryFn: ipc.listDeliveryRuns, refetchInterval: (query) => hasActiveRun(query.state.data ?? []) ? 1500 : false });
  const { data: workspaces = [] } = useQuery({ queryKey: ["workspaces"], queryFn: ipc.listWorkspaces });
  const { data: claude = [] } = useQuery({ queryKey: ["providers", "claude"], queryFn: () => ipc.listProviders("claude") });
  const { data: codex = [] } = useQuery({ queryKey: ["providers", "codex"], queryFn: () => ipc.listProviders("codex") });
  const { data: kimi = [] } = useQuery({ queryKey: ["providers", "kimi"], queryFn: () => ipc.listProviders("kimi") });
  const providers = useMemo(() => [...claude, ...codex, ...kimi], [claude, codex, kimi]);
  const [selectedId, setSelectedId] = useState(() => search.get("run") ?? localStorage.getItem("delivery.selected") ?? "");
  const [creating, setCreating] = useState(false);
  useEffect(() => { if (runs.length && !runs.some((r) => r.id === selectedId)) setSelectedId(runs[0].id); }, [runs, selectedId]);
  useEffect(() => { if (selectedId) localStorage.setItem("delivery.selected", selectedId); }, [selectedId]);
  const selected = runs.find((r) => r.id === selectedId);
  const activeCount = runs.filter((r) => ACTIVE.includes(r.status)).length;
  const passedCount = runs.filter((r) => r.status === "passed").length;
  const tokens = runs.reduce((sum, r) => sum + r.usage.total_tokens, 0);
  const cost = runs.reduce((sum, r) => sum + (r.estimated_cost_usd ?? 0), 0);
  const invalidate = () => qc.invalidateQueries({ queryKey: ["deliveries"] });
  return <><PageHeader title={t("delivery.pageTitle")} description={t("delivery.pageDescription")} actions={<><Button size="sm" onClick={() => invalidate()}><Activity size={13} />{t("settings.debug.refresh")}</Button><Button variant="primary" size="sm" onClick={() => setCreating(true)}><Plus size={13} />{t("delivery.new")}</Button></>} /><div className="space-y-4 px-6 py-5"><div className="grid grid-cols-2 gap-3 lg:grid-cols-4"><Metric label={t("delivery.totalRuns")} value={String(runs.length)} detail={t("delivery.passedRuns", { n: passedCount })} /><Metric label={t("delivery.activeRuns")} value={String(activeCount)} detail={t("delivery.autoRefresh")} /><Metric label={t("delivery.reportedTokens")} value={runs.some((r) => r.usage.reported) ? tokens.toLocaleString() : "—"} detail={t("delivery.onlyReported")} /><Metric label={t("delivery.reportedCost")} value={runs.some((r) => r.estimated_cost_usd != null) ? `$${cost.toFixed(4)}` : "—"} detail={t(runs.some((r) => !r.cost_complete) ? "delivery.partialCost" : "delivery.estimated")} /></div>{runs.length === 0 ? <div className="empty-state py-16"><FileText size={40} className="mb-3 text-[var(--brand-300)]" /><div className="text-sm font-semibold text-[var(--brand-700)]">{t("delivery.emptyTitle")}</div><p className="mt-1 max-w-md text-xs leading-5">{t("delivery.emptyDescription")}</p><Button variant="primary" size="sm" className="mt-4" onClick={() => setCreating(true)}><Plus size={13} />{t("delivery.new")}</Button></div> : <div className="grid items-start gap-4 xl:grid-cols-[280px_minmax(0,1fr)]"><aside className="surface-card overflow-hidden xl:sticky xl:top-24"><div className="border-b border-[var(--brand-100)] px-4 py-3 text-xs font-semibold text-[var(--brand-700)]">{t("delivery.runList")}</div><div className="max-h-[65vh] overflow-y-auto p-2">{runs.map((run) => <button key={run.id} onClick={() => setSelectedId(run.id)} className={clsx("mb-1 w-full rounded-lg border p-3 text-left transition-colors", selectedId === run.id ? "border-[var(--accent-100)] bg-[var(--accent-50)]" : "border-transparent hover:bg-[var(--brand-50)]")}><div className="flex items-start gap-2"><span className="min-w-0 flex-1 truncate text-xs font-semibold text-[var(--brand-800)]">{run.title}</span><StatusPill run={run} /></div><div className="mt-1.5 flex items-center gap-1 text-[10px] text-[var(--brand-400)]">{run.batch_id && <span>{t("delivery.batch")} {run.batch_id.slice(0, 8)} · </span>}<Clock size={10} />{run.created_at.slice(5, 16).replace("T", " ")}</div></button>)}</div></aside>{selected ? <RunDetail key={selected.id} run={selected} siblings={selected.batch_id ? runs.filter((r) => r.batch_id === selected.batch_id) : []} onSelect={setSelectedId} onDeleted={() => { setSelectedId(""); invalidate(); }} /> : <div className="empty-state">{t("delivery.selectRun")}</div>}</div>}</div><NewDelivery open={creating} onClose={() => setCreating(false)} workspaces={workspaces} providers={providers} onCreated={(id) => { setSelectedId(id); invalidate(); }} /></>;
}

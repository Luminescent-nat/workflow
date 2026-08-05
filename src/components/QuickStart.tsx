import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { CheckCircle2, ChevronRight, Loader2, Rocket, X, XCircle } from "lucide-react";
import clsx from "clsx";
import Button from "@/components/Button";
import ToolToggle from "@/components/ToolToggle";
import { useToast } from "@/components/Toast";
import { ipc, type Tool } from "@/ipc";
import { useI18n } from "@/i18n";

const DISMISS_KEY = "quickstart.dismissed";

const BASE_URL_PLACEHOLDERS: Record<Tool, string> = {
  claude: "https://api.anthropic.com",
  codex: "https://api.openai.com/v1",
  kimi: "https://api.kimi.com/coding/v1",
};

/**
 * 快速开始向导:检查环境 → 添加供应商 → 创建工作区并启动。
 * 仅在总览页显示,可收起(localStorage 记忆),完成全流程后自动收起。
 */
export default function QuickStart({
  runtimeOk,
  rechecking,
  onRecheck,
}: {
  runtimeOk: boolean;
  rechecking: boolean;
  onRecheck: () => void;
}) {
  const { t } = useI18n();
  const toast = useToast();
  const qc = useQueryClient();
  const [dismissed, setDismissed] = useState(() => localStorage.getItem(DISMISS_KEY) === "1");
  const [step, setStep] = useState(1);

  // 第 2 步:供应商
  const [tool, setTool] = useState<Tool>("claude");
  const [pName, setPName] = useState("");
  const [pBase, setPBase] = useState("");
  const [pKey, setPKey] = useState("");
  const [pModel, setPModel] = useState("");

  // 第 3 步:工作区
  const [wName, setWName] = useState("");
  const [wPath, setWPath] = useState("");
  const [wTool, setWTool] = useState<"claude" | "codex" | "kimi">("claude");

  const { data: claudeProv } = useQuery({ queryKey: ["providers", "claude"], queryFn: () => ipc.listProviders("claude") });
  const { data: codexProv } = useQuery({ queryKey: ["providers", "codex"], queryFn: () => ipc.listProviders("codex") });
  const { data: kimiProv } = useQuery({ queryKey: ["providers", "kimi"], queryFn: () => ipc.listProviders("kimi") });
  const providerTotal = (claudeProv?.length ?? 0) + (codexProv?.length ?? 0) + (kimiProv?.length ?? 0);

  const dismiss = () => {
    localStorage.setItem(DISMISS_KEY, "1");
    setDismissed(true);
  };

  const saveProvider = useMutation({
    mutationFn: async () => {
      const saved = await ipc.upsertProvider({
        id: "",
        tool,
        name: pName.trim(),
        base_url: pBase.trim(),
        key: pKey.trim(),
        model: pModel.trim() || null,
        wire_api: tool === "codex" ? "chat" : null,
        active: false,
      });
      await ipc.switchProvider(saved.id);
    },
    onSuccess: () => {
      toast.push({ ok: true, text: t("providers.switched") });
      qc.invalidateQueries({ queryKey: ["providers"] });
      setStep(3);
    },
    onError: (e) => toast.push({ ok: false, text: String(e) }),
  });

  const createLaunch = useMutation({
    mutationFn: async () => {
      const ws = await ipc.upsertWorkspace({
        id: "",
        name: wName.trim(),
        project_path: wPath.trim(),
        tool: wTool,
        provider_id: null,
        claude_provider_id: null,
        codex_provider_id: null,
        kimi_provider_id: null,
        model: null,
        skills: [],
        role_id: null,
      });
      await ipc.launchWorkspace(ws.id, wTool);
    },
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ["workspaces"] });
      toast.push({ ok: true, text: t("quickstart.done") });
      dismiss();
    },
    onError: (e) => toast.push({ ok: false, text: String(e) }),
  });

  if (dismissed) return null;

  const steps = [t("quickstart.step1"), t("quickstart.step2"), t("quickstart.step3")];
  const labelCls = "mb-1 block text-[11px] font-semibold text-[var(--brand-600)]";

  return (
    <div className="surface-card border-[var(--accent-100)] bg-[var(--accent-50)]/40 p-4">
      <div className="mb-3 flex items-center gap-2">
        <div className="flex h-7 w-7 items-center justify-center rounded-lg bg-[var(--accent-100)] text-[var(--accent-700)]">
          <Rocket size={14} />
        </div>
        <div className="text-sm font-semibold text-[var(--brand-900)]">{t("quickstart.title")}</div>
        <button
          onClick={dismiss}
          title={t("quickstart.dismiss")}
          className="ml-auto flex h-6 w-6 items-center justify-center rounded-lg text-[var(--brand-400)] transition-colors hover:bg-[var(--brand-100)] hover:text-[var(--brand-700)]"
        >
          <X size={13} />
        </button>
      </div>

      {/* 步骤指示 */}
      <div className="mb-4 flex flex-wrap items-center gap-1.5">
        {steps.map((label, i) => {
          const n = i + 1;
          const active = step === n;
          const doneStep = step > n;
          return (
            <div key={label} className="flex items-center gap-1.5">
              {i > 0 && <ChevronRight size={12} className="text-[var(--brand-300)]" />}
              <span
                className={clsx(
                  "flex h-5 w-5 items-center justify-center rounded-full text-[10px] font-bold",
                  doneStep
                    ? "bg-emerald-100 text-emerald-700"
                    : active
                      ? "bg-[var(--accent-600)] text-white"
                      : "bg-[var(--brand-100)] text-[var(--brand-500)]",
                )}
              >
                {doneStep ? <CheckCircle2 size={11} /> : n}
              </span>
              <span className={clsx("text-xs font-medium", active ? "text-[var(--brand-900)]" : "text-[var(--brand-400)]")}>
                {label}
              </span>
            </div>
          );
        })}
      </div>

      {step === 1 && (
        <div className="flex flex-wrap items-center gap-2">
          {runtimeOk ? (
            <span className="flex items-center gap-1.5 text-xs text-emerald-700">
              <CheckCircle2 size={14} /> {t("quickstart.envOk")}
            </span>
          ) : (
            <>
              <span className="flex items-center gap-1.5 text-xs text-amber-700">
                <XCircle size={14} /> {t("quickstart.envMissing")}
              </span>
              <Button variant="default" size="sm" disabled={rechecking} onClick={onRecheck}>
                {rechecking && <Loader2 className="animate-spin" size={13} />}
                {t("environment.refresh")}
              </Button>
            </>
          )}
          <Button className="ml-auto" variant="primary" size="sm" disabled={!runtimeOk} onClick={() => setStep(2)}>
            {t("quickstart.next")}
          </Button>
        </div>
      )}

      {step === 2 && (
        <div className="space-y-3">
          <div className="flex flex-wrap items-center gap-2">
            <ToolToggle value={tool} onChange={setTool} />
            {providerTotal > 0 && (
              <span className="text-[11px] text-[var(--brand-500)]">
                {t("quickstart.providerExists", { n: providerTotal })}
              </span>
            )}
          </div>
          <div className="grid gap-2 sm:grid-cols-2">
            <label className="block">
              <span className={labelCls}>{t("providers.name")}</span>
              <input className="form-input" value={pName} onChange={(e) => setPName(e.target.value)} />
            </label>
            <label className="block">
              <span className={labelCls}>Base URL</span>
              <input className="form-input" value={pBase} onChange={(e) => setPBase(e.target.value)} placeholder={BASE_URL_PLACEHOLDERS[tool]} />
            </label>
            <label className="block">
              <span className={labelCls}>API Key / Token</span>
              <input className="form-input" type="password" autoComplete="off" value={pKey} onChange={(e) => setPKey(e.target.value)} placeholder="sk-..." />
            </label>
            <label className="block">
              <span className={labelCls}>{t("providers.model")}</span>
              <input className="form-input" value={pModel} onChange={(e) => setPModel(e.target.value)} />
            </label>
          </div>
          <div className="flex justify-end gap-2">
            <Button variant="ghost" size="sm" onClick={() => setStep(3)}>
              {t("quickstart.skip")}
            </Button>
            <Button
              variant="primary"
              size="sm"
              disabled={!pName.trim() || !pBase.trim() || saveProvider.isPending}
              onClick={() => saveProvider.mutate()}
            >
              {saveProvider.isPending && <Loader2 className="animate-spin" size={13} />}
              {t("common.save")}
            </Button>
          </div>
        </div>
      )}

      {step === 3 && (
        <div className="space-y-3">
          <div className="grid gap-2 sm:grid-cols-2">
            <label className="block">
              <span className={labelCls}>{t("workspaces.name")}</span>
              <input className="form-input" value={wName} onChange={(e) => setWName(e.target.value)} />
            </label>
            <label className="block">
              <span className={labelCls}>{t("workspaces.tool")}</span>
              <select className="form-input" value={wTool} onChange={(e) => setWTool(e.target.value as "claude" | "codex" | "kimi")}>
                <option value="claude">Claude</option>
                <option value="codex">Codex</option>
                <option value="kimi">Kimi</option>
              </select>
            </label>
            <label className="block sm:col-span-2">
              <span className={labelCls}>{t("workspaces.projectPath")}</span>
              <div className="flex gap-2">
                <input className="form-input" value={wPath} onChange={(e) => setWPath(e.target.value)} placeholder="D:\\path\\to\\project" />
                <Button
                  type="button"
                  variant="default"
                  size="sm"
                  onClick={async () => {
                    const dir = await ipc.pickDirectory(wPath || undefined);
                    if (dir) setWPath(dir);
                  }}
                >
                  {t("common.browse")}
                </Button>
              </div>
            </label>
          </div>
          <div className="flex justify-end">
            <Button
              variant="primary"
              size="sm"
              disabled={!wName.trim() || !wPath.trim() || createLaunch.isPending}
              onClick={() => createLaunch.mutate()}
            >
              {createLaunch.isPending && <Loader2 className="animate-spin" size={13} />}
              {t("quickstart.createLaunch")}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}

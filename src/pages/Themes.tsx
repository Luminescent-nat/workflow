import { useEffect, useState } from "react";
import { Command } from "@tauri-apps/plugin-shell";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { resourceDir, join } from "@tauri-apps/api/path";
import { Paintbrush, RotateCcw, Loader2, CheckCircle2, AlertCircle, Monitor, Terminal, FileDown, ImagePlus, Trash2 } from "lucide-react";
import clsx from "clsx";
import PageHeader from "@/components/PageHeader";
import Button from "@/components/Button";
import Modal from "@/components/Modal";
import ConfirmButton from "@/components/ConfirmButton";
import { useToast } from "@/components/Toast";
import { ipc, type ThemeTarget } from "@/ipc";
import { useI18n, useLocal } from "@/i18n";

interface ThemeMeta {
  id: string;
  name: string;
  description?: string;
  preview?: { accent: string; surface: string; ink: string };
}

function ThemePreview({ preview }: { preview?: ThemeMeta["preview"] }) {
  if (!preview) return null;
  return (
    <div className="flex items-center gap-2">
      <div className="flex overflow-hidden rounded-full border border-[var(--brand-200)]">
        <span className="block h-5 w-5" style={{ background: preview.accent }} />
        <span className="block h-5 w-5" style={{ background: preview.surface }} />
        <span className="block h-5 w-5" style={{ background: preview.ink }} />
      </div>
    </div>
  );
}

/** 通过 node 运行 codex-theme-switcher CLI,返回 stdout;非零退出码抛错。 */
async function runCli(cli: string, args: string[]): Promise<string> {
  const command = Command.create("node", [cli, ...args]);
  const result = await command.execute();
  if (result.code !== 0) {
    throw new Error(result.stderr || `Command failed with code ${result.code}`);
  }
  return result.stdout;
}

export default function Themes() {
  const { t } = useI18n();
  const local = useLocal();
  const toast = useToast();
  const [cliPath, setCliPath] = useState<string>("");
  const [targets, setTargets] = useState<ThemeTarget[]>([]);
  const [targetId, setTargetId] = useState<string>("");
  const [themes, setThemes] = useState<ThemeMeta[]>([]);
  const [selected, setSelected] = useState<string>("");
  const [loading, setLoading] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [confirmDesktopApply, setConfirmDesktopApply] = useState(false);
  // 自定义主题（图片导入）
  const [customImage, setCustomImage] = useState<string>("");
  const [customName, setCustomName] = useState<string>("");
  const [customAccent, setCustomAccent] = useState<string>("#a855f7");
  const [autoAccent, setAutoAccent] = useState<boolean>(true);
  const [creating, setCreating] = useState(false);

  const target = targets.find((x) => x.id === targetId) ?? null;
  const selectedTheme = themes.find((x) => x.id === selected) ?? null;
  const currentThemeName = target?.currentTheme
    ? themes.find((x) => x.id === target.currentTheme)?.name ?? target.currentTheme
    : null;

  const loadTargets = async (cli: string) => {
    const output = await runCli(cli, ["targets"]);
    const list = JSON.parse(output) as ThemeTarget[];
    setTargets(list);
    return list;
  };

  const loadThemes = async (cli: string, id: string) => {
    const output = await runCli(cli, ["list", "--target", id]);
    setThemes(JSON.parse(output) as ThemeMeta[]);
  };

  useEffect(() => {
    (async () => {
      try {
        const res = await resourceDir();
        const cli = await join(res, "codex-theme-switcher", "dist", "cli.js");
        setCliPath(cli);
        const list = await loadTargets(cli);
        const first = list[0]?.id;
        if (first) {
          setTargetId(first);
          await loadThemes(cli, first);
        }
      } catch (e) {
        toast.push({ ok: false, text: String(e) });
      }
    })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const selectTarget = async (id: string) => {
    if (id === targetId || !cliPath) return;
    setTargetId(id);
    setSelected("");
    try {
      await loadThemes(cliPath, id);
    } catch (e) {
      setThemes([]);
      toast.push({ ok: false, text: String(e) });
    }
  };

  const doApply = async () => {
    if (!target) return;
    if (!selected) {
      toast.push({ ok: false, text: t("themes.selectFirst") });
      return;
    }
    setLoading(true);
    try {
      const args = ["apply", selected, "--target", target.id];
      if (target.kind === "desktop") args.push("--restart-if-needed");
      await runCli(cliPath, args);
      toast.push({ ok: true, text: t("themes.applied", { name: selectedTheme?.name ?? selected }) });
      await loadTargets(cliPath);
    } catch (e) {
      toast.push({ ok: false, text: String(e) });
    } finally {
      setLoading(false);
    }
  };

  /** 桌面端首次应用可能重启目标应用,先弹说明性确认;CLI 直接应用。 */
  const requestApply = () => {
    if (!target) return;
    if (!selected) {
      toast.push({ ok: false, text: t("themes.selectFirst") });
      return;
    }
    if (target.kind === "desktop") setConfirmDesktopApply(true);
    else void doApply();
  };

  const removeTheme = async () => {
    if (!target) return;
    setLoading(true);
    try {
      await runCli(cliPath, ["remove", "--target", target.id]);
      toast.push({ ok: true, text: t("themes.restored") });
      await loadTargets(cliPath);
    } catch (e) {
      toast.push({ ok: false, text: String(e) });
    } finally {
      setLoading(false);
    }
  };

  const exportTheme = async () => {
    if (!target || target.kind !== "cli") return;
    if (!selected) {
      toast.push({ ok: false, text: t("themes.selectFirst") });
      return;
    }
    setExporting(true);
    try {
      const info = await ipc.appInfo();
      const dir = await ipc.joinPath([info.data_dir, "exports"]);
      await runCli(cliPath, ["apply", selected, "--target", target.id, "--export", dir]);
      toast.push({ ok: true, text: t("themes.exported", { path: dir }) });
    } catch (e) {
      toast.push({ ok: false, text: String(e) });
    } finally {
      setExporting(false);
    }
  };

  const pickImage = async () => {
    try {
      const file = await openDialog({
        multiple: false,
        filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "webp", "bmp", "gif"] }],
      });
      if (typeof file === "string") setCustomImage(file);
    } catch (e) {
      toast.push({ ok: false, text: String(e) });
    }
  };

  const createCustom = async () => {
    if (!cliPath) return;
    if (!customImage) {
      toast.push({ ok: false, text: t("themes.custom.noImage") });
      return;
    }
    const name = customName.trim() || customImage.split(/[\\/]/).pop()?.replace(/\.[^.]+$/, "") || "custom";
    setCreating(true);
    try {
      const args = ["create", name, "--image", customImage];
      if (!autoAccent && customAccent) args.push("--accent", customAccent);
      const output = await runCli(cliPath, args);
      const created = JSON.parse(output) as { id: string; name: string };
      toast.push({ ok: true, text: t("themes.custom.created", { name: created.name }) });
      setCustomImage("");
      setCustomName("");
      await loadThemes(cliPath, targetId);
      setSelected(created.id);
    } catch (e) {
      toast.push({ ok: false, text: String(e) });
    } finally {
      setCreating(false);
    }
  };

  const deleteCustom = async (id: string) => {
    if (!cliPath) return;
    try {
      await runCli(cliPath, ["delete-theme", id]);
      toast.push({ ok: true, text: t("themes.custom.deleted") });
      if (selected === id) setSelected("");
      await loadThemes(cliPath, targetId);
    } catch (e) {
      toast.push({ ok: false, text: String(e) });
    }
  };

  const createShortcut = async () => {
    if (!target || target.kind !== "desktop") return;
    setLoading(true);
    try {
      const output = await runCli(cliPath, ["shortcut", "--target", target.id]);
      const result = JSON.parse(output) as { shortcut: string };
      toast.push({ ok: true, text: t("themes.shortcutCreated", { path: result.shortcut }) });
    } catch (e) {
      toast.push({ ok: false, text: String(e) });
    } finally {
      setLoading(false);
    }
  };

  return (
    <>
      <PageHeader title={t("themes.title")} description={t("themes.description")} />
      <div className="space-y-4 px-6 py-5">
        {/* 目标分类 */}
        <div className="flex flex-wrap gap-2">
          {targets.map((x) => {
            const Icon = x.kind === "desktop" ? Monitor : Terminal;
            const active = x.id === targetId;
            return (
              <button
                key={x.id}
                onClick={() => selectTarget(x.id)}
                className={clsx(
                  "flex items-center gap-2 rounded-xl border px-3 py-2 text-xs font-semibold transition-all",
                  active
                    ? "border-[var(--accent-500)] bg-[var(--accent-50)] text-[var(--accent-700)] shadow-sm"
                    : "border-[var(--brand-200)] bg-white text-[var(--brand-600)] hover:border-[var(--brand-300)]",
                )}
              >
                <Icon size={13} />
                {local(`themes.targets.${x.id}`, x.displayName)}
                <span
                  className={clsx(
                    "h-2 w-2 rounded-full",
                    x.currentTheme
                      ? "bg-[var(--accent-500)]"
                      : x.installed
                        ? "bg-emerald-500"
                        : "bg-[var(--brand-300)]",
                  )}
                />
              </button>
            );
          })}
        </div>

        {target && (
          <div className={clsx("space-y-4", !target.installed && "opacity-60")}>
            {/* 工具状态卡 */}
            <div className="surface-card p-4">
              <div className="flex flex-wrap items-center gap-2">
                <div className="flex h-7 w-7 items-center justify-center rounded-lg bg-[var(--brand-100)] text-[var(--brand-500)]">
                  {target.kind === "desktop" ? <Monitor size={14} /> : <Terminal size={14} />}
                </div>
                <div className="text-sm font-semibold text-[var(--brand-900)]">
                  {local(`themes.targets.${target.id}`, target.displayName)}
                </div>
                {!target.installed && <span className="pill pill-muted">{t("themes.notInstalled")}</span>}
                {currentThemeName && (
                  <span className="pill pill-success">
                    <CheckCircle2 size={10} /> {t("themes.currentTheme", { name: currentThemeName })}
                  </span>
                )}
              </div>
              <div className="mt-2 text-xs leading-5 text-[var(--brand-500)]">
                {t(target.kind === "desktop" ? "themes.mechanism.desktop" : "themes.mechanism.cli")}
              </div>
              {target.detail && (
                <div className="mt-1 font-mono text-[11px] leading-4 text-[var(--brand-400)]">{target.detail}</div>
              )}
              {!target.installed && (
                <div className="mt-2 flex items-center gap-1.5 text-xs text-amber-600">
                  <AlertCircle size={13} />
                  {t("themes.notInstalledHint")}
                </div>
              )}
              {target.kind === "cli" && (
                <div className="mt-3 rounded-lg bg-[var(--brand-900)]/90 px-3 py-2 text-[11px] leading-4 text-white/60">
                  {t("themes.cliHint", {
                    name: selectedTheme
                      ? `${local(`themes.targets.${target.id}`, target.displayName)} · ${selectedTheme.name}`
                      : "…",
                  })}
                </div>
              )}
            </div>

            {/* 皮肤网格 */}
            <div className="surface-card p-4">
              <div className="mb-3 flex items-center gap-2">
                <div className="flex h-7 w-7 items-center justify-center rounded-lg bg-[var(--brand-100)] text-[var(--brand-500)]">
                  <Paintbrush size={14} />
                </div>
                <div className="text-sm font-semibold text-[var(--brand-900)]">{t("themes.available")}</div>
              </div>
              <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
                {themes.map((theme) => (
                  <button
                    key={theme.id}
                    onClick={() => setSelected(theme.id)}
                    className={clsx(
                      "flex items-center gap-3 rounded-xl border p-3 text-left transition-all",
                      selected === theme.id
                        ? "border-[var(--accent-500)] bg-[var(--accent-50)]"
                        : "border-[var(--brand-200)] bg-white hover:border-[var(--brand-300)]",
                    )}
                  >
                    <ThemePreview preview={theme.preview} />
                    <div className="min-w-0">
                      <div className="truncate text-sm font-medium text-[var(--brand-800)]">{theme.name}</div>
                      <div className="truncate text-[11px] text-[var(--brand-400)]">{theme.description}</div>
                    </div>
                  </button>
                ))}
              </div>

              <div className="mt-4 flex flex-wrap gap-2">
                <Button variant="default" size="sm" disabled={loading || exporting || !selected || !target.installed} onClick={requestApply}>
                  {loading ? <Loader2 size={14} className="animate-spin" /> : <Paintbrush size={14} />}
                  {t("themes.apply")}
                </Button>
                {target.kind === "cli" && (
                  <Button variant="default" size="sm" disabled={loading || exporting || !selected || !target.installed} onClick={exportTheme}>
                    {exporting ? <Loader2 size={14} className="animate-spin" /> : <FileDown size={14} />}
                    {t("themes.export")}
                  </Button>
                )}
                <ConfirmButton
                  variant="ghost"
                  size="sm"
                  disabled={loading || exporting || !target.installed}
                  busy={loading}
                  confirmLabel={t("common.confirmRestore")}
                  cancelLabel={t("common.cancel")}
                  onConfirm={() => void removeTheme()}
                >
                  <RotateCcw size={14} />
                  {t("themes.restore")}
                </ConfirmButton>
                {target.kind === "desktop" && (
                  <Button variant="ghost" size="sm" disabled={loading || exporting || !target.installed} onClick={createShortcut}>
                    <Monitor size={14} />
                    {t("themes.shortcut")}
                  </Button>
                )}
              </div>
            </div>
          </div>
        )}

        {/* 自定义主题（图片导入） */}
        <div className="surface-card p-4">
          <div className="mb-3 flex items-center gap-2">
            <div className="flex h-7 w-7 items-center justify-center rounded-lg bg-[var(--brand-100)] text-[var(--brand-500)]">
              <ImagePlus size={14} />
            </div>
            <div className="text-sm font-semibold text-[var(--brand-900)]">{t("themes.custom.title")}</div>
          </div>

          <div className="flex flex-col gap-3">
            <div className="flex flex-wrap items-center gap-2">
              <Button variant="default" size="sm" onClick={pickImage}>
                <ImagePlus size={14} />
                {t("themes.custom.pickImage")}
              </Button>
              {customImage && (
                <span className="max-w-xs truncate font-mono text-[11px] text-[var(--brand-500)]">{customImage}</span>
              )}
            </div>
            <div className="flex flex-wrap items-center gap-3">
              <input
                className="form-input max-w-xs"
                value={customName}
                onChange={(e) => setCustomName(e.target.value)}
                placeholder={t("themes.custom.namePlaceholder")}
              />
              <label className="flex items-center gap-1.5 text-xs text-[var(--brand-600)]">
                <input type="checkbox" checked={autoAccent} onChange={(e) => setAutoAccent(e.target.checked)} />
                {t("themes.custom.autoAccent")}
              </label>
              {!autoAccent && (
                <input
                  type="color"
                  value={customAccent}
                  onChange={(e) => setCustomAccent(e.target.value)}
                  className="h-7 w-10 cursor-pointer rounded border border-[var(--brand-200)]"
                />
              )}
              <Button variant="default" size="sm" disabled={creating || !customImage} onClick={createCustom}>
                {creating ? <Loader2 size={14} className="animate-spin" /> : <ImagePlus size={14} />}
                {t("themes.custom.create")}
              </Button>
            </div>
            <div className="text-[11px] leading-4 text-[var(--brand-400)]">{t("themes.custom.hint")}</div>
          </div>

          {themes.some((x) => x.id.startsWith("custom-")) && (
            <div className="mt-3 flex flex-wrap gap-2 border-t border-[var(--brand-100)] pt-3">
              {themes
                .filter((x) => x.id.startsWith("custom-"))
                .map((x) => (
                  <span key={x.id} className="pill pill-muted gap-1.5">
                    {x.name}
                    <button onClick={() => deleteCustom(x.id)} className="text-[var(--brand-400)] hover:text-red-500" title={t("themes.custom.delete")}>
                      <Trash2 size={11} />
                    </button>
                  </span>
                ))}
            </div>
          )}
        </div>

        {/* 安全说明 */}
        <div className="surface-card p-4">
          <div className="mb-2 flex items-start gap-2 text-xs text-[var(--brand-500)]">
            <AlertCircle size={14} className="mt-0.5 shrink-0" />
            <div>
              <p className="font-medium text-[var(--brand-700)]">{t("themes.safety.title")}</p>
              <p className="mt-1">{t("themes.safety.body")}</p>
            </div>
          </div>
        </div>
      </div>

      {/* 桌面端应用前确认:首次可能重启目标应用 */}
      <Modal open={confirmDesktopApply} title={t("themes.applyDesktopTitle")} onClose={() => setConfirmDesktopApply(false)} size="md">
        <p className="text-xs leading-5 text-[var(--brand-600)]">{t("themes.applyDesktopBody")}</p>
        <div className="mt-4 flex justify-end gap-2">
          <Button variant="ghost" size="sm" onClick={() => setConfirmDesktopApply(false)}>
            {t("common.cancel")}
          </Button>
          <Button
            variant="primary"
            size="sm"
            disabled={loading}
            onClick={() => {
              setConfirmDesktopApply(false);
              void doApply();
            }}
          >
            {loading ? <Loader2 size={13} className="animate-spin" /> : <Paintbrush size={13} />}
            {t("themes.confirmApply")}
          </Button>
        </div>
      </Modal>
    </>
  );
}

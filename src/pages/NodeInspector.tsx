import { useState } from "react";
import { Link } from "react-router-dom";
import {
  Check,
  CopyPlus,
  FolderOpen,
  Settings2,
  Trash2,
  X,
} from "lucide-react";
import {
  ipc,
  type ExternalCli,
  type Provider,
  type TeamNode,
  type Tool,
} from "@/ipc";
import { useI18n } from "@/i18n";
import { cliNames } from "@/components/TeamCanvas";
import ConfirmButton from "@/components/ConfirmButton";
import { profiles, teamAgent } from "./teamModel";

export default function NodeInspector({
  node,
  providers,
  onChange,
  onClose,
  onRemove,
  canRemove,
  onError,
  onImport,
  onDuplicate,
  onChoose,
}: {
  node: TeamNode;
  providers: Provider[];
  onChange: (n: TeamNode) => void;
  onClose: () => void;
  onRemove: () => void;
  canRemove: boolean;
  onError: (message: string) => void;
  onImport: (tool: Tool) => Promise<Provider>;
  onDuplicate?: () => void;
  onChoose: () => void;
}) {
  const { t } = useI18n();
  const profile = node.external
    ? node.external.program in profiles
      ? node.external.program
      : "custom"
    : node.agent.tool;
  const [picking, setPicking] = useState(false);
  const update = (patch: Partial<TeamNode>) => onChange({ ...node, ...patch });
  const agent = (patch: Partial<TeamNode["agent"]>) =>
    update({ agent: { ...node.agent, ...patch } });
  const ext = (patch: Partial<ExternalCli>) => {
    if (node.external) update({ external: { ...node.external, ...patch } });
  };
  const pick = async () => {
    setPicking(true);
    try {
      const p = await ipc.pickFile();
      if (p) ext({ program: p });
    } catch (e) {
      onError(String(e));
    } finally {
      setPicking(false);
    }
  };
  function switchProfile(v: string) {
    if (v in profiles)
      update({
        agent: {
          ...node.agent,
          tool: "external",
          provider_id: "",
          model: null,
          input_price_per_million: 0,
          output_price_per_million: 0,
        },
        external: { program: v === "custom" ? "" : v, ...profiles[v] },
      });
    else
      update({
        agent: {
          ...teamAgent(v as Tool, providers),
          instructions: node.agent.instructions,
        },
        external: null,
      });
  }
  return (
    <aside className="studio-inspector" aria-label={t("studio.editNode")}>
      <header>
        <span>
          <Settings2 size={15} />
          {t("studio.editNode")}
        </span>
        <button type="button" aria-label={t("common.close")} onClick={onClose}>
          <X size={17} />
        </button>
      </header>
      <label>
        {t("studio.name")}
        <input
          value={node.name}
          maxLength={64}
          onChange={(e) => update({ name: e.target.value })}
        />
      </label>
      <label>
        CLI
        <select
          aria-label="CLI"
          value={profile}
          onChange={(e) => switchProfile(e.target.value)}
        >
          {(["claude", "kimi", "codex"] as const).map((tool) => (
            <option key={tool} value={tool}>
              {cliNames[tool]}
            </option>
          ))}
          {node.role === "worker" && (
            <>
              {["gemini", "opencode", "aider", "custom"].map((p) => (
                <option key={p} value={p}>
                  {p === "custom"
                    ? t("studio.custom")
                    : {
                        gemini: "Gemini CLI",
                        opencode: "OpenCode",
                        aider: "Aider",
                      }[p]}
                </option>
              ))}
            </>
          )}
        </select>
      </label>
      {!node.external ? (
        <>
          <label>
            {t("delivery.provider")}
            <select
              value={node.agent.provider_id}
              onChange={(e) => {
                const p = providers.find((p) => p.id === e.target.value);
                agent({
                  provider_id: e.target.value,
                  model: p?.model ?? null,
                  input_price_per_million: 0,
                  output_price_per_million: 0,
                });
              }}
            >
              <option value="@local">{t("studio.local")}</option>
              {providers
                .filter((p) => p.tool === node.agent.tool)
                .map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name}
                  </option>
                ))}
            </select>
          </label>
          {(!node.agent.provider_id || node.agent.provider_id === "@local") && (
            <div className="studio-inline">
              <button
                type="button"
                disabled={picking}
                className="studio-text-link"
                onClick={async () => {
                  setPicking(true);
                  try {
                    const p = await onImport(node.agent.tool as Tool);
                    agent({
                      provider_id: p.id,
                      model: p.model,
                      input_price_per_million: 0,
                      output_price_per_million: 0,
                    });
                  } catch (e) {
                    onError(String(e));
                  } finally {
                    setPicking(false);
                  }
                }}
              >
                {t("studio.import")}
              </button>
              <Link className="studio-text-link" to="/providers">
                {t("nav.providers")} ↗
              </Link>
            </div>
          )}
        </>
      ) : (
        <>
          {profile === "custom" && (
            <label>
              {t("studio.program")}
              <div className="studio-inline">
                <input
                  value={node.external.program}
                  onChange={(e) => ext({ program: e.target.value })}
                />
                <button
                  disabled={picking}
                  onClick={pick}
                  aria-label={t("studio.program")}
                >
                  <FolderOpen size={15} />
                </button>
              </div>
            </label>
          )}
          <label>
            {t("studio.args")}
            <textarea
              rows={3}
              value={node.external.args.join("\n")}
              onChange={(e) => ext({ args: e.target.value.split("\n") })}
            />
          </label>
          <p className="studio-hint">{t("studio.argHelp")}</p>
          <label>
            {t("studio.keyEnv")}
            <input
              value={node.external.key_env}
              onChange={(e) => ext({ key_env: e.target.value })}
            />
          </label>
          {node.external.key_env && (
            <label>
              {t("studio.keyTarget")}
              <input
                placeholder={node.external.key_env}
                value={node.external.key_target ?? ""}
                onChange={(e) => ext({ key_target: e.target.value })}
              />
            </label>
          )}
          <label>
            {t("studio.homeEnv")}
            <input
              value={node.external.home_env}
              onChange={(e) => ext({ home_env: e.target.value })}
            />
          </label>
        </>
      )}
      <label>
        {t("delivery.model")}
        <input
          value={node.agent.model ?? ""}
          placeholder={t("delivery.modelDefault")}
          onChange={(e) => {
            const model = e.target.value || null;
            if (node.external && profile !== "custom") {
              let args = [...node.external.args];
              if (model && !args.some((a) => a.includes("{model}"))) {
                const i = profile === "opencode" && args[0] === "run" ? 1 : 0;
                args.splice(i, 0, "--model", "{model}");
              }
              if (!model)
                args = args.filter(
                  (v, i) =>
                    v !== "{model}" &&
                    !(v === "--model" && args[i + 1] === "{model}"),
                );
              update({
                agent: {
                  ...node.agent,
                  model,
                  input_price_per_million: 0,
                  output_price_per_million: 0,
                },
                external: { ...node.external, args },
              });
            } else
              agent({
                model,
                input_price_per_million: 0,
                output_price_per_million: 0,
              });
          }}
        />
      </label>
      <button type="button" className="studio-text-link" onClick={onChoose}>
        {t("models.catalog")}
      </button>
      {node.role === "worker" && (
        <label>
          {t("studio.scope")}
          <input
            value={node.directory}
            placeholder={t("studio.root")}
            onChange={(e) => update({ directory: e.target.value.trim() })}
          />
        </label>
      )}
      <label>
        {t("studio.duties")}
        <textarea
          rows={2}
          maxLength={1000}
          value={node.agent.instructions}
          onChange={(e) => agent({ instructions: e.target.value })}
        />
      </label>
      {!node.external && (
        <details>
          <summary>{t("delivery.pricing")}</summary>
          {(["input", "output"] as const).map((dir) => {
            const key = `${dir}_price_per_million` as const;
            return (
              <label key={key}>
                {t(
                  dir === "input"
                    ? "delivery.inputPrice"
                    : "delivery.outputPrice",
                )}
                <input
                  type="number"
                  min={0}
                  step="any"
                  value={node.agent[key]}
                  onChange={(e) => agent({ [key]: Number(e.target.value) })}
                />
              </label>
            );
          })}
        </details>
      )}
      <footer>
        {canRemove && (
          <ConfirmButton
            label={t("studio.removeNode")}
            confirmLabel={t("common.confirmDelete")}
            cancelLabel={t("common.cancel")}
            onConfirm={onRemove}
          >
            <Trash2 size={15} />
          </ConfirmButton>
        )}
        {onDuplicate && (
          <button className="studio-action" onClick={onDuplicate}>
            <CopyPlus size={14} />
            {t("studio.duplicate")}
          </button>
        )}
        <button className="studio-action" onClick={onClose}>
          <Check size={14} />
          {t("studio.done")}
        </button>
      </footer>
    </aside>
  );
}

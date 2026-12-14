import { useState, useEffect, useRef } from "react";
import { useMutation, useQuery } from "@tanstack/react-query";
import { Link } from "react-router-dom";
import {
  ArrowUpRight,
  Check,
  ChevronRight,
  FolderOpen,
  Loader2,
  Play,
  SlidersHorizontal,
} from "lucide-react";
import Modal from "@/components/Modal";
import { useI18n } from "@/i18n";
import {
  ipc,
  type DeliveryRun,
  type Provider,
  type TaskInteraction,
  type TeamDesign,
  type TeamNode,
  type Workspace,
} from "@/ipc";
import ModelLibrary from "./ModelLibrary";
import { applyChoice, nodeRoute, routesFor } from "./modelChoices";
import {
  readJson,
  removeStored,
  writeJson,
  cliLabel,
  MemberIcon,
  resultKey,
} from "./roomUtils";
import "@/models.css";

export interface BriefSeed {
  design: TeamDesign;
  source?: DeliveryRun;
  unused?: string[];
  firstUse?: boolean;
}

export default function TaskBrief({
  workspace,
  seed,
  providers,
  onClose,
  onPublished,
}: {
  workspace: Workspace;
  seed: BriefSeed;
  providers: Provider[];
  onClose: () => void;
  onPublished: (run: DeliveryRun) => void;
}) {
  const { t } = useI18n();
  const { source } = seed;
  const commandInput = useRef<HTMLInputElement>(null);
  const key =
    `task-room.brief.${workspace.id}` + (source ? `.${source.id}` : "");
  const [draft] = useState(() =>
    readJson(key, {
      objective: source
        ? [
            source.objective,
            ...(source.attempts[source.attempts.length - 1]?.feedback
              ? [
                  t("desk.feedback") +
                    " " +
                    source.attempts[source.attempts.length - 1].feedback,
                ]
              : []),
            ...(seed.unused ?? []),
          ].join("\n\n")
        : "",
      interaction: source?.interaction ?? ("decisions" as TaskInteraction),
    }),
  );
  const [objective, setObjective] = useState(draft.objective);
  const [interaction, setInteraction] = useState(draft.interaction);
  const [full, setFull] = useState(seed.design);
  const [small, setSmall] = useState<TeamDesign>(() => {
    const lead = seed.design.nodes.find((n) => n.role === "leader");
    const review = seed.design.nodes.find((n) => n.role === "reviewer");
    if (!lead || !review) return seed.design;
    const worker = {
      ...lead,
      id: "implement",
      name: t("desk.implement"),
      role: "worker" as const,
      x: 272,
      agent: { ...lead.agent, instructions: "" },
    };
    return {
      ...seed.design,
      nodes: [lead, worker, review],
      edges: [
        { from: lead.id, to: worker.id },
        { from: worker.id, to: review.id },
      ],
    };
  });
  const [compact, setCompact] = useState(false);
  const design = compact ? small : full;
  const setDesign = compact ? setSmall : setFull;
  const [editing, setEditing] = useState<string>();
  const selected = design.nodes.find((n) => n.id === editing);
  useEffect(() => {
    if (objective || interaction !== "decisions")
      writeJson(key, { objective, interaction });
    else removeStored(key);
  }, [objective, interaction, key]);
  const preflight = useQuery({
    queryKey: ["team-preflight", workspace.id, design.nodes, design.edges],
    queryFn: () =>
      ipc.teamPreflight(workspace.id, {
        ...design,
        budget: seed.design.budget,
        verification_command: null,
      }),
    retry: false,
    refetchOnWindowFocus: false,
    gcTime: 0,
  });
  const issues = preflight.data?.checks.filter((c) => c.issue) ?? [];
  const hasIssues = !!preflight.error || issues.length > 0;
  const blocked = !preflight.data || preflight.isFetching || hasIssues;
  const publish = useMutation({
    mutationFn: () =>
      ipc.publishTeamTask(workspace.id, objective.trim(), design, interaction),
    onSuccess: (run) => {
      removeStored(key);
      onPublished(run);
    },
  });
  const update = (next: TeamNode) =>
    setDesign((old) => ({
      ...old,
      nodes: old.nodes.map((n) => (n.id === next.id ? next : n)),
    }));
  if (selected)
    return (
      <ModelLibrary
        node={selected}
        nodes={design.nodes}
        providers={providers}
        onClose={() => setEditing(undefined)}
        onApply={(next) => {
          update(next);
          setEditing(undefined);
        }}
      />
    );
  const budget = design.budget;
  const close = () => {
    if (!publish.isPending) onClose();
  };
  return (
    <Modal
      open
      title={t(source ? "desk.again" : "room.newTask")}
      size="2xl"
      onClose={close}
    >
      <form
        className="af-brief"
        onSubmit={(e) => {
          e.preventDefault();
          if (
            !blocked &&
            objective.trim() &&
            !publish.isPending &&
            objective.length <= 4000
          )
            publish.mutate();
        }}
      >
        <div className="brief-scroll">
          <fieldset disabled={publish.isPending}>
            <div className="brief-project">
              <FolderOpen size={15} />
              <b>{workspace.name}</b>
              <span>{workspace.project_path}</span>
            </div>
            {source && (
              <div className="brief-warning">
                {t("desk.fresh")} · {t(resultKey(source))}
                {source.error && <p>{source.error}</p>}
              </div>
            )}
            <label className="brief-goal">
              {t("room.briefLabel")}
              <textarea
                value={objective}
                onChange={(e) => setObjective(e.target.value)}
                placeholder={t("room.briefPlaceholder")}
                rows={3}
                maxLength={4000}
                required
              />
            </label>
            {objective.length > 4000 && (
              <span role="alert">{objective.length} / 4000</span>
            )}
            <div className="brief-caption">
              <b>{t("desk.once")}</b>
              {seed.firstUse && (
                <div className="desk-tabs">
                  <button
                    type="button"
                    aria-pressed={!compact}
                    onClick={() => setCompact(false)}
                  >
                    {t("desk.full")}
                  </button>
                  <button
                    type="button"
                    aria-pressed={compact}
                    onClick={() => setCompact(true)}
                  >
                    {t("desk.small")}
                  </button>
                </div>
              )}
              <Link to="/team-settings">
                {t("nav.teamSettings")} <ArrowUpRight size={13} />
              </Link>
            </div>
            <div className="brief-table">
              {design.nodes.map((node) => {
                const routes = routesFor(
                  node,
                  design.nodes,
                  providers,
                  t("studio.local"),
                );
                const current = nodeRoute(node);
                const issue = issues.find((c) => c.node_id === node.id)?.issue;
                const upstream = design.edges
                  .filter((e) => e.to === node.id)
                  .map((e) => design.nodes.find((n) => n.id === e.from)?.name)
                  .join(" · ");
                return (
                  <div className="brief-node" key={node.id}>
                    <div className="brief-name">
                      <MemberIcon node={node} />
                      <div>
                        <b>{node.name}</b>
                        <small>
                          {node.directory || "./"}
                          {upstream &&
                            ` · ${t("desk.after", { names: upstream })}`}
                        </small>
                        {issue && (
                          <small className="brief-issue">
                            {t(`desk.issue.${issue}`)}
                          </small>
                        )}
                      </div>
                    </div>
                    <select
                      value={current}
                      aria-label={`${node.name} · ${t("models.connection")}`}
                      onChange={(e) => {
                        const route = routes.find(
                          (item) => item.key === e.target.value,
                        );
                        if (route) update(applyChoice(node, route, null));
                      }}
                    >
                      {!routes.some((r) => r.key === current) && (
                        <option value={current} disabled>
                          {cliLabel(node)} · {node.agent.provider_id || "—"}
                        </option>
                      )}
                      {routes.map((r) => (
                        <option key={r.key} value={r.key}>
                          {r.cli} · {r.label}
                        </option>
                      ))}
                    </select>
                    <button
                      type="button"
                      aria-label={t("models.assignTitle", { name: node.name })}
                      onClick={() => setEditing(node.id)}
                    >
                      <span>
                        {node.agent.model ||
                          routes.find((r) => r.key === current)?.defaultModel ||
                          t("models.follow")}
                      </span>
                      <ChevronRight size={14} />
                    </button>
                  </div>
                );
              })}
            </div>
            <div className="brief-health" role="status">
              <span
                className={
                  hasIssues && !preflight.isFetching ? "brief-issue" : ""
                }
              >
                {preflight.isFetching
                  ? t("desk.checking")
                  : preflight.error
                    ? String(preflight.error)
                    : issues.length
                      ? t("desk.checkErrors", { n: issues.length })
                      : t("desk.checked")}
              </span>
              <button
                type="button"
                disabled={preflight.isFetching}
                onClick={() => void preflight.refetch()}
              >
                {t("desk.checkAgain")}
              </button>
            </div>
            <div className="brief-modes">
              {(["automatic", "decisions", "guided"] as const).map((mode) => (
                <label key={mode}>
                  <input
                    type="radio"
                    name="interaction"
                    checked={interaction === mode}
                    onChange={() => setInteraction(mode)}
                  />
                  <span>
                    {t(`room.${mode}`)}
                    <small>{t(`desk.${mode}`)}</small>
                  </span>
                  {interaction === mode && <Check size={15} />}
                </label>
              ))}
            </div>
            {interaction === "decisions" && (
              <small className="brief-explain">{t("desk.decisionNote")}</small>
            )}
            <details
              className="brief-budget"
              onInvalidCapture={(e) => {
                e.currentTarget.open = true;
              }}
            >
              <summary>
                <SlidersHorizontal size={14} /> {t("delivery.budget")} ·{" "}
                {t("delivery.maxAttempts")} {budget.max_attempts}{" "}
                {budget.max_cost_usd != null && ` · $${budget.max_cost_usd}`}{" "}
                {budget.max_tokens != null &&
                  ` · ${budget.max_tokens.toLocaleString()} tokens`}
              </summary>
              <div>
                {(
                  [
                    "max_tokens",
                    "max_cost_usd",
                    "max_attempts",
                    "stage_timeout_secs",
                  ] as const
                ).map((field, i) => (
                  <label key={field}>
                    {t(
                      `delivery.${["maxTokens", "maxCost", "maxAttempts", "timeout"][i]}`,
                    )}
                    <input
                      type="number"
                      min={[1, 0.000001, 1, 30][i]}
                      max={[undefined, undefined, 5, 7200][i]}
                      step={i === 1 ? "any" : 1}
                      required={i >= 2}
                      value={budget[field] ?? ""}
                      onChange={(e) =>
                        setDesign({
                          ...design,
                          budget: {
                            ...budget,
                            [field]:
                              e.target.value === ""
                                ? null
                                : Number(e.target.value),
                          },
                        })
                      }
                    />
                  </label>
                ))}
              </div>
              <small>{t("delivery.budgetHelp")}</small>
            </details>
            <label className="brief-command">
              {t("delivery.verification")}
              <input
                ref={commandInput}
                value={design.verification_command ?? ""}
                placeholder="npm test"
                onChange={(e) =>
                  setDesign({
                    ...design,
                    verification_command: e.target.value || null,
                  })
                }
              />
            </label>
            {!!preflight.data?.commands.length && (
              <div className="brief-checks">
                <span>{t("desk.suggest")}</span>
                {preflight.data.commands.map((cmd) => (
                  <button
                    key={cmd}
                    type="button"
                    onClick={() =>
                      setDesign({ ...design, verification_command: cmd })
                    }
                  >
                    {cmd}
                  </button>
                ))}
              </div>
            )}
          </fieldset>
        </div>
        <footer>
          {publish.error && (
            <div className="room-inline-error" role="alert">
              {String(publish.error)}
            </div>
          )}
          <div className="brief-disclosure">
            <button
              type="button"
              className="brief-preview"
              disabled={publish.isPending}
              title={design.verification_command || t("delivery.verification")}
              onClick={() => {
                const input = commandInput.current;
                input?.focus({ preventScroll: true });
                input?.scrollIntoView?.({ block: "center" });
              }}
            >
              {design.verification_command?.trim() ? (
                <>
                  {t("delivery.verification")} ·{" "}
                  <code>{design.verification_command}</code>
                </>
              ) : (
                <b>{t("desk.noCheck")}</b>
              )}
            </button>
            {preflight.data?.windows_codex_worker && (
              <small>{t("desk.winWrite")}</small>
            )}
            <small>{t("desk.risk")}</small>
          </div>
          <button type="button" disabled={publish.isPending} onClick={close}>
            {t("common.cancel")}
          </button>
          <button
            type="submit"
            className="room-primary"
            disabled={
              blocked ||
              !objective.trim() ||
              objective.length > 4000 ||
              publish.isPending
            }
          >
            {publish.isPending ? (
              <Loader2 size={15} className="animate-spin" />
            ) : (
              <Play size={14} />
            )}
            {t("room.startTask")}
          </button>
        </footer>
      </form>
    </Modal>
  );
}

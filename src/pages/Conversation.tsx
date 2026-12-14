import { useEffect, useRef, useState } from "react";
import { Link } from "react-router-dom";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import {
  Activity,
  ArrowRight,
  ArrowDown,
  ArrowUpRight,
  Circle,
  CircleAlert,
  Download,
  FileDiff,
  History,
  Inbox,
  ListChecks,
  Loader2,
  MessageSquareText,
  Send,
  ShieldCheck,
  SkipForward,
  GitMerge,
} from "lucide-react";
import clsx from "clsx";
import Modal from "@/components/Modal";
import { useI18n } from "@/i18n";
import { useToast } from "@/components/Toast";
import {
  ipc,
  type DeliveryRun,
  type DeliveryStatus,
  type RoomEvent,
  type RoomSnapshot,
  type TeamNode,
} from "@/ipc";
import { resultKey, cliLabel, readJson, writeJson, removeStored, MemberIcon } from "./roomUtils";

const ACTIVE: DeliveryStatus[] = ["queued", "planning", "working", "verifying", "reviewing"];
export const isActive = (run: DeliveryRun) => ACTIVE.includes(run.status);
const time = (value: string) => {
  const date = new Date(value);
  return Number.isNaN(date.getTime())
    ? value
    : date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
};

function Status({ run }: { run: DeliveryRun }) {
  const { t } = useI18n();
  return (
    <span className={clsx("room-status", isActive(run) && "is-live", run.assurance && run.assurance !== "verified" ? "status-wait" : `status-${run.status}`)}>
      {isActive(run) ? (
        <Loader2 size={11} className="animate-spin" />
      ) : (
        <Circle size={7} fill="currentColor" />
      )}
      {t(resultKey(run))}
    </span>
  );
}

function EventItem({ event, nodes }: { event: RoomEvent; nodes: TeamNode[] }) {
  const { t } = useI18n();
  const node = nodes.find((item) => item.id === event.node_id);
  const name = node?.name ?? event.node_id ?? t("room.system");
  const sender = event.kind === "user" ? t("room.you") : name;
  const recipient =
    event.kind === "user"
      ? ` → ${name}`
      : node && event.kind === "output"
        ? ` · ${cliLabel(node)} · ${node.agent.model || t("models.follow")}`
        : "";
  return (
    <article className={clsx("room-event", `event-${event.kind}`)}>
      <div className="room-event-rail" aria-hidden="true">
        {event.kind === "user" ? (
          <MessageSquareText size={14} />
        ) : event.kind === "decision" ? (
          <CircleAlert size={14} />
        ) : event.kind === "output" ? (
          <ArrowRight size={14} />
        ) : (
          <Activity size={14} />
        )}
      </div>
      <div className="room-event-content">
        <header>
          <span>
            <strong>{sender}</strong>
            <small>{recipient}</small>
          </span>
          <span className="room-event-meta">
            {event.delivery && (
              <mark className={`delivery-${event.delivery}`}>{t(`room.delivery.${event.delivery}`)}</mark>
            )}
            <time dateTime={event.at}>{time(event.at)}</time>
          </span>
        </header>
        <p>{event.text}</p>
      </div>
    </article>
  );
}

function Collaboration({run, member}: {run: DeliveryRun; member?: TeamNode}) {
  const { t } = useI18n();
  const name = (id: string) => run.team?.nodes.find((n) => n.id === id)?.name ?? id;
  return <>{run.attempts.map((a) => {
    const reused = Object.entries(a.reused ?? {}).filter(([id]) => !member || member.id === id);
    const exchanges = (a.exchanges ?? []).filter((e) => !member || e.from === member.id || e.to === member.id);
    if (!exchanges.length && !reused.length) return null;
    return <div key={a.number} className="desk-collaboration">
      {exchanges.map((e) => <article key={e.answer.id}>
        <b>{t("desk.peer")} · {t("delivery.attemptN", {n:a.number})} · {name(e.from)} → {name(e.to)}</b>
        <p>{e.question}</p>
        <p><strong>{name(e.to)} · </strong>{e.answer.final_text || e.answer.stderr || t("desk.callFailed")}</p>
        <small>{t(e.applied_by ? "desk.replied" : "desk.notReplied")}</small>
      </article>)}
      {reused.length > 0 && <article>
        <b>{t("delivery.attemptN", {n:a.number})} · {t("desk.reuseNote")}</b>
        <div className="desk-carry">{reused.map(([id, n]) => <span key={id}>{name(id)} · {t("desk.reused", {n})}</span>)}</div>
      </article>}
    </div>;
  })}</>;
}

function EvidencePanel({ run, unused }: { run: DeliveryRun; unused: RoomEvent[] }) {
  const { t } = useI18n();
  const toast = useToast();
  const exportRun = useMutation({
    mutationFn: async () => {
      const dir = await ipc.pickDirectory(run.workspace_path);
      return dir ? ipc.exportDelivery(run.id, dir) : null;
    },
    onSuccess: (path) => {
      if (path) toast.push({ ok: true, text: t("delivery.exported", { path }) });
    },
    onError: (error) => toast.push({ ok: false, text: String(error) }),
  });
  // Never splice an older review into a newer, failed or unfinished attempt.
  const attempt = run.attempts[run.attempts.length - 1];
  const { verification, review } = attempt ?? {};
  return (
    <section className="room-evidence" aria-label={t("room.changesAcceptance")}>
      <div className="room-evidence-scroll">
        <section className="room-verdict">
          <div className="desk-row">
            <ShieldCheck size={16} />
            <b>{t("room.changesAcceptance")}</b>
            <b>{t("delivery.attempts", { n: run.current_attempt, max: run.budget.max_attempts })}</b>
            <button className="desk-button" disabled={exportRun.isPending} onClick={() => exportRun.mutate()}>
              {exportRun.isPending ? <Loader2 className="animate-spin" size={15} /> : <Download size={15} />}
              {t("delivery.export")}
            </button>
          </div>
          <p>{run.objective}</p>
          {run.assurance === "review_only" && <p className="desk-warning">{t("desk.noCheck")}</p>}
          <Collaboration run={run} />
          {run.error && <p className="room-run-error">{run.error}</p>}
          {attempt?.feedback && <pre>{attempt.feedback}</pre>}
          {unused.length > 0 && (
            <details open className="desk-warning">
              <summary>{t("desk.unused", { n: unused.length })}</summary>
              {unused.map((e) => (
                <p key={e.seq}>
                  <b>{run.team?.nodes.find((n) => n.id === e.node_id)?.name} · </b>
                  {e.text}
                </p>
              ))}
            </details>
          )}
        </section>
        <section>
          <h3>
            <ListChecks size={14} />
            {t("delivery.criteria")}
          </h3>
          {run.acceptance_criteria.length ? (
            <ul className="room-criteria">
              {run.acceptance_criteria.map((criterion, index) => (
                <li key={index}>{criterion}</li>
              ))}
            </ul>
          ) : (
            <p className="room-muted">{t("room.teamCriteria")}</p>
          )}
        </section>
        <section>
          <h3>
            <Activity size={14} />
            {t("room.verificationEvidence")}
          </h3>
          {run.verification_command && <code>{run.verification_command}</code>}
          {verification ? (
            <div className="room-evidence-result">
              <strong className={verification.success ? "evidence-pass" : "evidence-fail"}>
                {verification.success ? t("room.checkPassed") : t("room.checkFailed")}
              </strong>
              <span>
                {t("room.exitCode", { code: verification.exit_code ?? "—" })} ·{" "}
                {(verification.duration_ms / 1000).toFixed(1)}s
              </span>
              {(verification.stdout || verification.stderr) && (
                <pre>
                  {verification.stdout}
                  {verification.stderr}
                </pre>
              )}
            </div>
          ) : (
            <p className="room-muted">
              {run.verification_command || run.team?.verification_command
                ? t("room.noVerificationYet")
                : t("room.noVerificationConfigured")}
            </p>
          )}
        </section>
        <section>
          <h3>
            <ShieldCheck size={14} />
            {t("room.reviewEvidence")}
          </h3>
          {review ? (
            <pre className="room-review-text">
              {review.final_text || review.stderr || t("room.noReviewText")}
            </pre>
          ) : (
            <p className="room-muted">{t("room.noReviewYet")}</p>
          )}
        </section>
        <section className="room-diff-section">
          <h3>
            <FileDiff size={14} />
            {t("delivery.tab.diff")}
          </h3>
          <pre>{run.final_diff || t("delivery.noDiff")}</pre>
        </section>
        <section className="room-usage">
          <h3>{t("delivery.budgetEvidence")}</h3>
          <dl>
            <div>
              <dt>{t("delivery.reportedTokens")}</dt>
              <dd>{run.usage.reported ? run.usage.total_tokens.toLocaleString() : t("delivery.unknown")}</dd>
            </div>
            <div>
              <dt>{t("delivery.reportedCost")}</dt>
              <dd>
                {run.estimated_cost_usd == null
                  ? t("delivery.unknownCost")
                  : `$${run.estimated_cost_usd.toFixed(4)}`}
              </dd>
            </div>
          </dl>
          {!run.usage_complete && <small>{t("delivery.usageIncomplete")} </small>}
          {!run.cost_complete && <small>{t("delivery.partialCost")}</small>}
        </section>
        <Link className="room-full-history" to={`/deliveries?run=${run.id}`}>
          <History size={13} />
          {t("room.fullEvidence")}
          <ArrowUpRight size={12} />
        </Link>
      </div>
    </section>
  );
}

function Assignments({ run, room, member }: { run: DeliveryRun; room: RoomSnapshot; member?: TeamNode }) {
  const { t } = useI18n();
  const nodes = run.team!.nodes;
  const assignments = nodes.filter(
    (n) =>
      (!member || member.role === "leader" || member.id === n.id) &&
      room.assignments?.[n.id]?.node_id === n.id,
  );
  const inputs = run.attempts.flatMap((a) =>
    (a.members ?? []).flatMap((m) =>
      (m.handoffs ?? [])
        .filter((h) => !member || h.from === member.id || m.node_id === member.id)
        .map((h) => ({ ...h, to: m.name, round: a.number })),
    ),
  );
  const hasPeer = run.attempts.some((a) => a.exchanges?.some((e) => !member || [e.from, e.to].includes(member.id)));
  if (!inputs.length && !assignments.length && !hasPeer) return null;
  return (
    <details className="desk-assignments" key={member?.id ?? ""}>
      <summary>
        <GitMerge size={15} />
        {t("desk.assignments", { n: assignments.length, count: inputs.length })}
        {hasPeer && ` · ${t("desk.peer")}`}
      </summary>
      <div>
        <Collaboration run={run} member={member} />
        {assignments.map((node) => {
          const a = room.assignments![node.id];
          return (
            <article key={node.id}>
              <b>
                {node.name} · {node.directory || "./"}
              </b>
              <p>{a.task}</p>
              {a.clarification && <p>{a.clarification.question}</p>}
              <small>
                {t("delivery.criteria")} · {a.acceptance}
              </small>
            </article>
          );
        })}
        {inputs.map((input, i) => (
          <article key={i}>
            <b>
              {nodes.find((n) => n.id === input.from)?.name ?? input.from} → {input.to}
            </b>{" "}
            · {t("delivery.attemptN", { n: input.round })}
            <p>{input.summary}</p>
          </article>
        ))}
      </div>
    </details>
  );
}

function Timeline({
  events,
  nodes,
  member,
  run,
  room,
}: {
  events: RoomEvent[];
  nodes: TeamNode[];
  member?: TeamNode;
  run: DeliveryRun;
  room: RoomSnapshot;
}) {
  const { t } = useI18n();
  const viewport = useRef<HTMLDivElement>(null);
  const pinned = useRef(true);
  const [more, setMore] = useState(false);
  const jump = () => {
    const el = viewport.current;
    if (el) el.scrollTop = el.scrollHeight;
    pinned.current = true;
    setMore(false);
  };
  useEffect(() => {
    if (pinned.current) jump();
    else setMore(true);
  }, [events[events.length - 1]?.seq]);
  return (
    <div className="desk-log">
      <div
        ref={viewport}
        className="room-timeline"
        onScroll={(e) => {
          const el = e.currentTarget;
          pinned.current = el.scrollHeight - el.scrollTop - el.clientHeight < 35;
          if (pinned.current) setMore(false);
        }}
      >
        {events.length === 0 ? (
          <div className="room-timeline-empty">
            <MessageSquareText size={26} />
            <strong>{t(member ? "room.noMemberMessages" : "room.noEvents")}</strong>
            <p>{t(isActive(run) ? "room.eventsWillAppear" : "room.noRecordedEvents")}</p>
          </div>
        ) : (
          events.map((event) =>
            event.kind === "output" &&
            event.node_id === nodes.find((n) => n.role === "leader")?.id &&
            Object.keys(room.assignments ?? {}).length ? (
              <details key={event.seq} className="desk-plan">
                <summary>{t("desk.plan")}</summary>
                <EventItem event={event} nodes={nodes} />
              </details>
            ) : (
              <EventItem key={event.seq} event={event} nodes={nodes} />
            ),
          )
        )}
      </div>
      {more && (
        <button className="desk-button desk-jump" onClick={jump}>
          <ArrowDown size={14} />
          {t("desk.latest")}
        </button>
      )}
    </div>
  );
}

export default function Conversation({
  run,
  room,
  onRoom,
  onAgain,
}: {
  run: DeliveryRun;
  room: RoomSnapshot;
  onRoom: (room: RoomSnapshot) => void;
  onAgain: (unused: string[]) => void;
}) {
  const { t } = useI18n();
  const qc = useQueryClient();
  const nodes = run.team!.nodes;
  const workers = nodes.filter((n) => n.role === "worker");
  const live = isActive(run);
  const [view, setView] = useState<"feed" | "evidence" | "auto">("auto");
  const proof = view === "evidence" || (view === "auto" && !live);
  const [focus, setFocus] = useState<string>();
  const member = nodes.find((n) => n.id === focus);
  const [target, setTarget] = useState(
    () =>
      room.waiting_node ?? workers.find((n) => run.active_nodes?.includes(n.id))?.id ?? workers[0]?.id ?? "",
  );
  const recipient = member?.id ?? target;
  const worker = workers.find((n) => n.id === recipient);
  const gates =
    room.gates ?? (room.waiting_node ? [{ node_id: room.waiting_node, remaining_secs: null }] : []);
  const decision = gates.find((g) => g.node_id === recipient) ?? (!member ? gates[0] : undefined);
  const waiting = nodes.find((n) => n.id === decision?.node_id);
  const replying = waiting?.id === recipient;
  const question = waiting && room.assignments?.[waiting.id]?.clarification;
  const draftKey = `task-room.messages.${run.id}`;
  const [drafts, setDrafts] = useState(
    () => new Map(Object.entries(readJson<Record<string, string>>(draftKey, {}))),
  );
  const text = drafts.get(recipient) ?? "";
  const edit = (id: string, next: string) =>
    setDrafts((prev) => {
      const copy = new Map(prev);
      if (next) copy.set(id, next);
      else copy.delete(id);
      return copy;
    });
  useEffect(() => {
    if (drafts.size) writeJson(draftKey, Object.fromEntries(drafts));
    else removeStored(draftKey);
  }, [draftKey, drafts]);
  const retry = useRef<{ node: string; message: string; id: string } | null>(null);
  const apply = (snapshot: RoomSnapshot) => {
    onRoom(snapshot);
    void qc.invalidateQueries({ queryKey: ["deliveries"] });
  };
  const send = useMutation({
    mutationFn: ({ node, message, id }: NonNullable<typeof retry.current>) =>
      ipc.sendTaskMessage(run.id, node, message, id),
    onSuccess: (snapshot, request) => {
      retry.current = null;
      edit(request.node, "");
      apply(snapshot);
    },
  });
  const proceed = useMutation({
    mutationFn: (node: string) => ipc.continueTask(run.id, node),
    onSuccess: apply,
  });
  const [confirmStop, setConfirmStop] = useState(false);
  const stop = useMutation({
    mutationFn: () => ipc.stopTeamTask(run.id),
    onSuccess: (snapshot) => {
      setConfirmStop(false);
      apply(snapshot);
    },
  });
  const busy = send.isPending || proceed.isPending || stop.isPending;
  // Do not let a background refresh silently retarget an in-progress message.
  const lastGate = useRef(room.waiting_node);
  useEffect(() => {
    if (lastGate.current !== room.waiting_node && !member && !text && !busy && room.waiting_node) {
      setTarget(room.waiting_node);
    }
    lastGate.current = room.waiting_node;
  }, [room.waiting_node, member, text, busy]);
  const choose = (node?: TeamNode) => {
    if (node?.role === "worker") setTarget(node.id);
    setFocus(node?.id);
    setView("feed");
    send.reset();
    proceed.reset();
  };
  const events = room.events.filter((e) => !member || e.node_id === member.id).sort((a, b) => a.seq - b.seq);
  const unused = room.events.filter((e) => e.delivery === "unused");
  const upstream = run
    .team!.edges.filter((e) => e.to === member?.id)
    .map((e) => nodes.find((n) => n.id === e.from)?.name)
    .join(" · ");
  const hint = replying ? "desk.confirm" : worker?.agent.tool === "claude" ? "desk.claude" : run.interaction === "decisions" && !worker?.external ? "desk.context" : "desk.next";
  return (
    <div className="desk-split">
      <aside className="desk-rail">
        <div className="room-members" aria-label={t("room.members")}>
          <button
            className={clsx("room-member-all", !member && !proof && "is-selected")}
            disabled={busy}
            aria-pressed={!member && !proof}
            onClick={() => choose()}
          >
            <Inbox size={17} />
            {t("room.publicTimeline")}
          </button>
          <div className="desk-caption">
            {t("room.members")} <span>{nodes.length}</span>
          </div>
          {nodes.map((node) => {
            const active = !gates.length && run.active_nodes?.includes(node.id);
            const attempt = run.attempts[run.attempts.length - 1];
            const evidence =
              node.role === "leader"
                ? run.plan
                : node.role === "reviewer"
                  ? attempt?.review
                  : attempt?.members?.filter((m) => m.node_id === node.id).pop()?.evidence;
            const gate = gates.find((g) => g.node_id === node.id);
            const count = room.events.filter((e) => e.node_id === node.id && e.delivery === "queued").length;
            const instance = nodes.filter((n) => n.agent.tool === node.agent.tool).indexOf(node) + 1;
            return (
              <button
                key={node.id}
                className={clsx("room-member", member === node && !proof && "is-selected")}
                aria-pressed={member === node && !proof}
                onClick={() => choose(node)}
                disabled={busy}
              >
                <MemberIcon node={node} />
                <span className="desk-person">
                  <span>
                    <b>{node.name}</b>
                    {gate ? (
                      <em>{t("room.needsYou")}</em>
                    ) : active ? (
                      <small className="desk-row">
                        <Loader2 size={12} className="animate-spin" />
                        {t("room.activeTasks")}
                      </small>
                    ) : count > 0 ? (
                      <em>
                        {count} · {t("room.delivery.queued")}
                      </em>
                    ) : attempt?.reused?.[node.id] ? (
                      <small>{t("desk.reused", {n:attempt.reused[node.id]})}</small>
                    ) : evidence ? (
                      <small>{t(evidence.success ? "desk.returned" : "desk.callFailed")}</small>
                    ) : live ? (
                      <small>{t("desk.idle")}</small>
                    ) : null}
                  </span>
                  <small title={`${cliLabel(node)} #${instance} · ${node.agent.model || t("models.follow")}`}>
                    {cliLabel(node)} #{instance} · {node.agent.model || t("models.follow")}
                  </small>
                </span>
              </button>
            );
          })}
        </div>
        <div className="desk-cost">
          <b>{t("delivery.attempts", { n: run.current_attempt, max: run.budget.max_attempts })}</b>
          <span>
            {run.estimated_cost_usd == null
              ? t("delivery.unknownCost")
              : `$${run.estimated_cost_usd.toFixed(4)}`}
            {run.budget.max_cost_usd != null && ` / $${run.budget.max_cost_usd}`}
          </span>
          {!run.cost_complete && <small>{t("delivery.partialCost")}</small>}
        </div>
      </aside>
      <section className="room-conversation">
        <header className="room-conversation-head">
          <div className="room-run-title">
            <div>
              {live && gates.length ? (
                <span className="room-status status-wait">
                  <CircleAlert size={13} />
                  {t("room.attention")}
                </span>
              ) : (
                <Status run={run} />
              )}
              <small>{t(`room.${run.interaction ?? "automatic"}`)}</small>
            </div>
            <h2 title={run.objective}>{run.title || run.objective}</h2>
          </div>
          {live && room.can_send && (
            <button
              className="desk-button desk-stop"
              disabled={busy}
              onClick={() => {
                stop.reset();
                setConfirmStop(true);
              }}
            >
              {t("desk.stop")}
            </button>
          )}
          <div className="desk-tabs">
            <button aria-pressed={!proof} onClick={() => setView("feed")}>
              {t("desk.feed")}
            </button>
            <button aria-pressed={proof} onClick={() => setView("evidence")}>
              {t("room.changesAcceptance")}
            </button>
          </div>
        </header>
        {live && room.stopping && (
          <div className="desk-readonly" role="status">
            {t("desk.stopping")}
          </div>
        )}
        {live && confirmStop && (
          <Modal
            open
            title={t("desk.stop")}
            onClose={() => {
              if (!stop.isPending) setConfirmStop(false);
            }}
          >
            <p>{run.title}</p>
            <p className="my-3 text-sm">{t("desk.stopHelp")}</p>
            {stop.error && (
              <div className="room-inline-error" role="alert">
                {String(stop.error)}
              </div>
            )}
            <div className="desk-row justify-end">
              <button disabled={stop.isPending} className="desk-button" onClick={() => setConfirmStop(false)}>
                {t("common.cancel")}
              </button>
              <button
                disabled={stop.isPending}
                className="desk-button desk-stop"
                onClick={() => stop.mutate()}
              >
                {stop.isPending && <Loader2 className="animate-spin" size={14} />}
                {t("desk.stopConfirm")}
              </button>
            </div>
          </Modal>
        )}
        {proof ? (
          <EvidencePanel run={run} unused={unused} />
        ) : (
          <>
            {member && (
              <div className="desk-member-info">
                <strong>{member.name}</strong> · {cliLabel(member)} ·{" "}
                {member.agent.model || t("models.follow")} · {member.directory || "./"}{" "}
                {upstream && ` · ${t("desk.after", { names: upstream })}`}
              </div>
            )}
            <Assignments run={run} room={room} member={member} />
            <Timeline
              key={member?.id ?? ""}
              events={events}
              nodes={nodes}
              member={member}
              run={run}
              room={room}
            />
            {live && !waiting && gates.length > 0 && (
              <button
                className="desk-button desk-gate-switch"
                disabled={busy}
                onClick={() => choose(nodes.find((n) => n.id === gates[0].node_id))}
              >
                <CircleAlert size={15} />
                {t("room.waitingFor", { name: nodes.find((n) => n.id === gates[0].node_id)?.name ?? "" })}
                <ArrowRight size={14} />
              </button>
            )}
            {waiting && live && (
              <section className="room-decision" aria-live="polite">
                <CircleAlert size={17} />
                <div>
                  <b>{t("room.waitingFor", { name: waiting.name })}</b>
                  <p>{question?.question || room.assignments?.[waiting.id]?.task || t("room.readyGate")}</p>
                  {question && (
                    <div className="desk-options">
                      {question.choices.map((choice, i) => (
                        <button
                          key={i}
                          disabled={busy}
                          onClick={() => {
                            const draft = drafts.get(waiting.id) ?? "";
                            choose(waiting);
                            edit(
                              waiting.id,
                              question.choices.includes(draft) || !draft ? choice : `${draft}\n${choice}`,
                            );
                          }}
                        >
                          {choice}
                        </button>
                      ))}
                      <small>{t("desk.choice")}</small>
                    </div>
                  )}
                  <small>
                    {t("desk.gate", { n: gates.length })}{" "}
                    {decision?.remaining_secs != null && t("desk.timeout", { s: decision.remaining_secs })}
                  </small>
                </div>
                {!replying && (
                  <button disabled={busy} onClick={() => choose(waiting)}>
                    {t("desk.reply")}
                  </button>
                )}
                <button type="button" disabled={busy} onClick={() => proceed.mutate(waiting.id)}>
                  {proceed.isPending ? (
                    <Loader2 size={14} className="animate-spin" />
                  ) : (
                    <SkipForward size={14} />
                  )}
                  {t("room.continueWithoutReply")}
                </button>
              </section>
            )}
            {(send.error || proceed.error) && (
              <div className="room-inline-error" role="alert">
                {String(send.error || proceed.error)}
              </div>
            )}
            {live &&
              !room.stopping &&
              (worker && room.can_send ? (
                <form
                  className="room-addressed-composer"
                  onSubmit={(e) => {
                    e.preventDefault();
                    const message = text.trim();
                    if (!message || busy || !room.can_send || text.length > 2000) return;
                    if (retry.current?.node !== recipient || retry.current.message !== message)
                      retry.current = { node: recipient, message, id: crypto.randomUUID() };
                    send.mutate(retry.current);
                  }}
                >
                  <div className="room-address-row">
                    <span>
                      <MessageSquareText size={15} /> {t("room.messageTo")}
                    </span>
                    {member ? (
                      <strong>{member.name}</strong>
                    ) : (
                      <select
                        aria-label={t("room.recipient")}
                        value={recipient}
                        disabled={busy}
                        onChange={(e) => {
                          setTarget(e.target.value);
                          send.reset();
                        }}
                      >
                        {workers.map((n) => (
                          <option key={n.id} value={n.id}>
                            {n.name} · {cliLabel(n)} · {n.agent.model || t("models.follow")} ·{" "}
                            {n.directory || "./"}
                          </option>
                        ))}
                      </select>
                    )}
                  </div>
                  <textarea
                    aria-label={t("room.messageLabel", { name: worker.name })}
                    placeholder={t("room.messagePlaceholder", { name: worker.name })}
                    value={text}
                    maxLength={2000}
                    rows={2}
                    disabled={busy}
                    onChange={(e) => edit(recipient, e.target.value)}
                    onKeyDown={(e) => {
                      if (!e.nativeEvent.isComposing && e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
                        e.preventDefault();
                        e.currentTarget.form?.requestSubmit();
                      }
                    }}
                  />
                  <div className="room-compose-bottom">
                    <small>
                      {t(hint)} {text.length > 1800 && `${text.length} / 2000`}
                    </small>
                    <button
                      className="room-primary"
                      disabled={busy || !text.trim() || text.length > 2000}
                      type="submit"
                    >
                      {send.isPending ? <Loader2 size={15} className="animate-spin" /> : <Send size={14} />}
                      {t(
                        send.isPending
                          ? "room.sending"
                          : replying
                            ? "room.replyContinue"
                            : "room.queueMessage",
                      )}
                    </button>
                  </div>
                </form>
              ) : (
                <div className="desk-readonly">{t(!worker ? "desk.observer" : "room.readOnly")}</div>
              ))}
          </>
        )}
        {!live && (
          <footer className="desk-finish">
            <small>
              {t("room.readOnly")}
              {unused.length > 0 && ` · ${t("desk.unused", { n: unused.length })}`}
            </small>
            <button
              className="room-primary"
              onClick={() =>
                onAgain(
                  unused.map((e) => `${nodes.find((n) => n.id === e.node_id)?.name || e.node_id}: ${e.text}`),
                )
              }
            >
              {t("desk.again")}
              <ArrowRight size={15} />
            </button>
          </footer>
        )}
      </section>
    </div>
  );
}

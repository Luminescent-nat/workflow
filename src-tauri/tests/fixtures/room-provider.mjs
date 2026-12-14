// Loopback Anthropic-compatible provider for the task-room desktop smoke driver.
// Deterministic, zero-cost: never reads credentials, never contacts a real provider.
//
// argv[2] = fixture dir (port / requests.jsonl / prompt-<tag>-<node>.txt / hold-<node> / release-<node>)
// argv[3] = project dir (absolute Write targets for worker tool_use)
//
// Every model request is appended to requests.jsonl so the driver can assert what
// actually reached each node's prompt, in what order, and with what session history.
import http from "node:http";
import { appendFileSync, existsSync, realpathSync, writeFileSync } from "node:fs";
import path from "node:path";

// The real Claude CLI's Write tool rejects 8.3 short paths (e.g. ADMINI~1), so
// resolve both dirs to their native long form before building any file_path —
// same normalization proven in test-fixtures/dispatch-provider.mjs.
const fixtureDir = realpathSync.native(process.argv[2]);
const projectDir = realpathSync.native(process.argv[3]);
const MARKERS = /(USER_MSG|DECISION|FOLLOWUP)_[A-Za-z0-9_]+/g;

const textOf = (content) =>
  typeof content === "string"
    ? content
    : Array.isArray(content)
      ? content.map((c) => (typeof c === "string" ? c : c.type === "text" ? c.text : "")).join("\n")
      : "";

function record(entry) {
  appendFileSync(path.join(fixtureDir, "requests.jsonl"), JSON.stringify(entry) + "\n");
}

async function handle(req, res) {
  const chunks = [];
  for await (const chunk of req) chunks.push(chunk);
  if (req.method !== "POST") { res.writeHead(404).end(); return; }
  const body = JSON.parse(Buffer.concat(chunks));
  if (req.url.includes("count_tokens")) { res.end(JSON.stringify({ input_tokens: 10 })); return; }
  if (!req.url.includes("messages")) { res.writeHead(404).end(); return; }

  const messages = body.messages ?? [];
  const userTexts = messages.filter((m) => m.role === "user").map((m) => textOf(m.content));
  const prompt = userTexts.join("\n");
  const tag = (prompt.match(/RUN_[A-Za-z0-9]+/) || ["untagged"])[0];
  const hasToolResult = messages.some(
    (m) => m.role === "user" && Array.isArray(m.content) && m.content.some((c) => c.type === "tool_result"),
  );
  const priorAssistantText = messages.some(
    (m) => m.role === "assistant" && Array.isArray(m.content) && m.content.some((c) => c.type === "text" && c.text),
  );
  const lastUser = messages.length ? messages[messages.length - 1] : null;
  const lastUserPlain = lastUser && lastUser.role === "user" && typeof lastUser.content === "string";
  // A resumed native session replays full history (including earlier tool_result turns)
  // and appends a new plain-text user turn. The backend's actual continuation labels
  // (delivery/team.rs) are matched exactly; a contextual follow-up carries no worker
  // preamble and is attributed via the prior completion summary it embeds.
  const contLabel = prompt.includes("【任务室续问｜原生会话恢复】")
    || prompt.includes("【上下文后续调用｜非原生会话恢复】");
  const continuation = contLabel
    || (lastUserPlain && priorAssistantText && messages.length > 1);

  let role = /你是只读 Reviewer/.test(prompt)
    ? "reviewer"
    : /你是交付 Worker/.test(prompt)
      ? "worker"
      : /你是只读工程负责人/.test(prompt)
        ? "leader"
        : "other";
  let workerId = role === "worker" ? (prompt.match(/你是交付 Worker ([A-Za-z0-9_-]+)。/) || [])[1] : null;
  if (role === "other" && contLabel) {
    const prior = prompt.match(/WORKER_DONE_([A-Za-z0-9_-]+)/);
    if (prior) { role = "worker"; workerId = prior[1]; }
  }
  const nodeId = role === "worker" ? workerId : role;
  const markers = [...new Set(prompt.match(MARKERS) || [])];

  record({
    at: new Date().toISOString(), tag, role, node: nodeId, continuation,
    model: body.model ?? null, n_messages: messages.length, markers,
    messages, system: textOf(body.system ?? "").slice(0, 400),
  });
  if (role !== "other" && nodeId) {
    appendFileSync(path.join(fixtureDir, `prompt-${tag}-${nodeId}.txt`), prompt + "\n===REQUEST===\n");
  }

  let reply;
  let write = null;
  if (role === "leader") {
    const roster = JSON.parse((prompt.match(/节点：(\[.*?\])\s*\n连线/s) || [])[1] || "[]");
    reply = JSON.stringify(
      roster.filter((n) => n.role === "worker").map((n) => ({
        node_id: n.id, task: "JOB_" + n.id, acceptance: "Deliver " + n.id,
      })),
    );
  } else if (role === "reviewer") {
    reply = "Checked fixture evidence.\nDELIVERY_VERDICT: PASS";
  } else if (role === "worker") {
    if (continuation) {
      reply = `CONTINUATION_ACK:${markers.join(",")}`;
    } else if (hasToolResult) {
      reply = `WORKER_DONE_${workerId}:${markers.join(",")}`;
    } else {
      // Optional hold gate: lets the driver send a message while this call is running.
      const hold = path.join(fixtureDir, `hold-${workerId}`);
      const release = path.join(fixtureDir, `release-${workerId}`);
      if (existsSync(hold)) {
        const deadline = Date.now() + 85_000;
        while (!existsSync(release) && Date.now() < deadline) {
          await new Promise((r) => setTimeout(r, 100));
        }
      }
      const tools = (body.tools ?? []).map((t) => t.function ?? t);
      const writer = tools.find((t) => /^(Write|WriteFile)$/i.test(t.name));
      if (writer) {
        const args = { file_path: path.join(projectDir, workerId, "delivery.txt"), content: "ready:" + markers.join(",") };
        if ("path" in ((writer.input_schema ?? writer.parameters)?.properties ?? {})) {
          args.path = args.file_path; delete args.file_path;
        }
        write = { type: "tool_use", id: "fixture-write", name: writer.name, input: args };
      }
      reply = `WORKER_DONE_${workerId}:${markers.join(",")}`;
    }
  } else {
    reply = "OK";
  }

  const usage = { input_tokens: 10, output_tokens: 5 };
  const block = write ?? { type: "text", text: reply };
  const reason = write ? "tool_use" : "end_turn";
  const message = { id: "msg_fixture", type: "message", role: "assistant", model: body.model, content: [block], stop_reason: reason, stop_sequence: null, usage };
  res.writeHead(200, { "Content-Type": body.stream ? "text/event-stream" : "application/json" });
  if (!body.stream) { res.end(JSON.stringify(message)); return; }
  const event = (type, data) => res.write("event: " + type + "\ndata: " + JSON.stringify({ type, ...data }) + "\n\n");
  event("message_start", { message: { ...message, content: [], stop_reason: null } });
  event("content_block_start", { index: 0, content_block: write ? { ...write, input: {} } : { type: "text", text: "" } });
  event("content_block_delta", { index: 0, delta: write ? { type: "input_json_delta", partial_json: JSON.stringify(write.input) } : { type: "text_delta", text: reply } });
  event("content_block_stop", { index: 0 });
  event("message_delta", { delta: { stop_reason: reason, stop_sequence: null }, usage: { output_tokens: 5 } });
  event("message_stop", {});
  res.end();
}

const server = http.createServer((req, res) => {
  handle(req, res).catch(() => { try { res.writeHead(400).end(); } catch {} });
});
server.listen(0, "127.0.0.1", () => {
  writeFileSync(path.join(fixtureDir, "port"), String(server.address().port));
});

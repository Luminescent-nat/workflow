// 任务室跨层契约回归（docs/task-room-architecture.md / docs/architecture.md §2.1）。
// 只验证前端 IPC 包装与后端约定完全一致：命令名、camelCase 参数、interaction 缺省省略、
// 快照原样透传（can_send / waiting_node / delivery 只能由 Rust 决定）。
import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import {
  ipc,
  type RoomDelivery,
  type RoomEvent,
  type RoomEventKind,
  type RoomSnapshot,
  type TaskInteraction,
  type TeamDesign,
} from "@/ipc";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const design: TeamDesign = {
  nodes: [
    {
      id: "chief", name: "chief", role: "leader", x: 0, y: 0, directory: "",
      agent: { tool: "claude", provider_id: "claude", model: null, instructions: "", input_price_per_million: 0, output_price_per_million: 0 },
      external: null,
    },
    {
      id: "alpha", name: "alpha", role: "worker", x: 0, y: 1, directory: "alpha",
      agent: { tool: "claude", provider_id: "claude", model: null, instructions: "", input_price_per_million: 0, output_price_per_million: 0 },
      external: null,
    },
    {
      id: "audit", name: "audit", role: "reviewer", x: 0, y: 2, directory: "",
      agent: { tool: "claude", provider_id: "claude", model: null, instructions: "", input_price_per_million: 0, output_price_per_million: 0 },
      external: null,
    },
  ],
  edges: [{ from: "chief", to: "alpha" }, { from: "alpha", to: "audit" }],
  verification_command: null,
  budget: { max_tokens: 90_000, max_cost_usd: 0.5, max_attempts: 1, stage_timeout_secs: 90 },
};

const snapshot: RoomSnapshot = {
  events: [
    { seq: 1, node_id: null, kind: "activity", text: "planning", at: "2026-12-12T00:00:00+08:00", delivery: null },
    { seq: 2, node_id: "alpha", kind: "user", text: "补充要求", at: "2026-12-12T00:00:01+08:00", delivery: "queued" },
    { seq: 3, node_id: "alpha", kind: "output", text: "done", at: "2026-12-12T00:00:02+08:00", delivery: null },
    { seq: 4, node_id: "alpha", kind: "decision", text: "继续", at: "2026-12-12T00:00:03+08:00", delivery: "included" },
  ],
  can_send: true,
  waiting_node: "alpha",
};

beforeEach(() => {
  vi.mocked(invoke).mockReset();
  vi.mocked(invoke).mockResolvedValue(snapshot);
});

describe("publishTeamTask interaction 契约", () => {
  it("省略 interaction 时不发送该键（后端缺省 automatic）", async () => {
    await ipc.publishTeamTask("ws-1", "目标", design);
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(invoke).toHaveBeenCalledWith("publish_team_task", {
      workspaceId: "ws-1",
      objective: "目标",
      design,
    });
    const payload = vi.mocked(invoke).mock.calls[0][1] as Record<string, unknown>;
    expect(Object.keys(payload).sort()).toEqual(["design", "objective", "workspaceId"]);
    expect("interaction" in payload).toBe(false);
  });

  it("guided 与 automatic 以第四个位置参数进入同名 IPC 键", async () => {
    await ipc.publishTeamTask("ws-1", "目标", design, "guided");
    expect(invoke).toHaveBeenLastCalledWith("publish_team_task", {
      workspaceId: "ws-1", objective: "目标", design, interaction: "guided",
    });
    await ipc.publishTeamTask("ws-1", "目标", design, "automatic");
    expect(invoke).toHaveBeenLastCalledWith("publish_team_task", {
      workspaceId: "ws-1", objective: "目标", design, interaction: "automatic",
    });
  });
});

describe("任务室 IPC 命令与参数", () => {
  it("task_room 只携带 runId", async () => {
    await ipc.taskRoom("run-1");
    expect(invoke).toHaveBeenCalledWith("task_room", { runId: "run-1" });
  });

  it("send_task_message 携带 runId/nodeId/text/clientId（幂等键）", async () => {
    await ipc.sendTaskMessage("run-1", "alpha", "补充要求", "client-1");
    expect(invoke).toHaveBeenCalledWith("send_task_message", {
      runId: "run-1", nodeId: "alpha", text: "补充要求", clientId: "client-1",
    });
  });

  it("continue_task 携带 runId/nodeId", async () => {
    await ipc.continueTask("run-1", "alpha");
    expect(invoke).toHaveBeenCalledWith("continue_task", { runId: "run-1", nodeId: "alpha" });
  });
});

describe("Room 快照透传与精确字段", () => {
  it("三个入口都原样返回后端快照，不在前端推断能力或状态", async () => {
    vi.mocked(invoke).mockResolvedValue(snapshot);
    expect(await ipc.taskRoom("run-1")).toEqual(snapshot);
    expect(await ipc.sendTaskMessage("run-1", "alpha", "x", "c")).toEqual(snapshot);
    expect(await ipc.continueTask("run-1", "alpha")).toEqual(snapshot);
  });

  it("旧历史空快照保持只读形状", async () => {
    const empty: RoomSnapshot = { events: [], can_send: false, waiting_node: null };
    vi.mocked(invoke).mockResolvedValue(empty);
    const room = await ipc.taskRoom("legacy");
    expect(room).toEqual({ events: [], can_send: false, waiting_node: null });
    expect(room.can_send).toBe(false);
  });

  it("RoomEvent 线上字段精确为 seq/node_id/kind/text/at/delivery", () => {
    const event: RoomEvent = snapshot.events[1];
    expect(Object.keys(event).sort()).toEqual(["at", "delivery", "kind", "node_id", "seq", "text"]);
    const room: RoomSnapshot = snapshot;
    expect(Object.keys(room).sort()).toEqual(["can_send", "events", "waiting_node"]);
  });

  it("枚举取值被类型系统钉死为契约精确值", () => {
    const kinds: RoomEventKind[] = ["activity", "output", "user", "decision"];
    const deliveries: RoomDelivery[] = ["queued", "included", "unused"];
    const interactions: TaskInteraction[] = ["automatic", "guided"];
    expect(kinds).toHaveLength(4);
    expect(deliveries).toHaveLength(3);
    expect(interactions).toHaveLength(2);
    // @ts-expect-error 契约外的事件类型不得存在
    const badKind: RoomEventKind = "thinking";
    // @ts-expect-error 契约外的送达状态不得存在（不得宣称已送达运行中进程）
    const badDelivery: RoomDelivery = "delivered";
    // @ts-expect-error 契约外的交互模式不得存在
    const badInteraction: TaskInteraction = "manual";
    expect([badKind, badDelivery, badInteraction]).toEqual(["thinking", "delivered", "manual"]);
    // @ts-expect-error node_id 必须允许 null（总体动态）
    const nonNull: string = snapshot.events[0].node_id;
    expect(nonNull).toBeNull();
    // @ts-expect-error delivery 必须允许 null（非用户消息）
    const nonNullDelivery: RoomDelivery = snapshot.events[0].delivery;
    expect(nonNullDelivery).toBeNull();
  });
});

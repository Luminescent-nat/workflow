// 任务室 UI 行为回归：摘要只能来自真实 IPC 快照；发送/继续/只读/引导门/送达标签
// 均按后端给出的能力渲染，前端不推断状态（docs/architecture.md §2.1）。
import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeAll, beforeEach, expect, it, vi } from "vitest";
import { I18nProvider } from "@/i18n";
import { ToastProvider } from "@/components/Toast";
import {
  ipc,
  type DeliveryRun,
  type RoomSnapshot,
  type TeamDesign,
} from "@/ipc";
import TaskRoom from "../TaskRoom";

vi.mock("@/ipc", () => ({
  ipc: {
    listWorkspaces: vi.fn(),
    listDeliveryRuns: vi.fn(),
    listProviders: vi.fn(),
    listModelProfiles: vi.fn(),
    modelCatalog: vi.fn(),
    saveModelProfile: vi.fn(),
    teamDesign: vi.fn(),
    teamPreflight: vi.fn(),
    teamDirectories: vi.fn(),
    taskRoom: vi.fn(),
    sendTaskMessage: vi.fn(),
    continueTask: vi.fn(),
    stopTeamTask: vi.fn(),
    publishTeamTask: vi.fn(),
    pickDirectory: vi.fn(),
    upsertWorkspace: vi.fn(),
    launchWorkspace: vi.fn(),
  },
}));

const design: TeamDesign = {
  nodes: [
    {
      id: "chief",
      name: "chief",
      role: "leader",
      x: 0,
      y: 0,
      directory: "",
      external: null,
      agent: {
        tool: "claude",
        provider_id: "claude",
        model: null,
        instructions: "",
        input_price_per_million: 0,
        output_price_per_million: 0,
      },
    },
    {
      id: "alpha",
      name: "alpha",
      role: "worker",
      x: 0,
      y: 1,
      directory: "alpha",
      external: null,
      agent: {
        tool: "claude",
        provider_id: "claude",
        model: null,
        instructions: "",
        input_price_per_million: 0,
        output_price_per_million: 0,
      },
    },
    {
      id: "beta",
      name: "beta",
      role: "worker",
      x: 0,
      y: 2,
      directory: "beta",
      external: null,
      agent: {
        tool: "claude",
        provider_id: "claude",
        model: null,
        instructions: "",
        input_price_per_million: 0,
        output_price_per_million: 0,
      },
    },
    {
      id: "audit",
      name: "audit",
      role: "reviewer",
      x: 0,
      y: 3,
      directory: "",
      external: null,
      agent: {
        tool: "claude",
        provider_id: "claude",
        model: null,
        instructions: "",
        input_price_per_million: 0,
        output_price_per_million: 0,
      },
    },
  ],
  edges: [
    { from: "chief", to: "alpha" },
    { from: "chief", to: "beta" },
    { from: "alpha", to: "audit" },
    { from: "beta", to: "audit" },
  ],
  verification_command: "node verify.cjs",
  budget: {
    max_tokens: 90_000,
    max_cost_usd: 0.5,
    max_attempts: 1,
    stage_timeout_secs: 90,
  },
};

function teamRun(overrides: Partial<DeliveryRun> = {}): DeliveryRun {
  const agent = {
    tool: "claude" as const,
    provider_id: "claude",
    model: null,
    instructions: "",
    input_price_per_million: 0,
    output_price_per_million: 0,
  };
  return {
    id: "run-team-1",
    title: "团队任务",
    objective: "实现导出",
    workspace_id: "atlas",
    workspace_path: "E:/atlas",
    acceptance_criteria: ["测试通过"],
    verification_command: "node verify.cjs",
    leader: agent,
    worker: agent,
    reviewer: agent,
    budget: design.budget,
    status: "working",
    current_attempt: 1,
    created_at: "2026-12-12T00:00:00+08:00",
    updated_at: "2026-12-12T00:00:00+08:00",
    started_at: "2026-12-12T00:00:00+08:00",
    finished_at: null,
    plan: null,
    attempts: [],
    usage: {
      input_tokens: 0,
      output_tokens: 0,
      total_tokens: 0,
      reported: false,
      breakdown_reported: false,
      reported_cost_usd: null,
    },
    estimated_cost_usd: null,
    usage_complete: false,
    cost_complete: false,
    error: null,
    initial_head: null,
    final_head: null,
    initial_diff: "",
    final_diff: "",
    team: design,
    active_nodes: ["alpha"],
    interaction: "guided",
    ...overrides,
  };
}

const ev = (
  seq: number,
  node: string | null,
  kind: RoomSnapshot["events"][number]["kind"],
  text: string,
  delivery: RoomSnapshot["events"][number]["delivery"] = null,
) => ({
  seq,
  node_id: node,
  kind,
  text,
  at: "2026-12-12T00:00:00+08:00",
  delivery,
});

let room: RoomSnapshot;

function show() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <I18nProvider>
        <ToastProvider>
          <MemoryRouter>
            <TaskRoom />
          </MemoryRouter>
        </ToastProvider>
      </I18nProvider>
    </QueryClientProvider>,
  );
}

beforeAll(() => {
  if (typeof globalThis.crypto?.randomUUID !== "function") {
    let n = 0;
    Object.defineProperty(globalThis.crypto, "randomUUID", {
      value: () => `uuid-${++n}`,
      configurable: true,
    });
  }
});

beforeEach(() => {
  vi.clearAllMocks();
  localStorage.clear();
  room = { events: [], can_send: true, waiting_node: null };
  vi.mocked(ipc.listWorkspaces).mockResolvedValue([
    {
      id: "atlas",
      name: "Atlas",
      project_path: "E:/atlas",
      tool: "both",
      model: null,
      provider_id: null,
      claude_provider_id: null,
      codex_provider_id: null,
    },
  ]);
  vi.mocked(ipc.listProviders).mockResolvedValue([]);
  vi.mocked(ipc.listModelProfiles).mockResolvedValue([]);
  vi.mocked(ipc.modelCatalog).mockResolvedValue({
    source: "cli",
    models: [{ id: "small-model", name: "Small model" }],
  });
  vi.mocked(ipc.teamPreflight).mockResolvedValue({
    checks: [],
    commands: [],
    windows_codex_worker: false,
  });
  vi.mocked(ipc.teamDesign).mockResolvedValue(design);
  vi.mocked(ipc.teamDirectories).mockResolvedValue([]);
  vi.mocked(ipc.listDeliveryRuns).mockResolvedValue([teamRun()]);
  vi.mocked(ipc.taskRoom).mockImplementation(async () => room);
  vi.mocked(ipc.sendTaskMessage).mockImplementation(
    async (_r, _n, text, clientId) => {
      room = {
        ...room,
        events: [
          ...room.events,
          ev(room.events.length + 1, _n, "user", text, "queued"),
        ],
      };
      void clientId;
      return room;
    },
  );
  vi.mocked(ipc.continueTask).mockImplementation(async () => {
    room = { ...room, waiting_node: null };
    return room;
  });
  vi.mocked(ipc.publishTeamTask).mockImplementation(
    async (_w, _o, _d, interaction) =>
      teamRun({ id: "run-new", interaction: interaction ?? "automatic" }),
  );
});

async function startTask() {
  const button = screen.getByRole("button", { name: "开始任务" });
  await waitFor(() => expect(button).toBeEnabled());
  fireEvent.click(button);
}

it("预检中或配置不完整时禁止发布，修复后建议命令只填入，仍须手动开始", async () => {
  let finish!: (value: Awaited<ReturnType<typeof ipc.teamPreflight>>) => void;
  vi.mocked(ipc.teamPreflight)
    .mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finish = resolve;
        }),
    )
    .mockResolvedValueOnce({
      checks: [],
      commands: ["npm test"],
      windows_codex_worker: false,
    });
  show();
  fireEvent.click(await screen.findByRole("button", { name: "新建任务" }));
  fireEvent.change(screen.getByLabelText("团队需要交付什么？"), {
    target: { value: "验证配置" },
  });
  const button = screen.getByRole("button", { name: "开始任务" });
  expect(button).toBeDisabled();
  finish({
    checks: [{ node_id: "alpha", issue: "profile" }],
    commands: [],
    windows_codex_worker: false,
  });
  expect(await screen.findByText("请修正 1 个成员配置")).toBeInTheDocument();
  expect(button).toBeDisabled();
  fireEvent.click(screen.getByRole("button", { name: "重新检查" }));
  fireEvent.click(await screen.findByRole("button", { name: "npm test" }));
  expect(screen.getByLabelText(/确定性验证命令/)).toHaveValue("npm test");
  fireEvent.click(
    screen.getByRole("button", { name: /确定性验证命令.*npm test/ }),
  );
  expect(screen.getByLabelText(/确定性验证命令/)).toHaveFocus();
  expect(ipc.publishTeamTask).not.toHaveBeenCalled();
  await startTask();
  await waitFor(() =>
    expect(ipc.publishTeamTask).toHaveBeenCalledWith(
      "atlas",
      "验证配置",
      { ...design, verification_command: "npm test" },
      "decisions",
    ),
  );
});

it("发布时把所选交互模式作为第四参数传给后端，工作台默认关键决策", async () => {
  show();
  fireEvent.click(await screen.findByRole("button", { name: "新建任务" }));
  const dialog = within(screen.getByRole("dialog"));
  fireEvent.change(dialog.getByLabelText("团队需要交付什么？"), {
    target: { value: "实现导出功能" },
  });
  expect(dialog.getByRole("radio", { name: /关键决策/ })).toBeChecked();
  fireEvent.click(dialog.getByRole("radio", { name: /引导/ }));
  await startTask();
  await waitFor(() =>
    expect(ipc.publishTeamTask).toHaveBeenCalledWith(
      "atlas",
      "实现导出功能",
      design,
      "guided",
    ),
  );
});

it("终态旧快照先显示验收，无输入框，切换到协作不伪造事件", async () => {
  vi.mocked(ipc.listDeliveryRuns).mockResolvedValue([
    teamRun({ status: "passed", active_nodes: [] }),
  ]);
  room = { events: [], can_send: false, waiting_node: null };
  show();
  expect(await screen.findByText("此任务为只读")).toBeInTheDocument();
  expect(screen.getByText("独立审核")).toBeInTheDocument();
  expect(screen.queryByRole("textbox")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "协作" }));
  expect(screen.queryByRole("textbox")).toBeNull();
  expect(screen.getByText(/没有记录到会话事件/)).toBeInTheDocument();
});

it("引导门展示等待节点，显式继续只调用后端 continue_task", async () => {
  room = {
    events: [ev(1, "alpha", "decision", "等待人工确认")],
    can_send: true,
    waiting_node: "alpha",
  };
  show();
  expect(await screen.findByText("alpha 正在等待你的决定")).toBeInTheDocument();
  expect(
    screen.getByText("回复只解除此成员的开工等待，不代表已执行。"),
  ).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: /不回复，直接继续/ }));
  await waitFor(() =>
    expect(ipc.continueTask).toHaveBeenCalledWith("run-team-1", "alpha"),
  );
  await waitFor(() =>
    expect(screen.queryByText("alpha 正在等待你的决定")).toBeNull(),
  );
});

it("发送使用后端快照更新，逐条轮换 clientId 且清空输入", async () => {
  room = { events: [], can_send: true, waiting_node: null };
  show();
  const composer = await screen.findByLabelText(/发送给/);
  fireEvent.change(composer, { target: { value: "补充要求一" } });
  fireEvent.click(screen.getByRole("button", { name: /发送消息/ }));
  await waitFor(() => expect(ipc.sendTaskMessage).toHaveBeenCalledTimes(1));
  const first = vi.mocked(ipc.sendTaskMessage).mock.calls[0];
  expect(first[0]).toBe("run-team-1");
  expect(first[1]).toBe("alpha");
  expect(first[2]).toBe("补充要求一");
  expect(first[3]).toBeTruthy();
  await waitFor(() => expect(composer).toHaveValue(""));
  expect(await screen.findByText("补充要求一")).toBeInTheDocument();
  fireEvent.change(composer, { target: { value: "补充要求二" } });
  fireEvent.click(screen.getByRole("button", { name: /发送消息/ }));
  await waitFor(() => expect(ipc.sendTaskMessage).toHaveBeenCalledTimes(2));
  const second = vi.mocked(ipc.sendTaskMessage).mock.calls[1];
  expect(second[3]).toBeTruthy();
  expect(second[3]).not.toBe(first[3]);
});

it("送达状态按后端标签如实渲染，成员过滤只影响展示", async () => {
  room = {
    events: [
      ev(1, "alpha", "user", "M_A", "queued"),
      ev(2, "beta", "user", "M_B", "included"),
      ev(3, "alpha", "user", "M_C", "unused"),
      ev(4, "alpha", "output", "OUT_A"),
    ],
    can_send: true,
    waiting_node: null,
  };
  show();
  expect(await screen.findByText("已排队")).toBeInTheDocument();
  expect(screen.getByText("已加入 Prompt")).toBeInTheDocument();
  expect(screen.getByText("未消费")).toBeInTheDocument();
  expect(screen.getByText(/不打断当前进程/)).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: /^beta/ }));
  expect(screen.queryByText("M_A")).toBeNull();
  expect(screen.getByText("M_B")).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: /全部动态/ }));
  expect(screen.getByText("M_A")).toBeInTheDocument();
  expect(screen.getByText("OUT_A")).toBeInTheDocument();
});

it("切换接收成员不清空各自草稿", async () => {
  room = { events: [], can_send: true, waiting_node: null };
  show();
  const composer = await screen.findByLabelText(/发送给/);
  fireEvent.change(composer, { target: { value: "给 alpha 的草稿" } });
  fireEvent.change(screen.getByLabelText("接收成员"), {
    target: { value: "beta" },
  });
  expect(composer).toHaveValue("");
  fireEvent.change(composer, { target: { value: "给 beta 的草稿" } });
  fireEvent.change(screen.getByLabelText("接收成员"), {
    target: { value: "alpha" },
  });
  expect(composer).toHaveValue("给 alpha 的草稿");
});

it("发布前只改审核人的连接与模型，切换选择器保留草稿且不改项目默认团队", async () => {
  show();
  fireEvent.click(await screen.findByRole("button", { name: "新建任务" }));
  fireEvent.change(screen.getByLabelText("团队需要交付什么？"), {
    target: { value: "测试本次分配" },
  });
  const connection = screen.getByLabelText("audit · CLI 与供应商");
  fireEvent.change(connection, {
    target: { value: JSON.stringify(["kimi", "@local"]) },
  });
  fireEvent.click(screen.getByRole("button", { name: "为audit选择模型" }));
  fireEvent.click(await screen.findByRole("button", { name: /Small model/ }));
  fireEvent.click(screen.getByRole("button", { name: "分配给角色" }));
  expect(await screen.findByLabelText("团队需要交付什么？")).toHaveValue(
    "测试本次分配",
  );
  await startTask();
  await waitFor(() => expect(ipc.publishTeamTask).toHaveBeenCalledTimes(1));
  const sent = vi.mocked(ipc.publishTeamTask).mock.calls[0][2];
  expect(sent.nodes[3].agent).toMatchObject({
    tool: "kimi",
    model: "small-model",
    provider_id: "@local",
  });
  expect(design.nodes[3].agent.tool).toBe("claude");
  expect(sent.nodes.slice(0, 3)).toEqual(design.nodes.slice(0, 3));
  expect(sent.edges).toEqual(design.edges);
});

it("成员视图只允许给该执行者发消息，查看负责人和审核不会误投", async () => {
  show();
  for (const name of [/^chief/, /^audit/]) {
    fireEvent.click(await screen.findByRole("button", { name }));
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(screen.queryByLabelText("接收成员")).toBeNull();
  }
  fireEvent.click(screen.getByRole("button", { name: /^beta/ }));
  expect(screen.queryByLabelText("接收成员")).toBeNull();
  fireEvent.change(screen.getByRole("textbox"), {
    target: { value: "仅给 beta" },
  });
  fireEvent.click(screen.getByRole("button", { name: "发送消息" }));
  await waitFor(() =>
    expect(ipc.sendTaskMessage).toHaveBeenCalledWith(
      "run-team-1",
      "beta",
      "仅给 beta",
      expect.any(String),
    ),
  );
});

it("并行引导按当前成员回复；选项只填草稿，不替用户发送或释放其他人", async () => {
  room = {
    events: [],
    can_send: true,
    waiting_node: "alpha",
    gates: [
      { node_id: "alpha", remaining_secs: 205 },
      { node_id: "beta", remaining_secs: 205 },
    ],
    assignments: {
      beta: {
        node_id: "beta",
        task: "接口",
        acceptance: "验证权限",
        clarification: {
          question: "导出范围？",
          choices: ["当前页", "全部筛选结果"],
        },
      },
    },
  };
  show();
  fireEvent.click(await screen.findByRole("button", { name: /^beta/ }));
  expect(screen.getByText("beta 正在等待你的决定")).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "当前页" }));
  expect(screen.getByRole("textbox")).toHaveValue("当前页");
  expect(ipc.sendTaskMessage).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "回复并继续" }));
  await waitFor(() =>
    expect(ipc.sendTaskMessage).toHaveBeenCalledWith(
      "run-team-1",
      "beta",
      "当前页",
      expect.any(String),
    ),
  );
  expect(ipc.continueTask).not.toHaveBeenCalled();
});

it("只呈现最后一轮的验证与审核，延续未消费消息不会自动启动", async () => {
  const previous = {
    number: 1,
    worker: null,
    verification: null,
    feedback: null,
    passed: false,
    review: { final_text: "上一轮审核意见" },
  };
  const failed = teamRun({
    status: "failed",
    active_nodes: [],
    attempts: [
      previous,
      { ...previous, number: 2, review: null },
    ] as DeliveryRun["attempts"],
  });
  vi.mocked(ipc.listDeliveryRuns).mockResolvedValue([failed]);
  room = {
    events: [ev(1, "beta", "user", "导出所有记录", "unused")],
    can_send: false,
    waiting_node: null,
  };
  show();
  expect(await screen.findByText(/尚未记录 Reviewer/)).toBeInTheDocument();
  expect(screen.queryByText("上一轮审核意见")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "基于此结果新建任务" }));
  expect(screen.getByLabelText("团队需要交付什么？")).toHaveValue(
    "实现导出\n\nbeta: 导出所有记录",
  );
  expect(ipc.publishTeamTask).not.toHaveBeenCalled();
});

it("停止必须二次确认，收到后端停止回执后不再显示发送框", async () => {
  vi.mocked(ipc.stopTeamTask).mockResolvedValue({
    events: [],
    can_send: false,
    waiting_node: null,
    stopping: true,
  });
  show();
  fireEvent.click(await screen.findByRole("button", { name: "停止任务" }));
  expect(ipc.stopTeamTask).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "取消" }));
  expect(ipc.stopTeamTask).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "停止任务" }));
  fireEvent.click(screen.getByRole("button", { name: "确认停止" }));
  expect(await screen.findByText(/正在停止/)).toBeInTheDocument();
  expect(ipc.stopTeamTask).toHaveBeenCalledWith("run-team-1");
  expect(screen.queryByRole("textbox")).toBeNull();
});

it("未配置团队时可选单执行者方案，无需为其他两个 CLI 配置凭证", async () => {
  vi.mocked(ipc.teamDesign).mockResolvedValue(null);
  show();
  fireEvent.click(await screen.findByRole("button", { name: "新建任务" }));
  fireEvent.click(screen.getByRole("button", { name: /精简/ }));
  fireEvent.change(screen.getByLabelText("团队需要交付什么？"), {
    target: { value: "只用一种 CLI" },
  });
  await startTask();
  await waitFor(() => expect(ipc.publishTeamTask).toHaveBeenCalledTimes(1));
  const team = vi.mocked(ipc.publishTeamTask).mock.calls[0][2];
  expect(team.nodes.map((n) => n.role)).toEqual([
    "leader",
    "worker",
    "reviewer",
  ]);
  expect(
    team.nodes.every((n) => n.agent.tool === "claude" && n.directory === ""),
  ).toBe(true);
  expect(team.edges).toEqual([
    { from: "chief", to: "implement" },
    { from: "implement", to: "audit" },
  ]);
});

it("首次发布默认让文档成员接收前后端的交接，沿用工程目录建议", async () => {
  vi.mocked(ipc.teamDesign).mockResolvedValue(null);
  vi.mocked(ipc.teamDirectories).mockResolvedValue(["web", "api", "docs"]);
  show();
  fireEvent.click(await screen.findByRole("button", { name: "新建任务" }));
  fireEvent.change(screen.getByLabelText("团队需要交付什么？"), {
    target: { value: "实现导出并更新文档" },
  });
  await startTask();
  await waitFor(() => expect(ipc.publishTeamTask).toHaveBeenCalledTimes(1));
  const team = vi.mocked(ipc.publishTeamTask).mock.calls[0][2];
  expect(team.nodes.map((n) => n.directory)).toEqual([
    "",
    "web",
    "api",
    "docs",
    "",
  ]);
  expect(team.edges.filter((e) => e.to === "docs").map((e) => e.from)).toEqual([
    "frontend",
    "backend",
  ]);
  expect(team.edges).toContainEqual({ from: "docs", to: "audit" });
});

import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import Delivery, { hasActiveRun } from "@/pages/Delivery";
import { I18nProvider } from "@/i18n";
import { ToastProvider } from "@/components/Toast";
import { ipc, type DeliveryRun, type StageEvidence, type Tool } from "@/ipc";

vi.mock("@/ipc", () => ({
  ipc: {
    listDeliveryRuns: vi.fn(),
    listWorkspaces: vi.fn(),
    listProviders: vi.fn(),
    startDelivery: vi.fn(),
    startDeliveryBatch: vi.fn(),
    deleteDelivery: vi.fn(),
    exportDelivery: vi.fn(),
    pickDirectory: vi.fn(),
  },
}));

function renderDelivery() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <I18nProvider>
        <ToastProvider>
          <MemoryRouter><Delivery /></MemoryRouter>
        </ToastProvider>
      </I18nProvider>
    </QueryClientProvider>,
  );
}

function incompleteRun(): DeliveryRun {
  const baseAgent = {
    provider_id: "provider", model: "model", instructions: "",
    input_price_per_million: 0, output_price_per_million: 0,
  };
  return {
    id: "run-1", title: "修复分页", objective: "修复边界条件", workspace_id: "ws",
    workspace_path: "E:/project", acceptance_criteria: ["测试通过"], verification_command: "npm test",
    leader: { ...baseAgent, tool: "claude" }, worker: { ...baseAgent, tool: "codex" }, reviewer: { ...baseAgent, tool: "kimi" },
    budget: { max_tokens: 1000, max_cost_usd: 1, max_attempts: 2, stage_timeout_secs: 60 },
    status: "failed", current_attempt: 1, created_at: "2026-01-01T00:00:00+08:00", updated_at: "2026-01-01T00:00:00+08:00",
    started_at: null, finished_at: null, plan: null, attempts: [],
    usage: { input_tokens: 0, output_tokens: 0, total_tokens: 0, reported: false, breakdown_reported: false, reported_cost_usd: null },
    estimated_cost_usd: null, usage_complete: false, cost_complete: false, error: "Reviewer 未通过",
    initial_head: null, final_head: null, initial_diff: "", final_diff: "",
  };
}

function stageEvidence(kind: StageEvidence["kind"], text: string): StageEvidence {
  return {
    id: `stage-${kind}`, kind, attempt: kind === "leader" ? null : 1, tool: "claude", model: "m",
    started_at: "2026-01-01T00:00:00+08:00", finished_at: "2026-01-01T00:01:00+08:00",
    duration_ms: 60000, success: true, timed_out: false, exit_code: 0,
    prompt: "PROMPT-CONTENT", stdout: "STDOUT-CONTENT", stderr: "", final_text: text,
    usage: { input_tokens: 10, output_tokens: 5, total_tokens: 15, reported: true, breakdown_reported: true, reported_cost_usd: 0.01 },
    estimated_cost_usd: 0.01,
  };
}

function runWithEvidence(): DeliveryRun {
  return {
    ...incompleteRun(),
    plan: stageEvidence("leader", "PLAN-TEXT"),
    attempts: [{ number: 1, worker: stageEvidence("worker", "WORKER-TEXT"), verification: null, review: null, passed: false, feedback: "需要返工" }],
  };
}

describe("Delivery", () => {
  beforeEach(() => {
    vi.mocked(ipc.listDeliveryRuns).mockResolvedValue([]);
    vi.mocked(ipc.listWorkspaces).mockResolvedValue([]);
    vi.mocked(ipc.listProviders).mockResolvedValue([]);
  });

  it("空历史可打开创建表单，缺少配置时禁止启动", async () => {
    renderDelivery();
    expect(await screen.findByText("创建第一个可验证的交付")).toBeInTheDocument();
    fireEvent.click(screen.getAllByRole("button", { name: "新建交付" })[0]);
    expect(await screen.findByRole("dialog")).toBeInTheDocument();
    expect(screen.getByText("开始之前至少创建一个工作区。")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "开始交付" })).toBeDisabled();
  });

  it("明确展示 CLI 用量不完整，不显示为零成本已确认", async () => {
    vi.mocked(ipc.listDeliveryRuns).mockResolvedValue([incompleteRun()]);
    renderDelivery();
    expect((await screen.findAllByText("修复分页")).length).toBeGreaterThan(0);
    expect(screen.getByText("部分 CLI 未上报用量")).toBeInTheDocument();
    expect(screen.getByText(/缺失用量不计为实际零成本/)).toBeInTheDocument();
    expect(screen.getByText("Reviewer 未通过")).toBeInTheDocument();
  });

  it("只有活跃运行才轮询，终态停止刷新", () => {
    expect(hasActiveRun([{ ...incompleteRun(), status: "working" }])).toBe(true);
    expect(hasActiveRun([{ ...incompleteRun(), status: "queued" }])).toBe(true);
    expect(hasActiveRun([incompleteRun()])).toBe(false);
    expect(hasActiveRun([])).toBe(false);
  });

  it("切换子项目保留目标、模型和预算，以一次调用派发三个独立工作区", async () => {
    vi.mocked(ipc.listWorkspaces).mockResolvedValue(["ui", "api", "docs"].map((id) => ({
      id, name: id, project_path: `E:/${id}`, tool: "both", model: null,
      provider_id: null, claude_provider_id: null, codex_provider_id: null,
    })));
    vi.mocked(ipc.listProviders).mockImplementation(async (tool: Tool) => tool === "codex" ? [] : [{
      id: tool, name: tool, tool, base_url: "", key: "", model: "default", active: false, wire_api: null,
    }]);
    vi.mocked(ipc.startDeliveryBatch).mockResolvedValue([incompleteRun()]);
    renderDelivery();
    fireEvent.click((await screen.findAllByRole("button", { name: "新建交付" }))[0]);
    const dialog = within(screen.getByRole("dialog"));
    const fillJob = (name: string, model: string, cost: string, kimi = false) => {
      fireEvent.change(dialog.getByLabelText("交付标题"), { target: { value: name } });
      fireEvent.change(dialog.getByPlaceholderText(/说明要解决的问题/), { target: { value: name + " 目标" } });
      fireEvent.change(dialog.getByPlaceholderText(/每行一条/), { target: { value: "  测试通过  \n\n" } });
      const section = within(dialog.getByRole("heading", { name: "Worker" }).closest("section")!);
      if (kimi) fireEvent.change(section.getByLabelText("CLI"), { target: { value: "kimi" } });
      fireEvent.change(section.getByLabelText("模型"), { target: { value: model } });
      fireEvent.change(dialog.getByLabelText("费用上限（USD）"), { target: { value: cost } });
    };
    fillJob("界面", "model-ui", "1");
    fireEvent.click(dialog.getByRole("button", { name: "添加子项目" }));
    fillJob("服务", "model-api", "2");
    fireEvent.click(dialog.getByRole("button", { name: "添加子项目" }));
    fillJob("文档", "model-docs", "0.25", true);
    fireEvent.click(dialog.getByRole("button", { name: "界面" }));
    expect(dialog.getByLabelText("交付标题")).toHaveValue("界面");
    fireEvent.click(dialog.getByRole("button", { name: "并行派发 3 个子项目" }));
    await waitFor(() => expect(ipc.startDeliveryBatch).toHaveBeenCalledTimes(1));
    expect(vi.mocked(ipc.startDeliveryBatch).mock.calls[0][0].map((job) => [
      job.workspace_id, job.worker.tool, job.worker.model, job.budget.max_cost_usd, job.acceptance_criteria,
    ])).toEqual([
      ["ui", "claude", "model-ui", 1, ["测试通过"]],
      ["api", "claude", "model-api", 2, ["测试通过"]],
      ["docs", "kimi", "model-docs", 0.25, ["测试通过"]],
    ]);
    expect(ipc.startDelivery).not.toHaveBeenCalled();
  });

  it("非终态运行的删除按钮不可用", async () => {
    vi.mocked(ipc.listDeliveryRuns).mockResolvedValue([{ ...incompleteRun(), status: "working" }]);
    renderDelivery();
    const del = await screen.findByRole("button", { name: "确认删除" });
    expect(del).toBeDisabled();
  });

  it("原始证据默认折叠，可展开查看 Prompt", async () => {
    vi.mocked(ipc.listDeliveryRuns).mockResolvedValue([runWithEvidence()]);
    renderDelivery();
    fireEvent.click(await screen.findByRole("button", { name: /阶段证据/ }));
    expect(screen.getByText("PLAN-TEXT")).toBeInTheDocument();
    expect(screen.getAllByText("PROMPT-CONTENT")[0]).not.toBeVisible();
    fireEvent.click(screen.getAllByText("查看原始 Prompt / stdout / stderr")[0]);
    expect(screen.getAllByText("PROMPT-CONTENT")[0]).toBeVisible();
  });
});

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
import { ipc, type TeamDesign } from "@/ipc";
import Studio from "../Studio";

vi.mock("@/ipc", () => ({
  ipc: {
    listWorkspaces: vi.fn(),
    listProviders: vi.fn(),
    listDeliveryRuns: vi.fn(),
    teamDesign: vi.fn(),
    teamDirectories: vi.fn(),
    saveTeamDesign: vi.fn(),
    publishTeamTask: vi.fn(),
    modelCatalog: vi.fn(),
    listModelProfiles: vi.fn(),
    saveModelProfile: vi.fn(),
  },
}));
beforeAll(() =>
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  ),
);
beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(ipc.listModelProfiles).mockResolvedValue([]);
  vi.mocked(ipc.modelCatalog).mockImplementation(async (tool) => ({
    source: "cli",
    models: [{ id: "shared-id", name: tool + " choice" }],
  }));
  vi.mocked(ipc.saveModelProfile).mockResolvedValue();
  vi.mocked(ipc.listWorkspaces).mockResolvedValue([
    {
      id: "atlas",
      name: "Atlas",
      project_path: "E:/atlas",
      tool: "both",
      model: null,
      provider_id: null,
      codex_provider_id: null,
      claude_provider_id: null,
    },
  ]);
  vi.mocked(ipc.listProviders).mockImplementation(async (tool) => [
    {
      id: tool,
      name: tool,
      tool,
      base_url: "",
      key: "",
      model: "default",
      wire_api: null,
      active: true,
    },
  ]);
  vi.mocked(ipc.listDeliveryRuns).mockResolvedValue([]);
  vi.mocked(ipc.teamDesign).mockResolvedValue(null);
  vi.mocked(ipc.teamDirectories).mockResolvedValue([
    "frontend",
    "backend",
    "docs",
  ]);
  vi.mocked(ipc.saveTeamDesign).mockResolvedValue();
});

it("assigns the selected connection and its own rates to one role only", async () => {
  vi.mocked(ipc.listModelProfiles).mockResolvedValue([
    {
      tool: "kimi",
      provider_id: "@local",
      model: "shared-id",
      display_name: "kimi choice",
      skills: "wikis",
      input_price_per_million: 1,
      output_price_per_million: 2,
    },
    {
      tool: "claude",
      provider_id: "@local",
      model: "shared-id",
      display_name: "claude choice",
      skills: "frontend",
      input_price_per_million: 5,
      output_price_per_million: 9,
    },
  ]);
  show();
  fireEvent.click(
    await screen.findByRole("button", { name: "为交付审核选择模型" }),
  );
  const modal = within(screen.getByRole("dialog"));
  fireEvent.change(modal.getByLabelText("CLI 与供应商"), {
    target: { value: "all" },
  });
  fireEvent.change(
    modal.getByRole("textbox", { name: "搜索模型、供应商或擅长任务" }),
    { target: { value: "wikis" } },
  );
  fireEvent.click(await modal.findByRole("button", { name: /kimi choice/ }));
  expect(modal.getByLabelText("输入单价")).toHaveValue(1);
  fireEvent.change(modal.getByLabelText("输出单价"), {
    target: { value: "3.5" },
  });
  fireEvent.click(modal.getByRole("button", { name: "分配给角色" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(ipc.saveModelProfile).toHaveBeenCalledWith(
    expect.objectContaining({
      tool: "kimi",
      provider_id: "@local",
      model: "shared-id",
      skills: "wikis",
      output_price_per_million: 3.5,
    }),
  );
  fireEvent.click(screen.getByRole("button", { name: /保存团队/ }));
  await waitFor(() => expect(ipc.saveTeamDesign).toHaveBeenCalled());
  const design = vi.mocked(ipc.saveTeamDesign).mock.calls[0][1];
  expect(design.nodes[4].agent).toMatchObject({
    tool: "kimi",
    provider_id: "@local",
    model: "shared-id",
    input_price_per_million: 1,
    output_price_per_million: 3.5,
  });
  expect(design.nodes[0].agent).toMatchObject({
    tool: "claude",
    model: "default",
    input_price_per_million: 0,
  });
});

it("keeps manual selection usable when a provider has no catalog", async () => {
  vi.mocked(ipc.modelCatalog).mockRejectedValue(new Error("HTTP 404"));
  show();
  fireEvent.click(
    await screen.findByRole("button", { name: "为前端工程师选择模型" }),
  );
  const modal = within(screen.getByRole("dialog"));
  expect(await modal.findByText(/目录暂不可用/)).toBeInTheDocument();
  fireEvent.click(modal.getByRole("button", { name: "手动添加" }));
  fireEvent.change(modal.getByLabelText("模型 ID 或别名"), {
    target: { value: "manual-model" },
  });
  fireEvent.click(modal.getByRole("button", { name: "分配给角色" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(ipc.saveModelProfile).toHaveBeenCalledWith(
    expect.objectContaining({
      model: "manual-model",
      input_price_per_million: null,
      output_price_per_million: null,
    }),
  );
  expect(
    screen.getByRole("button", { name: "manual-model" }),
  ).toBeInTheDocument();
});

it("saves a candidate’s prices without assigning it and sorts unknown prices last", async () => {
  vi.mocked(ipc.modelCatalog).mockResolvedValue({
    source: "provider",
    models: [
      { id: "fast", name: "Fast" },
      { id: "pro", name: "Pro" },
      { id: "new", name: "New" },
    ],
  });
  vi.mocked(ipc.listModelProfiles).mockResolvedValue([
    {
      tool: "claude",
      provider_id: "claude",
      model: "pro",
      skills: "",
      input_price_per_million: 5,
      output_price_per_million: 10,
    },
    {
      tool: "claude",
      provider_id: "claude",
      model: "fast",
      skills: "",
      input_price_per_million: 1,
      output_price_per_million: 2,
    },
  ]);
  show();
  fireEvent.click(
    await screen.findByRole("button", { name: "为前端工程师选择模型" }),
  );
  const modal = within(screen.getByRole("dialog"));
  const candidates = within(modal.getByLabelText("候选模型"));
  await candidates.findByRole("button", { name: /Fast/ });
  fireEvent.change(modal.getByLabelText("排序"), {
    target: { value: "output" },
  });
  const sorted = candidates.getAllByRole("button").map((b) => b.textContent);
  expect(sorted.findIndex((s) => s?.includes("Fast"))).toBeLessThan(
    sorted.findIndex((s) => s?.includes("Pro")),
  );
  expect(sorted.findIndex((s) => s?.includes("Pro"))).toBeLessThan(
    sorted.findIndex((s) => s?.includes("New")),
  );
  fireEvent.click(candidates.getByRole("button", { name: /New/ }));
  fireEvent.change(modal.getByLabelText("输入单价"), {
    target: { value: "0.3" },
  });
  fireEvent.click(modal.getByRole("button", { name: "保存资料" }));
  expect(await modal.findByText("模型资料已保存")).toBeInTheDocument();
  expect(ipc.saveModelProfile).toHaveBeenCalledWith(
    expect.objectContaining({
      model: "new",
      input_price_per_million: 0.3,
      output_price_per_million: null,
    }),
  );
  fireEvent.click(modal.getByRole("button", { name: "关闭" }));
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  expect(ipc.saveTeamDesign).not.toHaveBeenCalled();
  expect(
    screen.getAllByRole("button", { name: "default" }),
  ).toHaveLength(5);
});
function show() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <I18nProvider>
        <ToastProvider>
          <MemoryRouter>
            <Studio />
          </MemoryRouter>
        </ToastProvider>
      </I18nProvider>
    </QueryClientProvider>,
  );
}
it("publishes one brief with the edited team, preserves it if the backend rejects the run", async () => {
  vi.mocked(ipc.publishTeamTask).mockRejectedValue(new Error("missing engine"));
  show();
  fireEvent.click(await screen.findByText("交付审核"));
  const inspector = within(screen.getByRole("complementary"));
  fireEvent.change(inspector.getByLabelText("模型", { exact: true }), {
    target: { value: "review-override" },
  });
  fireEvent.click(inspector.getByRole("button", { name: "完成" }));
  const task = screen.getByRole("textbox", { name: "工程任务" });
  fireEvent.change(task, { target: { value: "添加导出功能并通过测试" } });
  fireEvent.click(screen.getByRole("button", { name: "发布任务" }));
  await waitFor(() => expect(ipc.publishTeamTask).toHaveBeenCalledTimes(1));
  const [id, objective, design] = vi.mocked(ipc.publishTeamTask).mock.calls[0];
  expect(id).toBe("atlas");
  expect(objective).toBe("添加导出功能并通过测试");
  expect(design.nodes.map((n) => [n.id, n.agent.tool, n.directory])).toEqual([
    ["chief", "claude", ""],
    ["frontend", "claude", "frontend"],
    ["backend", "codex", "backend"],
    ["docs", "kimi", "docs"],
    ["audit", "claude", ""],
  ]);
  expect(design.nodes[4].agent.model).toBe("review-override");
  expect(screen.getByRole("alert")).toHaveTextContent("missing engine");
  expect(task).toHaveValue(objective);
});
it("duplicates an engineer as an independent instance and preserves its incoming and outgoing connections", async () => {
  show();
  fireEvent.click(await screen.findByText("前端工程师"));
  fireEvent.click(screen.getByRole("button", { name: "复制节点" }));
  const inspector = within(screen.getByRole("complementary"));
  fireEvent.change(inspector.getByLabelText("模型", { exact: true }), {
    target: { value: "another-model" },
  });
  fireEvent.click(inspector.getByRole("button", { name: "完成" }));
  fireEvent.click(screen.getByRole("button", { name: /保存团队/ }));
  await waitFor(() => expect(ipc.saveTeamDesign).toHaveBeenCalled());
  const d: TeamDesign = vi.mocked(ipc.saveTeamDesign).mock.calls[0][1];
  const clone = d.nodes[5];
  expect(clone.id).not.toBe("frontend");
  expect(clone.agent.model).toBe("another-model");
  expect(d.nodes[1].agent.model).toBe("default");
  expect(d.edges).toContainEqual({ from: "chief", to: clone.id });
  const downstream = (id: string) => d.edges.filter((e) => e.from === id).map((e) => e.to);
  expect(downstream("frontend")).toEqual(["docs"]);
  expect(downstream(clone.id)).toEqual(downstream("frontend"));
});

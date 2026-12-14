import { render, screen } from "@testing-library/react";
import { beforeAll, describe, expect, it, vi } from "vitest";
import { GraphCanvas } from "@/components/GraphCanvas";
import { I18nProvider } from "@/i18n";
import type { DeliveryGraph } from "@/ipc";

// React Flow 依赖浏览器测量 API，jsdom 环境需 mock ResizeObserver。
beforeAll(() => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
});

const graph: DeliveryGraph = {
  entry: "leader",
  nodes: [
    { id: "leader", kind: "agent", role: "leader", agent: null, command: null, terminal: null, x: 0, y: 0 },
    { id: "worker", kind: "agent", role: "worker", agent: null, command: null, terminal: null, x: 220, y: 0 },
    { id: "end_passed", kind: "end", role: null, agent: null, command: null, terminal: "passed", x: 440, y: 0 },
  ],
  edges: [
    { from: "leader", to: "worker", on: "success" },
    { from: "worker", to: "end_passed", on: "verdict_pass" },
  ],
};

describe("GraphCanvas", () => {
  it("渲染交付节点标签", () => {
    const { container } = render(
      <I18nProvider>
        <GraphCanvas graph={graph} activeNodeId="worker" />
      </I18nProvider>,
    );
    // React Flow 节点挂载到 .react-flow__node，标签来自后端 stage/status 文案。
    expect(container.querySelectorAll(".react-flow__node").length).toBe(3);
    expect(screen.getByText("Leader 任务契约")).toBeInTheDocument();
    expect(screen.getByText("Worker 执行")).toBeInTheDocument();
  });
});

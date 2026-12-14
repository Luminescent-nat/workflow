import { useMemo, type CSSProperties } from "react";
import {
  Background,
  Controls,
  MarkerType,
  ReactFlow,
  type Edge,
  type Node,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import type { DeliveryGraph, GraphNode } from "../ipc";
import { useI18n } from "../i18n";

/**
 * 只读交付画布：把后端 DeliveryGraph 渲染为流程图，展示编排拓扑与执行进度。
 * 业务结构以后端为准，本组件仅负责可视化，不做任何流转判定。
 */
export function GraphCanvas({
  graph,
  activeNodeId,
}: {
  graph: DeliveryGraph;
  /** 当前正在执行的节点 id，用于高亮；无运行活动时可空。 */
  activeNodeId?: string | null;
}) {
  const { t } = useI18n();

  const nodes = useMemo<Node[]>(
    () =>
      graph.nodes.map((n) => {
        const active = activeNodeId === n.id;
        return {
          id: n.id,
          position: { x: n.x, y: n.y },
          data: { label: nodeLabel(n, t) },
          style: nodeStyle(n, active),
        };
      }),
    [graph, activeNodeId, t],
  );

  const edges = useMemo<Edge[]>(
    () =>
      graph.edges.map((e, i) => ({
        id: `e-${e.from}-${e.to}-${e.on}-${i}`,
        source: e.from,
        target: e.to,
        label: e.on,
        type: e.from === e.to ? "default" : "smoothstep",
        animated: e.on === "success" || e.on === "verdict_pass",
        labelStyle: { fontSize: 10, fill: "var(--brand-500)" },
        style: { stroke: edgeColor(e.on), strokeWidth: 1.5 },
        labelBgStyle: { fill: "var(--brand-50)" },
        markerEnd: { type: MarkerType.ArrowClosed, color: edgeColor(e.on) },
      })),
    [graph],
  );

  return (
    <div className="h-[380px] w-full overflow-hidden rounded-xl border border-[var(--brand-200)] bg-[var(--brand-50)]">
      <ReactFlow
        nodes={nodes}
        edges={edges}
        fitView
        nodesDraggable={false}
        nodesConnectable={false}
        elementsSelectable={false}
        edgesFocusable={false}
        nodesFocusable={false}
        zoomOnScroll
        panOnDrag
        preventScrolling={false}
        proOptions={{ hideAttribution: true }}
      >
        <Background gap={16} size={1} />
        <Controls showInteractive={false} />
      </ReactFlow>
    </div>
  );
}

function nodeLabel(n: GraphNode, t: (key: string) => string): string {
  if (n.kind === "end") return t(`delivery.status.${n.terminal ?? "failed"}`);
  return t(`delivery.stage.${n.role ?? n.id}`);
}

function nodeStyle(n: GraphNode, active: boolean): CSSProperties {
  const base: CSSProperties = {
    borderRadius: 10,
    padding: "8px 12px",
    fontSize: 12,
    fontWeight: 600,
    width: 150,
    textAlign: "center",
    background: "#fff",
    border: "1.5px solid var(--brand-300)",
    color: "var(--brand-800)",
  };
  if (n.kind === "verify") {
    base.border = "1.5px solid var(--accent-500)";
  }
  if (n.kind === "end") {
    const passed = n.terminal === "passed";
    base.border = `1.5px solid ${passed ? "#10b981" : "#ef4444"}`;
    base.color = passed ? "#047857" : "#b91c1c";
  }
  if (active) {
    base.boxShadow = "0 0 0 3px var(--accent-300)";
    base.border = "2px solid var(--accent-600)";
  }
  return base;
}

function edgeColor(on: string): string {
  switch (on) {
    case "success":
    case "verdict_pass":
      return "#10b981";
    case "fail":
    case "verdict_fail":
      return "#f59e0b";
    default:
      return "var(--brand-400)";
  }
}

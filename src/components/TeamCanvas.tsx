import { useEffect, useMemo, useRef } from "react";
import {
  Background,
  Controls,
  Handle,
  MarkerType,
  Position,
  ReactFlow,
  useReactFlow,
  type Node,
  type NodeProps,
  type Edge,
} from "@xyflow/react";
import {
  ArrowUpRight,
  Braces,
  ClipboardCheck,
  FileText,
  GitFork,
  Terminal,
} from "lucide-react";
import "@xyflow/react/dist/style.css";
import type { TeamDesign, TeamNode } from "@/ipc";
import { useI18n } from "@/i18n";

export const cliNames = {
  claude: "Claude Code",
  kimi: "Kimi Code",
  codex: "Codex",
  external: "CLI",
};
type Card = Node<
  { member: TeamNode; instance: number; active: boolean },
  "member"
>;

function MemberCard({ data, isConnectable }: NodeProps<Card>) {
  const { t } = useI18n();
  const { member, instance, active } = data;
  const Icon =
    member.role === "leader"
      ? GitFork
      : member.role === "reviewer"
        ? ClipboardCheck
        : member.agent.tool === "kimi"
          ? FileText
          : member.agent.tool === "codex"
            ? Terminal
            : Braces;
  const tool =
    member.external?.program.split(/[\\/]/).pop() ||
    cliNames[member.agent.tool];
  return (
    <div
      className={`studio-node node-${member.role} tool-${member.agent.tool} ${active ? "node-running" : ""}`}
    >
      {member.role !== "leader" && (
        <Handle
          type="target"
          position={Position.Left}
          isConnectable={isConnectable}
        />
      )}
      <div className="studio-node-top">
        <span>
          <Icon size={14} />
          {t(`studio.${member.role}`)}
        </span>
        {active ? <i className="studio-pulse" /> : <ArrowUpRight size={12} />}
      </div>
      <strong>{member.name}</strong>
      <div className="studio-node-meta">
        <span>
          {tool} · {instance}
        </span>
        <span title={member.agent.model ?? ""}>
          {member.agent.model || t("studio.defaultModel")}
        </span>
      </div>
      {member.role !== "reviewer" && (
        <Handle
          type="source"
          position={Position.Right}
          isConnectable={isConnectable}
        />
      )}
    </div>
  );
}
const nodeTypes = { member: MemberCard };
function FrameNewNodes({ count }: { count: number }) {
  const flow = useReactFlow();
  const previous = useRef(count);
  useEffect(() => {
    if (previous.current !== count)
      void flow.fitView({ padding: "22px", maxZoom: 1.12, duration: 180 });
    previous.current = count;
  }, [count, flow]);
  return null;
}

export function TeamCanvas({
  design,
  selected,
  active = [],
  onSelect,
  onMove,
  onConnect,
  onEdge,
}: {
  design: TeamDesign;
  selected?: string;
  active?: string[];
  onSelect?: (id: string) => void;
  onMove?: (changes: Map<string, { x: number; y: number }>) => void;
  onConnect?: (from: string, to: string) => void;
  onEdge?: (from: string, to: string) => void;
}) {
  const nodes = useMemo<Card[]>(() => {
    const counts: Record<string, number> = {};
    return design.nodes.map((member) => {
      const tool = member.external?.program || member.agent.tool;
      const instance = (counts[tool] ?? 0) + 1;
      counts[tool] = instance;
      return {
        id: member.id,
        type: "member",
        position: { x: member.x, y: member.y },
        selected: member.id === selected,
        data: { member, instance, active: active.includes(member.id) },
        ariaLabel: member.name,
      };
    });
  }, [design.nodes, selected, active]);
  const edges: Edge[] = design.edges.map(({ from, to }) => ({
    id: from + ":" + to,
    source: from,
    target: to,
    type: "default",
    markerEnd: {
      type: MarkerType.ArrowClosed,
      color: "#7586a8",
      width: 12,
      height: 12,
    },
    animated: active.includes(to),
    style: {
      stroke: active.includes(to) ? "#89d5be" : "#7787a4",
      strokeWidth: 1.8,
    },
  }));
  return (
    <div className="studio-map">
      <ReactFlow<Card>
        nodes={nodes}
        edges={edges}
        nodeTypes={nodeTypes}
        fitView
        fitViewOptions={{ padding: "22px", maxZoom: 1.12 }}
        minZoom={0.25}
        maxZoom={2}
        nodesDraggable={!!onMove}
        nodesConnectable={!!onConnect}
        elementsSelectable={!!onSelect}
        deleteKeyCode={null}
        proOptions={{ hideAttribution: true }}
        onNodeClick={(_, n) => onSelect?.(n.id)}
        onEdgeClick={(_, e) => onEdge?.(e.source, e.target)}
        onNodesChange={(changes) => {
          const positions = new Map<string, { x: number; y: number }>();
          for (const c of changes)
            if (c.type === "position" && c.position)
              positions.set(c.id, c.position);
          if (positions.size) onMove?.(positions);
        }}
        onConnect={(e) => {
          if (e.source && e.target) onConnect?.(e.source, e.target);
        }}
      >
        <FrameNewNodes count={nodes.length} />
        <Background gap={18} size={1.15} color="#425067" />
        <Controls showInteractive={false} />
      </ReactFlow>
    </div>
  );
}

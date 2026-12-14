import { invoke } from "@tauri-apps/api/core";

export interface AppInfo {
  name: string;
  version: string;
  update_version: string;
  data_dir: string;
}

export type ToolCategory = "runtime" | "cli";

export interface ToolStatus {
  key: string;
  name: string;
  category: ToolCategory;
  installed: boolean;
  version: string | null;
  available_version: string | null;
  note: string | null;
  install_target: string | null;
}

export interface CmdOutput {
  success: boolean;
  code: number | null;
  stdout: string;
  stderr: string;
}

export interface LogEntry {
  ts: string;
  level: string;
  module: string;
  message: string;
}

export type Tool = "claude" | "codex" | "kimi";

export interface Provider {
  id: string;
  tool: Tool;
  name: string;
  base_url: string;
  key: string;
  model: string | null;
  wire_api: string | null;
  active: boolean;
}

export interface Workspace {
  id: string;
  name: string;
  project_path: string;
  tool: "claude" | "codex" | "kimi" | "both";
  provider_id: string | null;
  claude_provider_id: string | null;
  codex_provider_id: string | null;
  kimi_provider_id?: string | null;
  model: string | null;
}

export interface AgentSpec {
  tool: Tool;
  provider_id: string;
  model: string | null;
  instructions: string;
  input_price_per_million: number;
  output_price_per_million: number;
}

export interface DeliveryBudget {
  max_tokens: number | null;
  max_cost_usd: number | null;
  max_attempts: number;
  stage_timeout_secs: number;
}

export type DeliveryStatus =
  | "queued"
  | "planning"
  | "working"
  | "verifying"
  | "reviewing"
  | "passed"
  | "failed"
  | "budget_exceeded"
  | "interrupted";

export interface Usage {
  input_tokens: number;
  output_tokens: number;
  total_tokens: number;
  reported: boolean;
  breakdown_reported: boolean;
  reported_cost_usd: number | null;
}

export interface StageEvidence {
  id: string;
  kind: "leader" | "worker" | "verification" | "reviewer" | "peer_answer";
  attempt: number | null;
  tool: string;
  model: string | null;
  started_at: string;
  finished_at: string;
  duration_ms: number;
  success: boolean;
  timed_out: boolean;
  exit_code: number | null;
  prompt: string;
  stdout: string;
  stderr: string;
  final_text: string;
  usage: Usage;
  estimated_cost_usd: number | null;
}

export interface TeamPreflight {
  checks: { node_id: string; issue: "directory" | "external" | "missing" | "profile" | "provider" | null }[];
  commands: string[];
  windows_codex_worker: boolean;
}

export interface DeliveryAttempt {
  reused?: Record<string, number>;
  exchanges?: { from: string; to: string; question: string; answer: StageEvidence; applied_by: string | null }[];
  members?: {
    node_id: string; name: string; evidence: StageEvidence;
    handoffs?: { from: string; summary: string }[];
  }[];
  number: number;
  worker: StageEvidence | null;
  verification: StageEvidence | null;
  review: StageEvidence | null;
  passed: boolean;
  feedback: string | null;
}

export type TaskInteraction = "automatic" | "decisions" | "guided";
export type RoomEventKind = "activity" | "output" | "user" | "decision";
export type RoomDelivery = "queued" | "included" | "unused";

export interface RoomEvent {
  seq: number;
  node_id: string | null;
  kind: RoomEventKind;
  text: string;
  at: string;
  delivery: RoomDelivery | null;
}

export interface RoomSnapshot {
  events: RoomEvent[];
  can_send: boolean;
  stopping?: boolean;
  waiting_node: string | null;
  gates?: { node_id: string; remaining_secs: number }[];
  assignments?: Record<string, {
    node_id: string; task: string; acceptance: string;
    clarification?: { question: string; choices: string[] };
  }>;
}

export interface DeliveryRun {
  assurance?: "verified" | "review_only" | "incomplete";
  team?: TeamDesign;
  active_nodes?: string[];
  interaction?: TaskInteraction;
  id: string;
  batch_id?: string;
  title: string;
  objective: string;
  workspace_id: string;
  workspace_path: string;
  acceptance_criteria: string[];
  verification_command: string | null;
  leader: AgentSpec;
  worker: AgentSpec;
  reviewer: AgentSpec;
  budget: DeliveryBudget;
  status: DeliveryStatus;
  current_attempt: number;
  created_at: string;
  updated_at: string;
  started_at: string | null;
  finished_at: string | null;
  plan: StageEvidence | null;
  attempts: DeliveryAttempt[];
  usage: Usage;
  estimated_cost_usd: number | null;
  usage_complete: boolean;
  cost_complete: boolean;
  error: string | null;
  initial_head: string | null;
  final_head: string | null;
  initial_diff: string;
  final_diff: string;
}

export interface NewDeliveryRun {
  title: string;
  objective: string;
  workspace_id: string;
  acceptance_criteria: string[];
  verification_command: string | null;
  leader: AgentSpec;
  worker: AgentSpec;
  reviewer: AgentSpec;
  budget: DeliveryBudget;
}

export type TeamRole = "leader" | "worker" | "reviewer";
export type TeamTool = Tool | "external";
export interface ExternalCli {
  program: string; args: string[]; home_env: string; key_env: string; key_target?: string;
}
export interface TeamNode {
  id: string; name: string; role: TeamRole; x: number; y: number; directory: string;
  agent: Omit<AgentSpec, "tool"> & { tool: TeamTool };
  external: ExternalCli | null;
}
export interface TeamDesign {
  nodes: TeamNode[]; edges: { from: string; to: string }[];
  verification_command: string | null; budget: DeliveryBudget;
}
export interface ModelOption { id: string; name: string }
export interface ModelCatalog { source: "cli" | "provider"; models: ModelOption[] }
export interface ModelProfile {
  tool: TeamTool; provider_id: string; model: string; display_name?: string; skills: string;
  input_price_per_million: number | null; output_price_per_million: number | null;
}

// ── 交付图模型（与 src-tauri/src/graph.rs 的 serde 定义同步）──
// 可视化多 CLI 编排核心：节点=角色/验证/终态，边=条件流转。业务校验以后端为准。

export type NodeKind = "agent" | "verify" | "end";

export type EdgeCondition =
  | "always"
  | "success"
  | "fail"
  | "verdict_pass"
  | "verdict_fail";

export interface GraphNode {
  id: string;
  kind: NodeKind;
  /** Agent 节点的语义角色(leader/worker/reviewer 或自定义) */
  role: string | null;
  agent: AgentSpec | null;
  /** Verify 节点的确定性验证命令 */
  command: string | null;
  /** End 节点对应的交付终态 */
  terminal: DeliveryStatus | null;
  /** 画布坐标，仅供前端展示 */
  x: number;
  y: number;
}

export interface GraphEdge {
  from: string;
  to: string;
  on: EdgeCondition;
}

export interface DeliveryGraph {
  entry: string;
  nodes: GraphNode[];
  edges: GraphEdge[];
}

export interface SessionInfo {
  id: string;
  path: string;
  title: string;
  project: string;
  modified: string;
  size: number;
  tool: string;
  cwd: string | null;
}

export interface ConversationSourceInfo {
  id: string;
  name: string;
  workspace_dir_name: string | null;
}

export interface PreviewChunk {
  text: string;
  total_bytes: number;
  next_offset: number | null;
}

export interface FileRecord {
  original: string;
  stored: string;
  existed: boolean;
}

export interface SnapshotManifest {
  id: string;
  scope: string;
  kind: string;
  label: string | null;
  created_at: string;
  note: string;
  files: FileRecord[];
}

/** 强类型 IPC：仅暴露当前产品主线仍使用的命令。 */
export const ipc = {
  modelCatalog: (tool: Tool, providerId: string) => invoke<ModelCatalog>("model_catalog", {tool, providerId}),
  listModelProfiles: () => invoke<ModelProfile[]>("list_model_profiles"),
  saveModelProfile: (profile: ModelProfile) => invoke<void>("save_model_profile", {profile}),
  teamDirectories: (workspaceId: string) => invoke<string[]>("team_directories", {workspaceId}),
  teamPreflight: (workspaceId: string, design: TeamDesign) => invoke<TeamPreflight>("team_preflight", {workspaceId, design}),
  teamDesign: (workspaceId: string) => invoke<TeamDesign | null>("team_design", { workspaceId }),
  saveTeamDesign: (workspaceId: string, design: TeamDesign) => invoke<void>("save_team_design", {workspaceId, design}),
  publishTeamTask: (
    workspaceId: string,
    objective: string,
    design: TeamDesign,
    interaction?: TaskInteraction,
  ) => invoke<DeliveryRun>("publish_team_task", {
    workspaceId,
    objective,
    design,
    ...(interaction ? { interaction } : {}),
  }),
  stopTeamTask: (runId: string) => invoke<RoomSnapshot>("stop_team_task", { runId }),
  taskRoom: (runId: string) => invoke<RoomSnapshot>("task_room", { runId }),
  sendTaskMessage: (runId: string, nodeId: string, text: string, clientId: string) =>
    invoke<RoomSnapshot>("send_task_message", { runId, nodeId, text, clientId }),
  continueTask: (runId: string, nodeId: string) =>
    invoke<RoomSnapshot>("continue_task", { runId, nodeId }),
  appInfo: () => invoke<AppInfo>("app_info"),
  readLogs: (limit?: number) => invoke<LogEntry[]>("read_logs", { limit }),

  detectEnvironment: () => invoke<ToolStatus[]>("detect_environment"),
  installTool: (target: string) => invoke<CmdOutput>("install_tool", { target }),
  uninstallTool: (target: string) => invoke<CmdOutput>("uninstall_tool", { target }),
  updateTool: (target: string) => invoke<CmdOutput>("update_tool", { target }),

  listProviders: (tool: Tool) => invoke<Provider[]>("list_providers", { tool }),
  upsertProvider: (provider: Provider) => invoke<Provider>("upsert_provider", { provider }),
  deleteProvider: (id: string) => invoke<void>("delete_provider", { id }),
  switchProvider: (id: string) => invoke<void>("switch_provider", { id }),
  importCurrentProvider: (tool: Tool) => invoke<Provider>("import_current_provider", { tool }),
  testProvider: (tool: Tool, baseUrl: string, key: string, model?: string | null) =>
    invoke<string>("test_provider", { tool, baseUrl, key, model: model ?? null }),

  listDeliveryRuns: () => invoke<DeliveryRun[]>("list_delivery_runs"),
  startDeliveryBatch: (inputs: NewDeliveryRun[]) => invoke<DeliveryRun[]>("start_delivery_batch", { inputs }),
  startDelivery: (input: NewDeliveryRun) => invoke<DeliveryRun>("start_delivery", { input }),
  deleteDelivery: (id: string) => invoke<void>("delete_delivery", { id }),
  exportDelivery: (id: string, outDir: string) =>
    invoke<string>("export_delivery", { id, outDir }),
  deliveryGraph: (id: string) => invoke<DeliveryGraph>("delivery_graph", { id }),

  listWorkspaces: () => invoke<Workspace[]>("list_workspaces"),
  upsertWorkspace: (workspace: Workspace) =>
    invoke<Workspace>("upsert_workspace", { workspace }),
  deleteWorkspace: (id: string) => invoke<void>("delete_workspace", { id }),
  materializeWorkspace: (id: string) => invoke<void>("materialize_workspace", { id }),
  launchWorkspace: (id: string, tool: string) => invoke<void>("launch_workspace", { id, tool }),

  listConversationSources: () => invoke<ConversationSourceInfo[]>("list_conversation_sources"),
  listSessions: (tool: string, configDir?: string) =>
    invoke<SessionInfo[]>("list_sessions", { tool, configDir }),
  exportSession: (tool: string, path: string, includeThinking: boolean, outDir?: string) =>
    invoke<string>("export_session", { tool, path, includeThinking, outDir }),
  previewSession: (tool: string, path: string, includeThinking: boolean, offset?: number) =>
    invoke<PreviewChunk>("preview_session", { tool, path, includeThinking, offset: offset ?? 0 }),
  deleteSession: (path: string) => invoke<void>("delete_session", { path }),
  importChatgpt: (path: string) => invoke<number>("import_chatgpt", { path }),

  pickExportDir: (defaultDir?: string) => invoke<string | null>("pick_export_dir", { defaultDir }),
  pickDirectory: (defaultDir?: string) => invoke<string | null>("pick_directory", { defaultDir }),
  pickFile: (filters?: string[]) => invoke<string | null>("pick_file", { filters }),
  joinPath: (parts: string[]) => invoke<string>("join_path", { parts }),

  listAllSnapshots: () => invoke<SnapshotManifest[]>("list_all_snapshots"),
  restoreSnapshot: (scope: string, id: string) =>
    invoke<void>("restore_snapshot", { scope, id }),
};

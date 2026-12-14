# 架构、数据模型与执行协议

## 1. 技术结构

```text
React 19 + TypeScript + TanStack Query
  ├─ TaskRoom / TaskBrief / Conversation  工程与运行选择、本次派发、按节点交互和验收
  ├─ Studio.tsx            长期团队设计与模型分工
  ├─ Delivery.tsx          创建、历史、预算、结论、证据、导出、流程图标签页
  ├─ GraphCanvas.tsx       只读交付画布(React Flow)
  ├─ Providers / Workspaces / Environment / Sessions / Settings
  └─ ipc.ts                强类型 Tauri IPC
                  │ invoke
                  ▼
Tauri 2 + Rust
  ├─ delivery.rs           状态机、任务契约、预算、进程、证据、导出
  ├─ delivery/team.rs      分工、依赖调度、交接、返工和审核
  ├─ delivery/room.rs      事件、投递回执、引导等待与停止信号
  ├─ delivery/dispatch.rs  批量预检、工作区占用和并发启动
  ├─ graph.rs              交付图模型、默认模板、静态校验
  ├─ providers.rs          供应商写入与 CLI 配置隔离
  ├─ workspaces.rs         工作区和交互式 CLI 启动
  ├─ conversations.rs      会话证据来源
  ├─ snapshots.rs          配置/会话快照
  ├─ util.rs               原子写、进程输出、PATH
  └─ store.rs              全局供应商与工作区配置
```

业务规则只能以 Rust 后端为准。前端负责输入、展示和查询刷新，不自行推断 PASS、不累加预算、不伪造进度。

## 2. 核心执行序列

1. `start_delivery` 和 `start_delivery_batch` 共用 Dispatcher。校验每项完整输入，在同一把锁内为整组占用规范化目录，再保存各自的 `queued` 记录。
2. 后端将运行写入 `%APPDATA%/auto-flows/deliveries/<id>/run.json`。
3. Tauri 在线程池中执行该运行，前端按活跃状态轮询读取。
4. 每次角色调用前，将供应商写入该角色独立 home；密钥不进入 `DeliveryRun`。
5. Leader 成功后，依次执行 Worker、可选验证和 Reviewer。
6. 每个阶段保存证据，模型阶段更新累计用量和费用。
7. 阶段之间检查预算；失败按规则返工或终止。
8. 终态保存最终 Git 证据。导出时从 `run.json` 生成 Markdown 和 JSON。

每项使用独立的目录、线程池任务、角色 home 和证据文件。1–4 项都通过校验并落盘后开始派发。准备失败会清理本次已分配的目录或报告清理错误；执行开始后各子项目独立结束。每个执行任务持有目录占用句柄，正常或异常退出都会释放。占用范围是当前应用进程；该检查不限制 CLI 的操作系统文件权限。Git 证据的路径范围为已注册子项目，排除交互式 CLI home。

批量记录使用相同的可选 `batch_id`；旧记录和单项运行没有这个字段。复用同一种 CLI 仍按运行 ID、角色区分实例。批次没有共享 Token 池、统一 verdict 或自动合并。

### 2.1 团队任务

首页 TaskRoom 只轮询活跃任务；终态用独立查询键再读一次任务室。TaskBrief 编辑本次 TeamDesign 副本，不写回项目默认设置。工作台与团队设置共用初始团队和目录建议：负责人 → 前端、后端 → 文档 → 审核。已保存的设计不变。团队设置 Studio 使用 React Flow 的受控节点与连线。每个工作区的草稿持久化在 config.json 的 team_designs 映射中。team_design、save_team_design、team_directories 和 publish_team_task 分别读取、保存、建议目录和发布。发布参数是注册工作区 ID、一次任务文本和 TeamDesign。普通交付与批量交付沿用原 IPC。

TeamDesign 包含节点的 id、role、name、agent、directory、x/y、external，以及 edges、verification_command 和 budget。连线代表先后关系和摘要交接，坐标只控制布局。后端验证单入口、单出口、无环及可达性，解析目录并检查目录重叠。Dispatcher 的单进程等待队列不占用工作线程；队首阻塞时不相关的工程可启动。排队任务与单项/批量交付共用占用表。执行期间持有工程根目录，释放后调度下一个任务。重启后队列里的任务进入 interrupted。

Windows 工作目录会先规范化，再使用 Cargo.lock 中已有的 dunce 去除可以安全简化的设备前缀，避免向 CLI 传入短路径或不必要的设备路径。已发布运行的 team 保存不可变快照，active_nodes 来自后端调度。负责人只读输出 JSON 数组，每项包含 node_id、task、acceptance，必须恰好覆盖所有工人。相对目录默认根目录。依赖就绪且目录不重叠的工人同一批启动，任一工人完成即保存证据；当前批结束后检查总预算。目录重叠的节点串行。每轮的 members 保存 node_id、name 与原始 StageEvidence；下游获得上游摘要。项目验证在根目录执行，失败直接返工。审核输入包含整项任务、逐节点验收标准、所有节点的摘要、验证输出与当前 diff，最后一行必须精确为 DELIVERY_VERDICT: PASS。旧 run.json 不含新字段时仍沿用原协议。

#### 任务室与交互模式

`publishTeamTask(workspaceId, objective, design)` 可选第四个参数 `interaction`，取 `"automatic" | "decisions" | "guided"`。工作台新草稿默认 `decisions`，旧 IPC 与历史记录缺省为 `automatic`，无需迁移。关键决策模式只在首轮对有 `clarification` 且无排队消息的成员开门；同批门独立解除，300 秒后按原任务继续。Codex/Kimi 内置工人在该模式下可在本次执行返回后追加一次带上下文的用户消息续问，不复用原生进程。

`team_preflight` 只读校验注册工作区、图、目录、程序、供应商及本机配置。返回 `checks: {node_id, issue}[]`（issue 为 null 或 directory/external/missing/profile/provider）、`commands: string[]` 和 `windows_codex_worker: boolean`。仅识别 npm test/build 与 Cargo 清单，返回固定命令，不读出脚本正文、不执行建议、不测试联网或写权限。发布仍校验实际设计和 CLI，不以预检代替校验。

#### 成员问答、复用与验收证据

- 仅 `decisions` 的内置 Worker 在输出末行提出 `TEAM_ASK: {"to":"beta","question":"筛选参数如何传递？"}`。仅允许这两个字段及 1–400 字的非空单行问题。等待整批返回后目标须为已完成的其他内置 Worker，不能向未来节点、自己、外部程序或审核人提问。每任务最多一次。使用目标的目录与模型、Reviewer 只读策略执行 `peer_answer`，再由原提问者在原目录带答复续做。两次调用分别保存并检查停止、用量与预算，失败不释放旧摘要。
- `attempts[].exchanges`（旧数据默认空数组）记录 `from, to, question, answer: StageEvidence, applied_by`。`applied_by` 是确实启动的续做调用 ID，否则为 null；不代表采纳或成功。答复和续做各计费一次，未上报仍为未知。Codex 的 `--output-last-message` 按阶段 UUID 隔离。同一轮续问不能覆盖早先证据；命中已知 `exec_command failed: CreateProcess … blocked by policy` 拒绝信号时，即使进程退出 0，Worker 仍失败。
- 仅 Worker 执行失败或成功退出的审核进程明确归因时缩小返工范围。审核输出倒数第二行须为唯一的 `REWORK_NODES: ["gamma"]`，末行为 `DELIVERY_VERDICT: FAIL`，列表须非空、无重复且全为已有 Worker ID。不推断自然语言或验证日志。工程验证失败、协议无效或无法归因时全组重做。
- 选择性返工先加入未完成或有待投递消息的成员，再迭代加入下游、目录重叠成员及依赖其答复的提问者，直至集合稳定。`attempts[].reused`（旧数据默认空映射）记录复用节点 ID → 原始轮次，不伪造新调用、不重复累计用量。审核读取全体最终摘要，复用不免除验证和审核。
- `DeliveryRun.assurance` 在收尾与读取时由 Rust 根据末轮证据计算，不信任已存标签。非 passed 为空；通过且审核有效时，配置验证且成功退出 0、未超时为 `verified`，无验证配置也无验证证据为 `review_only`，证据缺失或矛盾为 `incomplete`。历史缺字段仍可读。JSON、Markdown 和工作台同时展示验收等级、问答及复用来源。

任务室事件存于运行目录的有界 sidecar。`RoomEvent` 的线上字段精确为：

```ts
type RoomEvent = {
  seq: number;
  node_id: string | null;
  kind: "activity" | "output" | "user" | "decision";
  text: string;
  at: string;
  delivery: "queued" | "included" | "unused" | null;
};

type Assignment = {
  node_id: string;
  task: string;
  acceptance: string;
  clarification?: { question: string; choices: string[] };
};

type Room = {
  events: RoomEvent[];
  can_send: boolean;
  waiting_node: string | null;
  gates: { node_id: string; remaining_secs: number }[];
  assignments: Record<string, Assignment>;
  stopping: boolean;
};
```

`task_room({ runId })`、`send_task_message({ runId, nodeId, text, clientId })`、`continue_task({ runId, nodeId })` 和 `stop_team_task({ runId })` 均返回 Rust 生成的 Room。`clientId` 有界去重，错误沿用标准 IPC 字符串。无 sidecar 的历史只读、事件为空，不伪造活动；已有合法计划仍可还原分工。前端兼容未提供新增字段的旧快照。

`assignments` 从成功的 Leader 阶段 `final_text` 经 `parse_plan` 重新校验生成，不另存一份。分工须精确覆盖全部 Worker；可选 `clarification` 的问题去空白后非空、原长 ≤300 字符，选项 2–3 个，各非空且 ≤100 字符。引导模式只请求不涉及授权的偏好，要求 `task` 已有可安全执行的默认范围。无问题时展示实际分工；选项只改草稿，不触发 IPC。

每轮引导模式在依赖就绪后先保存 `working` 与空 `active_nodes`，同批每个 Worker 在首次调用前独立等待。`gates` 按调度顺序提供所有未决节点及剩余秒数，兼容字段 `waiting_node` 为首个未决节点或 null。回复、跳过仅释放对应等待；共享 300 秒截止时间，超时按原任务自动继续，全部解除后才派发本批。等待期间不启动供应商进程。`gates` 和 `stopping` 是运行时状态，不写入旧协议的 sidecar。

三种模式均只在消息加入该节点实际启动的调用后标记 `included`。终态遗留标为 `unused`，即使 `run.json` 先于 `room.json` 完成收尾，读取终态快照也按此规则处理。返工按节点保留最近 1,200 字符已纳入的要求，不重新投递用户事件。`attempts[].members[].handoffs` 为可选 `{ from: string, summary: string }[]`，旧数据默认为空，空数组省略。每个直接上游 Worker 摘要经脱敏并按 850 字符上限截断，只有下游进程已运行且实际 Prompt 保留完整交接块才登记，续问不重复登记。JSON 与 Markdown 均可复核，前端不从图的连线推算送达。

工人在运行中收到消息时，Claude 适配器在下游与审核前最多触发一次有界续问。建立时使用 `--session-id`，本机 CLI 支持时以 `--resume` 恢复同一原生会话；不支持时启动明确标记的上下文后续调用，不得宣称恢复了原进程。每次续问有独立 StageEvidence、usage 与预算检查。其他 CLI 允许保留下次调用消费语义。发给工人的决定随该工人的摘要交接进入下游与 Reviewer 输入，并受既有 Prompt/证据大小限制。

sidecar 只接受协议允许的结构化事件字段及公开工具名/消息，配置密钥在写入前脱敏。新增、消费与决定采用原子写或同一运行锁同步，限制消息长度、事件数和文件大小；UI 摘要只能来自这些真实事件及 run.json。

### 2.2 CLI 实例配置

内置角色的 home 位于 deliveries/<run>/homes/<node_id>。已保存供应商使用原适配器。特殊 provider_id 为 @local 时固定本机配置到运行 home；不会将令牌复制到工程目录。Claude 使用 Anthropic 环境配置或文件型登录，Codex 使用选中的模型供应商与 auth.json（含 API Key、文件登录、自定义 Bearer Token），Kimi 使用指定模型对应的供应商与文件型 OAuth 凭证。账号凭证只在各节点 home 内更新。系统密钥链专用登录需要另行配置；不会自动弹出交互登录。运行和报告仅保存配置引用与所选模型。

执行节点可配置外部 CLI 的绝对程序路径（Windows .exe、Node .js/.mjs/.cjs）或内置的 gemini、opencode、aider 启动预设。每行是一个 argv。独立的 {prompt} 参数传任务，未使用时走 stdin，{model} 和 {home} 可在普通参数中展开。凭证仅指定来源和可选目标环境变量名；多个实例可将不同来源变量映射给同一 CLI 变量。设置 HOME、USERPROFILE、XDG 系列、Windows AppData 及可选专用 home 变量。进程退出码和 stdout 供执行与交接，用量/费用默认未知。负责人和审核人使用有只读适配的内置 CLI。目录设置提供工作路径和调度隔离，实际写权限取决于 CLI 的实现。

## 3. 数据模型

### 模型目录与分工视图

model_catalog 按工具与已注册供应商 ID 读取模型菜单。本机 Claude Code 只发送 stream-json 的 initialize 控制请求，使用临时 home、安全模式、用户级模型设置并关闭会话持久化。返回可选 ID 及显示名，默认项由客户端映射为 null。Codex 读取 debug models 的 JSON 并过滤隐藏项；运行 home 会保存用户指定的 model_catalog_json 元数据快照。Kimi 从本机 config.toml 的 models 表保留全部别名，即使多个别名指向相同上游模型也可独立选择。

已保存供应商仅请求 models 元数据端点，支持按游标翻页。请求不跟随重定向。查询不接收任意前端 URL，IPC 只返回模型 ID、显示名和目录来源。目录会按 CLI 与连接分开缓存两分钟，界面支持刷新。其他外部 CLI 通过手工登记模型或既有节点配置选用。目录内的条目用于选择，实际推理授权和余额由供应商在运行时判断。

config.json 的可选 model_profiles 默认为空数组。每项含 tool、provider_id、model、display_name、skills、input_price_per_million 和 output_price_per_million。模型资料按连接和具体 ID 或别名保存，本机配置使用 @local，未知单价为 null。save_model_profile 由后端校验，在配置锁内持久化。应用到节点时把当前单价写入原有 AgentSpec（未知用原有 0 哨兵），已发布运行的快照独立于后续资料更改。目录不生成能力评分或供应商报价。

### 3.1 AgentSpec

| 字段 | 含义 |
| --- | --- |
| `tool` | `claude` / `codex` / `kimi` |
| `provider_id` | 与 CLI 类型匹配的已保存供应商 |
| `model` | 可选模型覆盖；空时继承供应商模型 |
| `instructions` | 角色补充要求 |
| `input_price_per_million` | 自定义输入单价（USD/百万 Token） |
| `output_price_per_million` | 自定义输出单价（USD/百万 Token） |

不包含 Base URL 和 API Key，避免证据导出泄露供应商密钥。

### 3.2 DeliveryBudget

- `max_tokens: Option<u64>`
- `max_cost_usd: Option<f64>`
- `max_attempts: u32`，1–5
- `stage_timeout_secs: u64`，30–7200

### 3.3 DeliveryStatus

```text
queued | planning | working | verifying | reviewing |
passed | failed | budget_exceeded | interrupted
```

`passed`、`failed`、`budget_exceeded`、`interrupted` 是终态，只有终态可删除。

### 3.4 StageEvidence

统一表示 Leader、Worker、验证和 Reviewer：

- 身份：`id`、`kind`、`attempt`、`tool`、`model`
- 过程：`started_at`、`finished_at`、`duration_ms`、`exit_code`、`timed_out`
- 判定：`success`
- 原始内容：`prompt`、`stdout`、`stderr`、`final_text`
- 成本：`usage`、可空的 `estimated_cost_usd`。运行级 `cost_complete` 表示每个已完成模型阶段都有金额。运行总金额是已知阶段的小计，无已知金额时为 null。加载旧记录时用可用阶段证据恢复费用，并保留未写入完整尝试时的已知金额。

验证阶段的 `tool` 为 `shell`，usage 不参与模型累计。

### 3.5 Usage

`reported=false` 时，数值字段只是未知值的占位，不得解释为测得零消耗。

- `breakdown_reported` 表示同时具备输入和输出计数。只上报部分计数时，已知数量仍计入预算，缺单侧明细时无法按单价估算整阶段。
- usage 字段存在即视为已上报；真实零用量（字段齐全值为 0）与未上报明确区分。
- 总量采用饱和加法，避免异常数据整数溢出。
- CLI 实报费用累加在 `reported_cost_usd`。
- 运行级 `usage_complete` 只有在所有已执行模型阶段都上报 usage 时才为 true。
- 任一 Kimi 文本阶段未提供 usage，就会使完整度标记为 false。

### 3.6 交付图模型（编排地基）

`graph.rs` 定义"可视化多 CLI 交付编排"的核心抽象。**执行已由图引擎驱动**：`delivery.rs` 的 `execute_inner` 构建默认图并交给 `execute_graph` 遍历执行，默认模板与原线性流水线行为等价、证据落盘格式不变。`AgentRunner` trait 解耦图遍历与真实 CLI 调用（`CliRunner` 包装 `run_agent`/`run_verification`），使图路由可用 mock 零成本测试；预算检查点在每个 Agent 节点后内置，返工上限由 `max_attempts` 在返工边路由时强制。前端 `GraphCanvas.tsx` 以 React Flow 只读渲染交付图（Delivery 页"流程图"标签页，经 `delivery_graph` IPC 取图，按运行状态高亮当前节点）。

- `NodeKind`：`agent`（CLI 角色）/ `verify`（确定性验证）/ `end`（终态）。
- `EdgeCondition`：`always` / `success` / `fail` / `verdict_pass` / `verdict_fail`。节点执行后按结果匹配出边。
- `GraphNode`：`id`、`kind`、`role`（语义角色）、`agent`（AgentSpec）、`command`（验证命令）、`terminal`（终态）、`x/y`（画布坐标，仅供前端）。
- `DeliveryGraph`：`entry` + `nodes` + `edges`。

**默认模板** `default_graph` 与现有流水线行为等价：

```text
Leader → Worker → (Verify) → Reviewer → passed
           ↑        │fail        │fail/verdict≠PASS
           └────────┴──── 返工回边 ────┘
                 终态 failed / 预算超 → budget_exceeded
```

返工上限由预算 `max_attempts` 在运行时强制；token/费用预算检查点由执行引擎在每个 Agent 节点后内置检查，不画成显式边。

**静态校验** `validate`（业务规则以后端为准，前端画布仅编辑）：入口存在、id 唯一、边端点存在、至少一个终态、所有节点自入口可达（无孤立子图）、所有节点可到达某终态（反向 BFS，排除死路与无出口死循环）、存在回环时必须配置 `max_attempts ≥ 1` 护栏。类型定义同步 `src/ipc.ts`（`DeliveryGraph` 等）。

## 4. CLI 适配协议

### Claude Code

```text
claude --print --output-format json --permission-prompts none ...
```

- Leader/Reviewer：`dontAsk` + `Read,Glob,Grep`。
- Worker：`acceptEdits` + 明确的读写和 Bash 工具列表。
- 从 JSON `result` 取最终文本，从 `usage` 和 `total_cost_usd` 取成本。

### Codex

```text
codex exec --json --skip-git-repo-check --cd <workspace> \
  --sandbox <read-only|workspace-write> -c approval_policy='never' \
  --output-last-message <artifact> -
```

- exec 子命令不接受 `--ask-for-approval`（仅顶层交互模式参数，0.171.x 实测报 unexpected argument）；审批策略用 `-c approval_policy='never'` 覆盖（TOML 单引号字面量，避免 Windows cmd/shim 多层双引号转义）。
- `wire_api` 默认 `responses`：codex 0.171.x 起已移除 `chat` 支持（写入 `chat` 会在配置加载阶段直接报错）；`chat` 仅保留给旧版 Codex。
- 最终文本优先读取 `--output-last-message`。
- JSONL 的 `info.total_token_usage` 是累计值，优先采用最后一组。Codex 0.175 的 `turn.completed.usage` 按已结束的回合累加，cached_input_tokens 已包含在 input_tokens 中。两种格式不会重复计数。
- Codex 额外注入该供应商的 `OPENAI_API_KEY`。

### Kimi Code

```text
kimi --prompt <prompt> --output-format stream-json [--agent-file <home>/agent.md]
```

- Kimi 的 `--model` 接受本地配置别名。派发通过隔离配置的 `default_model → models[alias].model` 选择供应商的模型 ID。
- `--prompt` 与 `--plan`/`--yolo`/`--auto` 互斥，组合会在启动时被拒绝；非交互模式默认 auto 权限，Worker 不传权限 flag。
- Leader/Reviewer 绑定运行时生成的只读 agent 文件（`tools: Read/Grep/Glob`、`subagents: []`），硬性保证不修改文件、不委派可写子代理。
- 最终文本从 stream-json 中最后一条不带工具调用的 assistant 事件提取；text 模式的 `•` 段落前缀会破坏 verdict 解析，不再使用。
- 官方 stream-json 未定义 usage 字段，明确标记未上报，不从文本猜测 Token。

### 版本兼容

Claude Code 2.1.337 与 Kimi Code 2.10.0 已通过三路本地服务联测。Codex 0.175.0 已参与真实五节点接口协作；Windows 中在 PATH 顺序内选择可执行程序，避免桌面应用的同名程序覆盖用户已安装的 CLI。升级 CLI 后必须重新检查 `--help`、结构化输出和权限行为；解析失败不得误判为成功。

## 5. Prompt 契约

### Leader

输入目标、标准、工作区和角色要求；输出实施步骤、范围、风险和验证建议。不得修改文件或宣告通过。

### Worker

输入目标、标准、Leader 契约和上一轮反馈。反馈只保留必要摘要，避免多层复制完整历史。输出修改文件、验证和遗留风险。

### Reviewer

输入目标、标准、Worker 摘要、验证证据和截断后的当前 diff。必须检查实际证据。只解析最后一个非空行，去除首尾空白后必须精确为 `DELIVERY_VERDICT: PASS` 或 `DELIVERY_VERDICT: FAIL`。进程失败、格式不符或标记之后还有正文均不通过，不回退到更早的 PASS。

## 6. 预算算法

模型阶段费用：

```text
如果 CLI 上报 total_cost_usd：
    使用实报费用
否则如果有可计价的输入/输出明细，所有非零方向的价格均已配置：
    (input_tokens × input_price + output_tokens × output_price) / 1,000,000
否则：
    费用 null，同时 cost_complete = false
```

阶段后检查：

```text
reported_total_tokens > max_tokens  → budget_exceeded
estimated_total_cost  > max_cost_usd → budget_exceeded
```

Claude 从 usage 汇总 input_tokens、cache_creation_input_tokens、cache_read_input_tokens 后再加 output_tokens；结构化回执中的费用单独读取。缓存 Token 计入预算，历史有原始回执时可补回旧计数。预算和未知用量标记均独立于同批其他子项目。Claude 的任务室续问作为额外模型阶段单独累计；引导等待不调用模型，不计 Token 或费用。

这是**检查点预算**，不是请求级预留或流式硬中断。单阶段仍可能超过预算，故必须同时配置合理超时。不能把缺失用量描述为预算内。

## 7. 进程与超时

- Windows 优先直接启动原生 exe；npm `.cmd` shim 才通过 `cmd /C`，其他平台直接启动 CLI。
- Claude/Codex 的长 Prompt 通过 stdin 传递，避免 Windows 命令行长度限制和 Prompt 特殊字符被 shell 解释；Kimi 原生 exe 使用参数传递。
- stdin、stdout/stderr 使用独立读写线程，避免管道缓冲区写满后死锁。
- 主线程轮询 `try_wait`，超时后尝试 `taskkill /T /F`（Windows）和 `kill`。
- 输出收集使用限时接收（5 秒）；超时后若孙进程仍持有管道，记录输出缺失与清理失败，不永久挂起运行。
- 验证命令在 Windows 使用 `cmd /C`，其他平台使用 `sh -c`。
- 所有进程设置工作目录并刷新 PATH，桌面端隐藏附加控制台窗口。

`stop_team_task` 只接受活跃团队运行。Dispatcher 持队列锁与启动操作互斥：排队项保存 `interrupted` 后移出队列；已获得目录的运行置停止信号，拒绝新消息、清空等待并唤醒执行器。在调度边界检查信号，停止后续阶段，已派发调用及验证不中途强杀，收集返回证据后释放目录。预算检查点先判超限，否则响应停止为 `interrupted`。停止不撤销文件、不自动续跑，不能把停止请求当成已完成。

## 8. 文件布局

```text
%APPDATA%/auto-flows/
├─ config.json
├─ deliveries/
│  └─ <uuid>/
│     ├─ run.json
│     ├─ room.json           团队任务室事件 sidecar（仅新团队任务）
│     ├─ homes/
│     │  ├─ leader/
│     │  ├─ worker/
│     │  └─ reviewer/
│     └─ artifacts/
│        └─ <kind>-<attempt>-last-message.txt
├─ snapshots/
└─ logs/
```

`run.json` 使用临时文件 + rename 原子更新；任务室 sidecar 同样原子更新或在运行锁内同步，且有大小上界。配置解析失败时原有 `store.rs` 会保留损坏备份。运行目录 ID 仅允许字母、数字和连字符，避免路径穿越。

## 9. IPC

| 命令 | 用途 |
| --- | --- |
| `list_delivery_runs` | 读取按创建时间倒序的运行及证据 |
| `team_preflight` | 以 `workspaceId`、`design` 获取本地检查结果、建议命令与 Windows Codex 写入提示 |
| `publish_team_task` | 发布团队任务；可选 `interaction` 为 `automatic` / `decisions` / `guided`，缺省自动 |
| `task_room` | 以 `runId` 读取事件、发送能力、分工、所有等待节点与停止状态 |
| `stop_team_task` | 以 `runId` 请求团队任务在调度边界停止并返回任务室快照 |
| `send_task_message` | 以 `runId`、`nodeId`、`text`、`clientId` 持久化消息并返回任务室快照 |
| `continue_task` | 以 `runId`、`nodeId` 明确继续/跳过当前门并返回任务室快照 |
| `start_delivery` | 校验、创建并异步启动单项交付 |
| `start_delivery_batch` | 接受 `inputs: NewDeliveryRun[]`，整批预检，按输入顺序返回各项 `DeliveryRun` |
| `delete_delivery` | 删除终态运行目录 |
| `export_delivery` | 导出 Markdown + JSON |
| `delivery_graph` | 返回某次运行的交付图（只读画布） |
| `list_workspaces` / `upsert_workspace` | 提供合法执行目录 |
| `list_providers` | 提供角色供应商选项 |

新增或修改 serde 字段时必须同步 `src/ipc.ts`。不得让前端传递任意执行目录来绕过工作区注册。

## 10. 证据边界

- 证据反映 CLI 进程输出与当时工作区状态，不等于形式化证明。
- Git diff 可能包含运行前已存在的未提交修改，因此同时保存初始 diff 供比较。
- 非 Git 工作区只保留说明文本，不伪造 HEAD。
- 超长内容会截断并标记；证据是本地交付记录，不是完整终端录屏。
- 导出文件可能包含源代码、路径、错误日志和 Prompt，分享前必须人工检查敏感信息。

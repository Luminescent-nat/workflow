# 开发、测试与交付规范

## 1. 开发环境

- Windows 10/11
- Node.js 18+、npm
- Rust stable（MSVC）
- Visual Studio 2022 C++ Build Tools
- 可选 Claude Code、Codex、Kimi Code，用于手动端到端验证

安装依赖：

```bash
npm ci
cargo fetch --manifest-path src-tauri/Cargo.toml
```

## 2. 常用命令

```bash
# Web 前端开发
npm run dev

# Tauri 桌面开发
npm run tauri dev

# 前端测试
npm test

# TypeScript + Vite 生产构建
npm run build

# Rust 全量单元测试
cargo test --manifest-path src-tauri/Cargo.toml

# Rust 编译检查
cargo check --manifest-path src-tauri/Cargo.toml

# 桌面安装包
npm run tauri build
```

提交前至少运行 `npm test`、`npm run build`、`cargo test` 和 `cargo check`。不要只运行与改动文件同名的单个测试后宣称全量通过。

## 3. 目录职责

- `src/pages/Delivery.tsx`：交付工作台和展示组件。
- `src/ipc.ts`：IPC 输入输出类型；不放业务状态判断。
- `src/components/`：跨页面通用交互组件。
- `src/i18n/locales/`：四语言文案。
- `src-tauri/src/delivery.rs`：交付核心业务，保持可单测的纯函数与进程副作用分离。
- `src-tauri/src/providers.rs`：供应商配置写入。
- `src-tauri/src/workspaces.rs`：工作区和交互式启动。
- `docs/product-requirements.md`：需求、边界和验收标准。
- `docs/architecture.md`：协议、数据与算法。

## 4. 代码约定

### Rust

- 所有用户输入在后端重新校验，不能信任前端。
- 文件写入使用 `util::atomic_write` / `util::write_json`。
- 新状态必须是可序列化、可恢复且有 UI 文案的明确状态。
- 模型输出不能仅凭自然语言判断通过；使用结构化标记或 schema。
- 解析失败保留原始文本，并返回“用量未上报”等明确状态。
- 进程调用必须捕获输出、设置超时、避免死锁，不能无限等待。
- 不在日志、错误、Prompt 证据中写入 API Key。
- 纯逻辑（verdict、usage、预算、验证、路径校验）必须有 Rust 单元测试。

### TypeScript / React

- IPC 参数使用 camelCase 命名，Tauri 映射到 Rust snake_case 参数。
- React Query key 保持稳定：`deliveries`、`providers`、`workspaces` 等。
- 活跃运行才轮询，表单本地状态不能随后台刷新重置。
- 不使用 `any` 绕过 IPC 类型；serde 字段变化必须同步接口。
- 异步操作有 pending、成功和失败反馈；危险操作两步确认。
- 长文本使用受控高度和滚动；右侧详情不能因左侧列表滚动成为无解释空白。
- 新用户可见文案必须补齐 `zh-CN`、`zh-TW`、`en`、`ja`。

### 依赖

- 新依赖必须证明现有依赖无法实现，并记录用途。
- 不为简单展示引入大型状态机、流程图或 ORM 框架。
- 移除功能时同步删除依赖、Tauri 权限、打包资源和 CI 引用。

## 5. 测试策略

### 5.1 每次必跑

1. 前端单元/组件测试。
2. TypeScript 与 Vite 构建。
3. Rust 全量单元测试。
4. Rust 编译检查。

### 5.2 后端必测规则

- verdict 只接受最后一个非空行精确的 `DELIVERY_VERDICT: PASS` / `DELIVERY_VERDICT: FAIL`；标记之后还有正文时不得回退到更早的 PASS。
- CLI 参数组合必须与当前检测版本的真实 `--help` 一致：codex exec 审批策略用 `-c approval_policy="never"` 覆盖（exec 不接受 `--ask-for-approval`）；kimi `--prompt` 不得与 `--plan/--yolo/--auto` 组合（启动即拒绝）。
- Claude/Codex usage 解析及 Codex 累计值不重复相加。
- 未上报 usage 与真实零用量区分。
- 字符截断不破坏 UTF-8。
- 非法工作区、供应商、预算、ID 被拒绝。
- 活跃运行不能删除；终态导出包含证据。
- 重启恢复把非终态改为 interrupted。
- 验证失败不调用 Reviewer；通过不能仅依赖 Worker 自述。

后两类若使用 mock CLI 做集成测试，mock 必须验证实际进程参数、退出码和证据，不得直接调用状态转换函数伪造“端到端”。

批量派发的默认测试覆盖整批校验失败、同目录和父子目录冲突、并发抢占、兄弟目录放行、模型覆盖、旧记录费用恢复和缓存 Token 预算。表单测试一次提交三个子项目，并核对切换后每项的模型、目录、预算和验收标准。

### 5.3 前端必测场景

- 空历史能打开创建表单。
- 缺少工作区/供应商时不能启动，并提供配置入口。
- 活跃状态自动刷新，终态停止刷新。
- 不完整 usage 显示警告。
- 原始证据可展开，长 diff 不破坏布局。
- 非终态删除按钮不可用。
- 四语言没有裸 `delivery.*` key。

### 5.4 真实 CLI 手动验收

安装 Claude Code、Kimi Code 和 Node 后，可在临时项目中用本地模拟模型服务单独运行三路 CLI 联测。服务等待三名 Worker 都到达后才返回写文件指令，验证命令检查每个文件里的模型标识。该测试启动真实 CLI，模型回执由回环服务提供。

```bash
cargo test --manifest-path src-tauri/Cargo.toml installed_clis_dispatch_three_subprojects -- --ignored --nocapture
```

可用 `AUTOFLOWS_TEST_CONFIG` 指定临时的应用格式供应商配置，测试读取该文件后为角色生成独立 home。检查真实供应商时，为每项明确费用、Token、阶段超时和轮数预算。Claude 的 Token 数必须包含缓存读写；Kimi 的上游模型 ID 必须写入角色 home 的模型别名映射。验证导出的 `batch_id` 与详情一致，缺失费用为 null，部分已知费用有完整度标记。

真实模型调用可能产生费用并修改文件，不能默认在自动测试中运行。发布前使用专门的临时 Git 项目、低预算和测试供应商执行：

1. Leader、Worker、Reviewer 各选不同 CLI。
2. 创建一个可确定完成的小任务，例如新增纯函数和单元测试。
3. 设置验证命令和 1–2 轮预算。
4. 确认实际文件被修改、验证被执行、Reviewer verdict 被解析。
5. 导出并检查 Markdown/JSON，不含 API Key。
6. 再用必然失败的验证命令确认不会错误 PASS。
7. 设置极小 Token/费用预算，确认在阶段检查点停止。
8. 检查全局供应商配置在运行前后不变。

手动测试记录 CLI 版本、供应商类型和结果；未能运行真实模型时必须明确写“未做真实 CLI 端到端验证”。

### 5.5 2026-12-11 派发验收记录

| 场景 | 实际结果 |
| --- | --- |
| 临时项目中的真实开发 | Claude Code 2.1.337 通过派发器使用 `qwen4-max[1m]` 实现 Rust 目录校验。独立编译、单测及 Reviewer PASS 均完成。Kimi Code 2.10.0 使用本机登录在另一临时项目中实现子项目选择组件，该组件已集成到创建表单。 |
| 真实费用 | Claude 实现任务的 CLI 回执合计 0.3056932 USD。另一次预算测试上报约 0.058941 USD。Kimi 开发调用没有返回费用。 |
| 缓存计数回归 | Claude 实现任务最初记录 6,700 Token；按原始回执计入缓存读写应为 152,438。旧实现漏触发了 60,000 Token 检查点。修复后的回归用例核对 Worker 结束时累计 137,397 Token；另一次真实调用在 Leader 上报 18,712 Token 后进入 `budget_exceeded`，Worker 未启动。 |
| 三路并发 | 同一批次启动两个指定不同模型的 Claude Code 实例和一个 Kimi Code 实例，使用回环模拟供应商。三名 Worker 同时到达后分别写文件，各自的验证、Reviewer 和导出均通过。 |
| 全量检查 | 前端 16 项、Rust 默认套件 74 项通过。默认跳过 6 项手动用例；另行执行了上述三路联测和真实预算测试。前端构建、Cargo 编译检查与 Windows release 构建均通过。 |

### 5.5a 任务室与交接验收

后端测试必须覆盖：省略 `interaction` 时兼容自动模式与旧 `DeliveryRun`；无 sidecar 的旧历史返回空、只读快照；`clientId` 去重；事件字段允许列表、密钥脱敏、原子/同步写入及容量上界；消息只在实际进入下一次 Prompt 后转为 `included`，终态遗留为 `unused`。引导模式须覆盖同波工人的独立门、显式继续/跳过、等待回复和 300 秒空闲超时，暂停期间不得有供应商调用。

Claude 续问测试须核对真实 CLI 参数：同一原生会话可用时先 `--session-id`、后 `--resume`；不可用时输出明确的上下文后续调用标记。每次额外调用都有独立证据并计入预算，且发生在下游/Reviewer 前；失败和无界循环不得被隐藏。其他 CLI 只承诺下一次调用消费。前端测试核对 RoomEvent 的精确字段、活动轮询、表单不被刷新清空、四语言文案，以及所有摘要来自真实 IPC 快照。

真实 CLI 手动验收使用临时工程和低预算，分别执行自动、关键决策与引导发布，至少覆盖一个并行波次、一个 Claude 运行中续问和终态未消费消息。检查决定确实进入下游和 Reviewer 输入、暂停没有模型调用、预算/证据包含续问；人工继续或人工判断不能覆盖后端验证和 Reviewer verdict。

#### Windows 桌面离线回归（不调用已安装的 AI CLI）

在仓库根目录、具备 WebView2、Python Playwright、Node、Rust 和 Tauri 构建环境的 Windows 上执行：

```powershell
npm run tauri -- build --no-bundle
python -B -u src-tauri/tests/workbench_smoke.py src-tauri/target/release/auto-flows.exe src-tauri/target/workbench-qa
```

`workbench_smoke.py` 复用 `desktop_smoke.py` 的隔离数据目录、临时工作区和 WebView2 驱动，使用 rustc 编译 `fixtures/workbench_cli.rs`，在子进程 PATH 前放置三种同名替身并检查解析位置。只运行这个入口；直接运行 `desktop_smoke.py` 是另一组需要实际 CLI 的测试。离线回归不能替代真实 CLI 或安装包验收。

- 从桌面表单发布五节点任务，检查同批 `gates`、选择只填草稿、消息定向、下游 `handoffs`、无用量回执、验证与末行 verdict、历史重开、导出脱敏和新任务草稿。截图保存在指定输出目录。
- 第一次确定性验证故意返回 7，必须没有审核。第二轮不重发决定，检查目标成员、下游与审核收到要求，平行成员没有误收，第二次验证和审核通过。
- 覆盖排队出队、引导等待二次确认停止、正在执行的慢任务保留证据但不再启动下游。Rust 另测加载旧记录、无效提问、完整交接块、收尾写入时序和未消费回执。前端覆盖默认交接图、单成员换模型、分节点草稿及不混用不同轮次证据。

- 关键决策只暂停需要决策的成员。检查 `TEAM_ASK` 只读回答、提问者续做 ID、下游实际摘要、问答导出与费用未知标识。`REWORK_NODES` 只点名文档时复用前后端，Worker 失败时重做该节点及关联下游，验证失败时全组返工。核对 `verified` 与 `review_only`，历史缺证据不得被升级。小窗口检查启动栏不覆盖表单、点击命令预览可定位到可见输入框。

#### 2026-12-14 Windows 候选版验证记录

- 在已授权环境只读检查本机配置和模型目录；Claude、Codex 本地配置可读，Kimi 本机登录不可用。三种已安装 CLI 的 `installed_team_handoff` 使用本地回环模型通过，不代表三账户线上调用成功。Windows `installed_codex_write_probe` 的进程退出 0 但报告系统策略拒绝，写入未获验证；保留原策略，后端将已知拒绝文本按 Worker 失败处理。
- 经授权，临时工程 `live_five_node_interface_design` 使用关键决策模式、1 轮、每阶段 120 秒、0.45 USD / 160,000 已上报 Token 预算。显式选择 Claude 替代文档成员，另承担规划、前端和独立审核；Codex 只读设计接口。工程验证退出 0 且审核通过。已上报 135,647 Token，已知费用 0.389304 USD，费用统计不完整，不能据此断言账单总额。真实模型未验证主动问答，相关协议由离线桌面场景覆盖。本记录不是下次付费调用的授权。

### 5.6 工程发布台验收

默认测试覆盖图连通性、循环与未知节点、分工 JSON、目录穿越、外部 CLI 的真实子进程参数/stdin/home、文件凭证裁剪、节点复制和单次发布。用浏览器检查拖拽、模型编辑、保存重开及窄窗口，四种语言保持相同键集。

本地三种 CLI 均安装后运行以下联测，使用临时工程和回环模拟模型，无需付费凭证：

~~~bash
cargo test --manifest-path src-tauri/Cargo.toml installed_team_handoff -- --ignored --nocapture
~~~

五个节点分别调用 Claude、Claude、Codex、Kimi 和另一个模型的 Claude 审核。前端写文件，后端给出接口契约；文档的验证依赖真实收到契约。第一次验证故意失败，第二次通过并审核。第二项任务在同目录排队，随后触发独立预算上限；未启动执行节点。该测试同时检查导出的证据和节点 home 隔离。

真实账户测试 live_local_team_delivery 另要求明确授权，设置 AUTOFLOWS_LIVE_TEAM=1 后手动运行。只写临时目录，预算为 1 USD、280,000 已上报 Token、1 轮及每阶段 120 秒。套餐实付与未知用量不可从 CLI 估算值推断。

2026-12-11 在 Windows 上运行的实测结果：

| 场景 | 结果 |
| --- | --- |
| 真实五节点协作 | live_five_node_interface_design 使用本机账户和三个实际 CLI。Claude 规划，Codex 设计并交接接口契约，Claude 实现前端，Kimi 写文档，最后 Claude 审核。工程验证命令和 Reviewer PASS 均通过。102,748 个已上报 Token，已知费用 0.25517925 USD，费用和用量统计不完整。 |
| Kimi 本机重新登录 | live_kimi_worker_with_local_login 在隔离 home 中用 kimi-code/kimi-for-coding 写入 status.md，断言实际文件内容通过。该调用未上报费用。登录失效（本机凭证为空）会在发布预检提示对应节点。 |
| Codex 直接修改后端文件 | live_local_team_delivery 的写文件任务在此主机未通过。写入被 Windows 运行时拒绝，系统保留失败证据；独立 installed_codex_write_probe 使用回环模型，复核写文件命令被主机策略拒绝。本轮没有降低权限或把未完成任务标记为通过。 |
| CLI 兼容范围 | 内置 Claude Code 2.1.337、Codex CLI 0.175.0、Kimi Code 2.10.0 均实际调用。Gemini CLI、OpenCode、Aider 未安装，提供可编辑启动预设；通用适配器另用 Node 子进程验证参数、stdin 和独立 home。 |

本机多次测试产生的已知费用小计约 0.7772 USD。该数额包含失败的写文件任务，不等于供应商账单。常规测试不访问真实供应商。

## 6. 证据与版本兼容

### 模型选择验收

检查同名模型跨 CLI 或供应商的隔离，手动 ID、空价、查询失败与旧配置兼容。组件测试覆盖单独保存模型资料、按单价排序，以及把另一连接的模型分配给单个角色。供应商测试用本地 HTTP 服务验证分页、凭证头与 GET 请求。CLI 菜单查询只交换元数据；在已配置三种 CLI 的机器上额外运行以下用例：

~~~bash
cargo test --manifest-path src-tauri/Cargo.toml installed_model_menus -- --ignored --nocapture
~~~

2026-12-11 读取本机 Claude Code 菜单 5 个显式选项、Codex 目录 2 个可见模型、Kimi 配置 6 个模型别名。UI 回归使用这次读取的目录和临时示例工作区，在浏览器验证五个角色分别选型、按备注搜索、资料保存、重开恢复及窄窗口布局。此次未针对各模型逐项发送付费推理请求。

- 修改 `DeliveryRun` 是持久化格式变更。新增字段优先使用 `#[serde(default)]` 以读取旧记录。
- 删除或改名字段前制定迁移策略，不得让全部历史静默消失。
- CLI 升级后核对 `--help` 和 JSON/JSONL 输出；至少保留一组真实脱敏样例作为测试夹具。
- 证据导出可能含代码和路径，测试夹具必须脱敏。

## 7. Definition of Done

一个交付功能只有同时满足以下条件才算完成：

- 需求条目、边界和验收标准已更新。
- 后端规则与前端展示一致，无假进度、假 PASS、假精确成本。
- 错误、超时、空状态和不完整用量可理解。
- 必要测试已添加，全量测试和构建真实执行通过。
- 新 IPC 类型、四语言文案和文档同步。
- 未引入无关依赖、全局配置污染或敏感信息泄露。
- 真实 CLI 验证若未执行，明确说明，不以单元测试替代声明。

## 8. Git 与发布纪律

- 除非用户明确要求，不执行 commit、push、reset、rebase 或发布。
- 不用 Git 清理命令处理陌生文件；先确认是否为未提交工作。
- 交付运行不主动提交或推送用户项目。
- 发布安装包前重新执行全量检查和真实 CLI 手动验收。
- 2.1.0 的权威版本来源为 `package.json`、`package-lock.json`、`src-tauri/Cargo.toml`、`src-tauri/Cargo.lock` 和 `src-tauri/tauri.conf.json`；后端环境信息通过 `env!("CARGO_PKG_VERSION")` 读取 Cargo 版本，不另维护常量。
- Windows x64 内测版运行 `npm run packager`，先编译 Tauri release 程序，再由 `scripts/package-windows.mjs` 调用 `@crabnebula/packager` 生成当前用户安装的 NSIS 向导。读取 Tauri 版本、产品名和标识，核对 npm 版本与二进制架构。产物在 `src-tauri/target/release/packager/<版本>/Auto-flows-<版本>-x64-setup.exe`，终端输出 SHA-256。该命令不安装、不启动、不发布应用。
- 若运行中的应用锁住 release 二进制，不终止进程、不清理旧产物；PowerShell 使用 `$env:CARGO_TARGET_DIR = "target-autoflows-2.1.0"` 后执行同一 Packager 构建，沿用现有 npm/Rust 缓存，产物在对应目标目录的 `release/packager/<版本>/`。
- 构建者只有在 QA 明确确认全量检查与真实任务室验收通过后才打包；未运行的检查必须报告为未运行，不能以文档或版本更新代替 QA。

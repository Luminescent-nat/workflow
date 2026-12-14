# AGENTS.md

## 产品主线

Auto flows 是有验收、有预算、有证据的多 CLI 交付系统。优先维护 Leader → Worker → 确定性验证 → Reviewer → 有限返工闭环。不要重新引入与交付无关的市场、静态角色包或外观定制功能。

## 必读文档

- 需求与边界：`docs/product-requirements.md`
- 架构与协议：`docs/architecture.md`
- 开发与测试：`docs/development.md`

修改状态机、预算、CLI 参数、持久化字段或证据格式时，必须同步上述文档。

## 核心约束

- Rust 后端是业务规则唯一来源；前端不得自行判定验收通过。
- Reviewer 必须明确输出 `DELIVERY_VERDICT: PASS`，否则不能进入 `passed`。
- CLI 未上报 Token/费用时显示未知或不完整，不得当作实际零消耗。
- API Key 不得进入日志、交付 JSON 或导出报告。
- 交付运行只能使用已注册且存在的工作区。
- 每个角色使用独立 CLI home，不修改全局供应商配置。
- 不主动执行用户项目的 commit、push、reset、rebase 或发布。

## 验证命令

```bash
npm test
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
cargo check --manifest-path src-tauri/Cargo.toml
```

完成前真实运行全量检查。真实 CLI 测试会消耗额度并修改文件，只能在临时测试项目、明确预算和用户允许的场景下进行；未执行时必须说明。

## 前端约定

- IPC 类型集中在 `src/ipc.ts`，与 serde 同步。
- 新文案同步 `zh-CN`、`zh-TW`、`en`、`ja`。
- 活跃运行才轮询；输入表单不得被后台刷新重置。
- 长证据受控滚动，危险操作两步确认，异步操作有明确反馈。

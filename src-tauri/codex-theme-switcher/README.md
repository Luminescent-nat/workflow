# Auto flows Theme Switcher

多工具一键换肤引擎。同一套主题包同时驱动两类目标：

- **桌面应用**：基于 Chromium 调试协议（CDP）注入 CSS/JS，**不修改安装文件**，可随时一键还原。
- **CLI 工具**：向终端（Windows Terminal）写入配色方案 + 低透明度立绘背景的独立配置档，文字保持清晰可读。

## 支持的目标（7 个分类）

| 目标 id | 工具 | 类型 | 机制 |
|---|---|---|---|
| `chatgpt-desktop` | ChatGPT 桌面版（原 Codex 桌面版，兼容 `OpenAI.Codex` 旧包名） | 桌面 | CDP 注入 |
| `kimi-work` | Kimi 桌面版 | 桌面 | CDP 注入（通用 CSS） |
| `workbuddy` | WorkBuddy | 桌面 | CDP 注入（通用 CSS） |
| `claude-desktop` | Claude 桌面版 | 桌面 | 检测（未安装时灰显） |
| `claude-code` | Claude Code CLI | CLI | 终端配置档 |
| `codex-cli` | Codex CLI | CLI | 终端配置档 |
| `kimi-cli` | Kimi CLI | CLI | 终端配置档 |

`codex-desktop` 作为 `chatgpt-desktop` 的别名保留，旧脚本与 GUI 调用不受影响。

## CLI 皮肤的可读性设计

终端皮肤以「文字不被遮挡」为硬约束：

- 立绘固定摆放在**右下角**（`backgroundImageAlignment: bottomRight` + `uniformToFill`），主文字区不压图。
- 立绘透明度限制在 0.10–0.20（默认 0.15）。
- 关闭 acrylic/毛玻璃（模糊会损伤文字锐度）。
- 所有终端配色为深色底亮文字，生成时强制校验对比度（WCAG）：前景/背景 ≥ 7.0，ANSI 8 基色/背景 ≥ 4.5，不达标构建失败。
- 每个 CLI×主题生成独立配置档（如「Codex CLI · 原神·雷电将军」），不影响默认终端配置。

应用后在 Windows Terminal 顶部下拉箭头中选择对应配置档打开新标签页即可。macOS 提供 iTerm2 Dynamic Profile 导出（代码级支持，Windows 开发机未实测）；其他终端可用 `--export` 导出配色 JSON + 立绘手动导入。

## 目录结构

```
codex-theme-switcher/
├── dist/                 # TypeScript 编译输出
├── scripts/
│   └── generate-themes.py    # 生成主题 CSS/JS + 终端配色（含对比度校验）
├── src/
│   ├── cli.ts            # 命令行入口
│   ├── daemon.ts         # 注入守护进程
│   ├── core/
│   │   ├── targets/      # 7 个目标适配器 + 注册表
│   │   ├── terminal/     # windows-terminal / iterm2 / export 适配器
│   │   ├── injector.ts   # CDP 连接、注入、验证（含通用注入族）
│   │   ├── themes.ts     # 主题包扫描与加载（含通用 CSS 生成）
│   │   ├── state.ts      # 按目标分层的守护状态
│   │   └── types.ts      # 类型定义
│   └── gui/              # （预留）独立 GUI
└── themes/               # 主题包目录（default、5 款原神角色、midnight-pro）
```

## 安装

在 `E:\workflow` 中已经内置本工具。单独使用：

```bash
cd codex-theme-switcher
npm install
npm run build
```

## CLI 用法

```bash
# 列出全部目标及检测状态（安装情况、当前皮肤）
node dist/cli.js targets

# 列出所有主题（可按目标过滤）
node dist/cli.js list [--target codex-cli]

# 应用主题到桌面应用（自动启动并注入）
node dist/cli.js apply genshin-raiden --target chatgpt-desktop --restart-if-needed

# 应用主题到 CLI（写入 Windows Terminal 配置档）
node dist/cli.js apply genshin-raiden --target codex-cli

# 导出配色文件（供任意终端手动导入）
node dist/cli.js apply genshin-raiden --target kimi-cli --export C:\Users\You\Desktop\theme-export

# 验证当前目标的主题
node dist/cli.js verify --target chatgpt-desktop

# 恢复默认（桌面：移除注入并还原配置；CLI：移除生成的配置档）
node dist/cli.js remove --target codex-cli
```

不带 `--target` 时默认 `chatgpt-desktop`（向后兼容旧用法）。

## auto-flows GUI 用法

1. 打开 auto-flows 应用
2. 在左侧导航点击 **皮肤管理**
3. 顶部分类标签选择目标工具（灰点 = 未安装，紫点 = 已应用皮肤）
4. 选择主题，点击 **应用皮肤**；CLI 工具还可以 **导出配色文件**
5. 需要恢复时点击 **恢复默认**

## 主题包格式

```jsonc
// themes/<id>/theme.json
{
  "id": "genshin-raiden",
  "name": "原神 · 雷电将军",
  "description": "...",
  "preview": { "accent": "#a855f7", "surface": "#faf5ff", "ink": "#2e1065" },
  "desktop": { /* 桌面应用配色（config 补丁 + CSS 变量） */ },
  "terminal": {
    "scheme": { "background": "#3a3a3b", "foreground": "...", "...": "完整 16 色" },
    "backgroundImage": "art.png",
    "backgroundImageOpacity": 0.15,
    "backgroundImageAlignment": "bottomRight"
  }
}
```

每个主题目录可放置 `art.png` 作为立绘（推荐横图 1200×600 以上，人物主体偏右）；无 `art.png` 时桌面用渐变背景、终端只写配色。

## 开发新主题

1. 在 `themes/` 下新建目录，创建 `theme.json` 填写名称、描述、`preview`/`desktop` 配色
2. 运行 `python scripts/generate-themes.py` 自动生成 `theme.css`、`inject.js` 与 `terminal` 配色段（含对比度校验，不达标会报错）
3. `node dist/cli.js apply <id> --target <target>` 验证

## 安全说明

- 不修改任何桌面应用的安装文件；CDP 注入的装饰层全部 `pointer-events: none`
- 首次应用前自动备份对应配置（如 `~/.codex/config.toml`、Windows Terminal `settings.json` 备份到 `%LOCALAPPDATA%\CodexThemeSwitcher\backups\`）
- 恢复默认时还原配置并移除注入的 DOM/CSS；CLI 恢复只移除本工具生成的配置档，不影响用户其他终端配置

## 故障排除

| 问题 | 解决 |
|------|------|
| 桌面应用无法自动启动 | 手动以 `--remote-debugging-port=<port>` 启动后用 `--port` 重新应用 |
| 应用已运行但无调试端口 | 关闭应用后加 `--restart-if-needed` 重新应用 |
| 应用后无效果 | 确认应用已以调试模式启动，查看 `%LOCALAPPDATA%\CodexThemeSwitcher\injector-error.log` |
| CLI 配置档未出现 | 确认使用 Windows Terminal；其他终端用 `--export` 导出后手动导入 |
| 更新应用后主题失效 | 重新运行 `apply` 即可 |

## 版权说明

默认主题使用角色配色灵感的抽象渐变与占位装饰，避免直接使用原神官方素材。用户可自行替换 `art.png` 为个人喜欢的图片。

//! 全平台配置路径解析。Windows 优先;路径基于用户主目录。
//! Claude 主目录可被 CLAUDE_CONFIG_DIR 重定向,Codex 可被 CODEX_HOME 重定向(隔离用),
//! Kimi Code 主目录可被 KIMI_CODE_HOME 重定向。

use std::path::PathBuf;

pub fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

// ---- 应用数据根 ----
/// 应用数据根目录(最终根,config.json、deliveries、logs 等都在其下)。
///
/// 发布冒烟测试可用进程环境变量 AUTOFLOWS_DATA_DIR 整体重定向临时 profile:
/// 值非空且为绝对路径时原样作为最终根,不再追加 auto-flows。覆盖值直接用
/// std::env::var_os 读取——Windows 上 dirs::data_dir 可能走 SHGetKnownFolderPath
/// 而非 APPDATA 环境变量,不能依赖它感知该覆盖。已设置但为空、非绝对路径或
/// 目录创建失败时返回错误(fail closed),绝不回退打开真实用户 profile;
/// 未设置时保持默认 dirs::data_dir()/auto-flows,创建失败的容忍度与原行为一致。
pub fn app_data_dir() -> Result<PathBuf, String> {
    if let Some(raw) = std::env::var_os("AUTOFLOWS_DATA_DIR") {
        if raw.is_empty() {
            return Err("AUTOFLOWS_DATA_DIR 已设置但为空,拒绝回退到真实用户配置目录".into());
        }
        let dir = PathBuf::from(raw);
        if !dir.is_absolute() {
            return Err(format!(
                "AUTOFLOWS_DATA_DIR 必须是绝对路径,实际为:{}",
                dir.display()
            ));
        }
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("无法创建 AUTOFLOWS_DATA_DIR 目录 {}:{e}", dir.display()))?;
        return Ok(dir);
    }
    let dir = dirs::data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("auto-flows");
    let _ = std::fs::create_dir_all(&dir);
    Ok(dir)
}

// ---- Claude Code ----
pub fn claude_dir() -> PathBuf {
    home().join(".claude")
}
pub fn claude_settings() -> PathBuf {
    claude_dir().join("settings.json")
}
pub fn claude_json() -> PathBuf {
    home().join(".claude.json")
}
pub fn claude_skills_dir() -> PathBuf {
    claude_dir().join("skills")
}
pub fn claude_agents_dir() -> PathBuf {
    claude_dir().join("agents")
}
pub fn claude_commands_dir() -> PathBuf {
    claude_dir().join("commands")
}
pub fn claude_projects_dir() -> PathBuf {
    claude_dir().join("projects")
}

/// Claude 桌面版 MCP 配置(Windows: %APPDATA%/Claude/claude_desktop_config.json)
pub fn claude_desktop_config() -> Option<PathBuf> {
    dirs::config_dir().map(|c| c.join("Claude").join("claude_desktop_config.json"))
}

// ---- Codex ----
pub fn codex_dir() -> PathBuf {
    home().join(".codex")
}
pub fn codex_config() -> PathBuf {
    codex_dir().join("config.toml")
}
pub fn codex_auth() -> PathBuf {
    codex_dir().join("auth.json")
}
pub fn codex_prompts_dir() -> PathBuf {
    codex_dir().join("prompts")
}
pub fn codex_sessions_dir() -> PathBuf {
    codex_dir().join("sessions")
}

// ---- Kimi Code CLI ----
/// Kimi 数据根:默认 ~/.kimi-code,可被 KIMI_CODE_HOME 整体重定向(工作区隔离用)。
pub fn kimi_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("KIMI_CODE_HOME") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    home().join(".kimi-code")
}
pub fn kimi_config_toml() -> PathBuf {
    kimi_dir().join("config.toml")
}
pub fn kimi_skills_dir() -> PathBuf {
    kimi_dir().join("skills")
}
pub fn kimi_mcp_json() -> PathBuf {
    kimi_dir().join("mcp.json")
}
pub fn kimi_sessions_dir() -> PathBuf {
    kimi_dir().join("sessions")
}
pub fn kimi_session_index() -> PathBuf {
    kimi_sessions_dir().join("session_index.jsonl")
}

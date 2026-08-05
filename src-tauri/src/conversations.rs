//! 功能9:会话列举 / 导出 Markdown(思考内容可选)/ 删除(删除前快照备份)。
//! 来源经 ConversationSource 适配器注册(sources() / find_source(),未知 id 显式报错):
//!   - Claude :<config_dir>/projects/<编码路径>/<session>.jsonl(行 type=user/assistant,message.content)
//!   - Codex  :<codex_home>/sessions/**/rollout-*.jsonl(行 type=response_item,payload.type=message/reasoning/function_call)
//!   - Kimi   :<kimi_home>/sessions/<workDirKey>/<sessionId>/(索引 session_index.jsonl,
//!             会话目录含 state.json 与 agents/main/wire.jsonl,逐行防御式解析)
//!   - Gemini :~/.gemini/tmp/**/chats/*.json(防御式解析:顶层数组或 messages/history/conversation 字段)
//!   - ChatGPT:<data_dir>/imports/chatgpt/*.md(import_chatgpt 从官方导出包 conversations.json 导入)

use std::io::BufRead;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::{paths, snapshots, util};

#[derive(Serialize)]
pub struct SessionInfo {
    pub id: String,
    pub path: String,
    pub title: String,
    pub project: String,
    pub modified: String,
    pub size: u64,
    pub tool: String,
    /// 该对话的工作目录(从会话文件的 cwd 字段读取),用作导出时默认目录
    pub cwd: Option<String>,
}

fn fmt_time(t: std::time::SystemTime) -> String {
    let dt: chrono::DateTime<chrono::Local> = t.into();
    dt.format("%Y-%m-%d %H:%M").to_string()
}

/// 递归查找 JSON 中第一个非空 cwd 字符串。
fn find_cwd(v: &Value) -> Option<String> {
    match v {
        Value::Object(m) => {
            if let Some(Value::String(s)) = m.get("cwd") {
                if !s.trim().is_empty() {
                    return Some(s.clone());
                }
            }
            for val in m.values() {
                if let Some(r) = find_cwd(val) {
                    return Some(r);
                }
            }
            None
        }
        Value::Array(a) => a.iter().find_map(find_cwd),
        _ => None,
    }
}

/// 从会话文件前若干行提取工作目录(Claude 顶层 cwd / Codex session_meta/turn_context 内嵌 cwd)。
fn extract_cwd(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    for line in std::io::BufReader::new(file)
        .lines()
        .map_while(Result::ok)
        .take(60)
    {
        if line.trim().is_empty() {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(&line) {
            if let Some(c) = find_cwd(&v) {
                return Some(c);
            }
        }
    }
    None
}

fn cap(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let t: String = s.chars().take(n).collect();
        format!("{}…(已截断)", t)
    }
}

fn meta(path: &Path) -> (u64, String) {
    let m = path.metadata().ok();
    let size = m.as_ref().map(|x| x.len()).unwrap_or(0);
    let modified = m.and_then(|x| x.modified().ok()).map(fmt_time).unwrap_or_default();
    (size, modified)
}

// ============ 来源适配器 ============

/// 会话来源适配器。新来源实现本 trait 并注册进 sources() 后,
/// list/export/preview/delete 命令与会话路径白名单自动生效。
pub trait ConversationSource {
    /// 稳定标识(前端 tool 参数)。
    fn id(&self) -> &'static str;
    /// 显示名(前端直接使用,不做 i18n)。
    fn name(&self) -> &'static str;
    /// 全局(非工作区)会话根目录;部分来源基于应用数据目录,故传入 data_dir。
    fn default_base(&self, data_dir: &Path) -> PathBuf;
    /// 工作区隔离目录名(<project>/.aiconsole/<name>);不支持工作区的来源为 None。
    fn workspace_dir_name(&self) -> Option<&'static str>;
    /// 列举 base 下的会话。
    fn list(&self, base: &Path) -> Vec<SessionInfo>;
    /// 渲染完整 Markdown 文档(导出头部由来源自行决定;导入型来源直接返回文件内容)。
    fn build_md(&self, path: &Path, include_thinking: bool) -> Result<String, String>;
    /// 会话文件白名单根(删除/导出/预览允许触达的范围)。默认同 default_base;
    /// 会话只存在于某个子目录的来源应覆盖本方法以收窄范围。
    fn session_scope(&self, data_dir: &Path) -> PathBuf {
        self.default_base(data_dir)
    }
}

/// 前端展示的来源信息。
#[derive(Serialize)]
pub struct ConversationSourceInfo {
    pub id: String,
    pub name: String,
    pub workspace_dir_name: Option<String>,
}

// ============ Claude ============

fn claude_first_user_text(path: &Path) -> String {
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(_) => return String::new(),
    };
    for line in std::io::BufReader::new(file).lines().map_while(Result::ok) {
        if line.trim().is_empty() {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(&line) {
            if v.get("type").and_then(|x| x.as_str()) == Some("user") {
                if let Some(s) = v
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .and_then(|c| c.as_str())
                {
                    let t: String = s.trim().chars().take(60).collect();
                    if !t.is_empty() {
                        return t;
                    }
                }
            }
        }
    }
    String::new()
}

fn list_claude(base: &Path) -> Vec<SessionInfo> {
    let projects = base.join("projects");
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&projects) {
        for proj in rd.flatten() {
            if !proj.path().is_dir() {
                continue;
            }
            let project_name = proj.file_name().to_string_lossy().to_string();
            if let Ok(files) = std::fs::read_dir(proj.path()) {
                for f in files.flatten() {
                    let p = f.path();
                    if p.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                        continue;
                    }
                    let (size, modified) = meta(&p);
                    let id = p
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let mut title = claude_first_user_text(&p);
                    if title.is_empty() {
                        title = id.clone();
                    }
                    out.push(SessionInfo {
                        id,
                        path: p.to_string_lossy().to_string(),
                        title,
                        project: project_name.clone(),
                        modified,
                        size,
                        tool: "claude".into(),
                        cwd: extract_cwd(&p),
                    });
                }
            }
        }
    }
    out
}

fn tool_result_text(c: Option<&Value>) -> String {
    match c {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|b| b.get("text").and_then(|x| x.as_str()))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn render_claude_message(md: &mut String, role: &str, v: &Value, include_thinking: bool) {
    let content = match v.get("message").and_then(|m| m.get("content")) {
        Some(c) => c,
        None => return,
    };
    let mut body = String::new();
    if let Some(s) = content.as_str() {
        body.push_str(s);
    } else if let Some(arr) = content.as_array() {
        for b in arr {
            match b.get("type").and_then(|x| x.as_str()).unwrap_or("") {
                "text" => {
                    if let Some(t) = b.get("text").and_then(|x| x.as_str()) {
                        body.push_str(t);
                        body.push_str("\n\n");
                    }
                }
                "thinking" => {
                    if include_thinking {
                        if let Some(t) = b.get("thinking").and_then(|x| x.as_str()) {
                            body.push_str("> 💭 思考\n>\n");
                            for line in t.lines() {
                                body.push_str("> ");
                                body.push_str(line);
                                body.push('\n');
                            }
                            body.push('\n');
                        }
                    }
                }
                "tool_use" => {
                    let name = b.get("name").and_then(|x| x.as_str()).unwrap_or("");
                    let input = b
                        .get("input")
                        .map(|i| serde_json::to_string_pretty(i).unwrap_or_default())
                        .unwrap_or_default();
                    body.push_str(&format!(
                        "<details><summary>工具调用: {}</summary>\n\n```json\n{}\n```\n</details>\n\n",
                        name,
                        cap(&input, 2000)
                    ));
                }
                "tool_result" => {
                    body.push_str(&format!(
                        "<details><summary>工具结果</summary>\n\n```\n{}\n```\n</details>\n\n",
                        cap(&tool_result_text(b.get("content")), 3000)
                    ));
                }
                _ => {}
            }
        }
    }
    let body = body.trim();
    if !body.is_empty() {
        md.push_str(&format!("## {}\n\n{}\n\n", role, body));
    }
}

fn build_md_claude(path: &Path, include_thinking: bool) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut md = String::new();
    for line in std::io::BufReader::new(file).lines().map_while(Result::ok) {
        if line.trim().is_empty() {
            continue;
        }
        let v: Value = match serde_json::from_str(&line) {
            Ok(x) => x,
            Err(_) => continue,
        };
        match v.get("type").and_then(|x| x.as_str()).unwrap_or("") {
            "user" => render_claude_message(&mut md, "用户", &v, include_thinking),
            "assistant" => render_claude_message(&mut md, "助手", &v, include_thinking),
            _ => {}
        }
    }
    Ok(md)
}

// ============ Codex ============

fn collect_rollouts(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                collect_rollouts(&p, out);
            } else if p.extension().and_then(|x| x.to_str()) == Some("jsonl") {
                if let Some(n) = p.file_name().and_then(|x| x.to_str()) {
                    if n.starts_with("rollout-") {
                        out.push(p);
                    }
                }
            }
        }
    }
}

/// 从 codex content 块数组取文本(input_text / output_text / text)。
fn codex_block_text(content: &Value) -> String {
    let mut s = String::new();
    if let Some(arr) = content.as_array() {
        for b in arr {
            match b.get("type").and_then(|x| x.as_str()).unwrap_or("") {
                "input_text" | "output_text" | "text" | "summary_text" | "reasoning_text" => {
                    if let Some(t) = b.get("text").and_then(|x| x.as_str()) {
                        s.push_str(t);
                        s.push('\n');
                    }
                }
                _ => {}
            }
        }
    } else if let Some(t) = content.as_str() {
        s.push_str(t);
    }
    s.trim().to_string()
}

fn codex_first_user_text(path: &Path) -> String {
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(_) => return String::new(),
    };
    for line in std::io::BufReader::new(file).lines().map_while(Result::ok) {
        if line.trim().is_empty() {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(&line) {
            if v.get("type").and_then(|x| x.as_str()) == Some("response_item") {
                let pl = v.get("payload");
                let is_msg = pl.and_then(|p| p.get("type")).and_then(|x| x.as_str()) == Some("message");
                let role = pl.and_then(|p| p.get("role")).and_then(|x| x.as_str()).unwrap_or("");
                if is_msg && role == "user" {
                    if let Some(c) = pl.and_then(|p| p.get("content")) {
                        let t: String = codex_block_text(c).chars().take(60).collect();
                        if !t.is_empty() {
                            return t;
                        }
                    }
                }
            }
        }
    }
    String::new()
}

fn list_codex(base: &Path) -> Vec<SessionInfo> {
    let sessions = base.join("sessions");
    let mut files = Vec::new();
    collect_rollouts(&sessions, &mut files);
    let mut out = Vec::new();
    for p in files {
        let (size, modified) = meta(&p);
        let id = p
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let mut title = codex_first_user_text(&p);
        if title.is_empty() {
            title = id.clone();
        }
        out.push(SessionInfo {
            id,
            path: p.to_string_lossy().to_string(),
            title,
            project: "codex".into(),
            modified,
            size,
            tool: "codex".into(),
            cwd: extract_cwd(&p),
        });
    }
    out
}

fn build_md_codex(path: &Path, include_thinking: bool) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut md = String::new();
    for line in std::io::BufReader::new(file).lines().map_while(Result::ok) {
        if line.trim().is_empty() {
            continue;
        }
        let v: Value = match serde_json::from_str(&line) {
            Ok(x) => x,
            Err(_) => continue,
        };
        if v.get("type").and_then(|x| x.as_str()) != Some("response_item") {
            continue;
        }
        let pl = match v.get("payload") {
            Some(p) => p,
            None => continue,
        };
        match pl.get("type").and_then(|x| x.as_str()).unwrap_or("") {
            "message" => {
                let role = pl.get("role").and_then(|x| x.as_str()).unwrap_or("");
                let label = match role {
                    "user" => "用户",
                    "assistant" => "助手",
                    _ => continue, // 跳过 developer / system 指令
                };
                if let Some(c) = pl.get("content") {
                    let body = codex_block_text(c);
                    if !body.is_empty() {
                        md.push_str(&format!("## {}\n\n{}\n\n", label, body));
                    }
                }
            }
            "reasoning" => {
                if include_thinking {
                    let text = pl
                        .get("content")
                        .map(codex_block_text)
                        .filter(|s| !s.is_empty())
                        .or_else(|| pl.get("summary").map(codex_block_text))
                        .unwrap_or_default();
                    if !text.is_empty() {
                        md.push_str("> 💭 思考\n>\n");
                        for line in text.lines() {
                            md.push_str("> ");
                            md.push_str(line);
                            md.push('\n');
                        }
                        md.push('\n');
                    }
                }
            }
            "function_call" => {
                let name = pl.get("name").and_then(|x| x.as_str()).unwrap_or("");
                let args = pl.get("arguments").and_then(|x| x.as_str()).unwrap_or("");
                md.push_str(&format!(
                    "<details><summary>工具调用: {}</summary>\n\n```\n{}\n```\n</details>\n\n",
                    name,
                    cap(args, 2000)
                ));
            }
            "function_call_output" => {
                let out = pl
                    .get("output")
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| tool_result_text(pl.get("output")));
                md.push_str(&format!(
                    "<details><summary>工具结果</summary>\n\n```\n{}\n```\n</details>\n\n",
                    cap(&out, 3000)
                ));
            }
            _ => {}
        }
    }
    Ok(md)
}

// ============ Kimi Code CLI ============

/// 在 sessions 目录下按 sessionId 查找会话目录(sessions/<workDirKey>/<sessionId>)。
fn kimi_find_session_dir(sessions: &Path, id: &str) -> Option<PathBuf> {
    let rd = std::fs::read_dir(sessions).ok()?;
    for wd in rd.flatten() {
        let candidate = wd.path().join(id);
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    None
}

/// 读取会话目录的 state.json,返回 (title, last_prompt)。字段不确定,防御式解析。
fn kimi_state(dir: &Path) -> (String, String) {
    let Ok(v) = serde_json::from_slice::<Value>(
        &std::fs::read(dir.join("state.json")).unwrap_or_default(),
    ) else {
        return (String::new(), String::new());
    };
    let pick = |keys: &[&str]| -> String {
        for k in keys {
            if let Some(s) = v.get(k).and_then(|x| x.as_str()) {
                let s = s.trim();
                if !s.is_empty() {
                    return s.to_string();
                }
            }
        }
        String::new()
    };
    (pick(&["title", "name"]), pick(&["lastPrompt", "last_prompt"]))
}

fn list_kimi(base: &Path) -> Vec<SessionInfo> {
    let sessions = base.join("sessions");
    // (id, 会话目录, workDir)
    let mut found: Vec<(String, PathBuf, Option<String>)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    // 1) 索引 session_index.jsonl(每行 JSON:sessionId/sessionDir/workDir)
    if let Ok(text) = std::fs::read_to_string(sessions.join("session_index.jsonl")) {
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let Some(id) = v
                .get("sessionId")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string())
            else {
                continue;
            };
            let work_dir = v
                .get("workDir")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string());
            let dir = v
                .get("sessionDir")
                .and_then(|x| x.as_str())
                .map(|s| {
                    let p = PathBuf::from(s);
                    if p.is_absolute() {
                        p
                    } else {
                        sessions.join(s)
                    }
                })
                .filter(|p| p.is_dir())
                .or_else(|| kimi_find_session_dir(&sessions, &id));
            if let Some(d) = dir {
                if seen.insert(id.clone()) {
                    found.push((id, d, work_dir));
                }
            }
        }
    }
    // 2) 兜底扫描 sessions/<workDirKey>/<sessionId>/(索引缺失时仍能列出)
    if let Ok(rd) = std::fs::read_dir(&sessions) {
        for wd in rd.flatten() {
            if !wd.path().is_dir() {
                continue;
            }
            if let Ok(rd2) = std::fs::read_dir(wd.path()) {
                for se in rd2.flatten() {
                    let p = se.path();
                    if !p.is_dir() {
                        continue;
                    }
                    let id = se.file_name().to_string_lossy().to_string();
                    if seen.insert(id.clone()) {
                        found.push((id, p, None));
                    }
                }
            }
        }
    }

    let mut out = Vec::new();
    for (id, dir, work_dir) in found {
        let (title, last_prompt) = kimi_state(&dir);
        let (size, modified) = meta(&dir.join("state.json"));
        let title = if !title.is_empty() {
            title
        } else if !last_prompt.is_empty() {
            last_prompt.chars().take(60).collect()
        } else {
            id.clone()
        };
        out.push(SessionInfo {
            id,
            path: dir.to_string_lossy().to_string(),
            title,
            project: work_dir.clone().unwrap_or_else(|| "kimi".into()),
            modified,
            size,
            tool: "kimi".into(),
            cwd: work_dir,
        });
    }
    out
}

/// wire.jsonl 路径:传入会话目录时拼 agents/main/wire.jsonl,否则按传入文件处理。
fn kimi_wire_path(path: &Path) -> PathBuf {
    if path.is_dir() {
        path.join("agents").join("main").join("wire.jsonl")
    } else {
        path.to_path_buf()
    }
}

/// wire.jsonl 一行的角色:user / assistant 之外一律跳过。
fn kimi_role_label(v: &Value) -> Option<&'static str> {
    let role = v
        .get("role")
        .and_then(|x| x.as_str())
        .or_else(|| v.get("message").and_then(|m| m.get("role")).and_then(|x| x.as_str()))
        .or_else(|| v.get("type").and_then(|x| x.as_str()))?;
    match role {
        "user" => Some("用户"),
        "assistant" => Some("助手"),
        _ => None,
    }
}

/// content 形态兜底:字符串 / 块数组(块带 text 或本身是字符串)/ 带 text 的对象。
fn kimi_content_text(c: &Value) -> String {
    match c {
        Value::String(s) => s.clone(),
        Value::Array(arr) => arr
            .iter()
            .filter_map(|b| b.get("text").and_then(|x| x.as_str()).or_else(|| b.as_str()))
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Object(_) => c
            .get("text")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        _ => String::new(),
    }
}

/// 从一行 JSON 提取文本:依次尝试 message.content / content / message.text / text。
fn kimi_line_text(v: &Value) -> String {
    let candidates = [
        v.get("message").and_then(|m| m.get("content")),
        v.get("content"),
        v.get("message").and_then(|m| m.get("text")),
        v.get("text"),
    ];
    for c in candidates.into_iter().flatten() {
        let t = kimi_content_text(c);
        if !t.trim().is_empty() {
            return t.trim().to_string();
        }
    }
    String::new()
}

fn build_md_kimi(path: &Path, _include_thinking: bool) -> Result<String, String> {
    let wire = kimi_wire_path(path);
    let file = std::fs::File::open(&wire).map_err(|e| e.to_string())?;
    let mut md = String::new();
    for line in std::io::BufReader::new(file).lines().map_while(Result::ok) {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let v: Value = match serde_json::from_str(line) {
            Ok(x) => x,
            Err(_) => continue, // 解析不了的行跳过,绝不 panic
        };
        let Some(label) = kimi_role_label(&v) else {
            continue;
        };
        let text = kimi_line_text(&v);
        if !text.is_empty() {
            md.push_str(&format!("## {}\n\n{}\n\n", label, text));
        }
    }
    Ok(md)
}

// ============ Gemini CLI ============

/// 递归收集 <dir> 下所有位于 chats 目录中的 *.json。
fn collect_gemini_chats(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                collect_gemini_chats(&p, out);
            } else if p.extension().and_then(|x| x.to_str()) == Some("json") {
                let in_chats = p
                    .parent()
                    .and_then(|d| d.file_name())
                    .and_then(|n| n.to_str())
                    == Some("chats");
                if in_chats {
                    out.push(p);
                }
            }
        }
    }
}

/// 顶层接受消息数组,或含 messages/history/conversation 数组字段的对象。
fn gemini_messages(v: &Value) -> Option<&Vec<Value>> {
    if let Some(a) = v.as_array() {
        return Some(a);
    }
    for k in ["messages", "history", "conversation"] {
        if let Some(a) = v.get(k).and_then(|x| x.as_array()) {
            return Some(a);
        }
    }
    None
}

/// 消息角色:role / author / type 任一字符串字段(model、gemini 归助手)。
fn gemini_role(m: &Value) -> &str {
    for k in ["role", "author", "type"] {
        if let Some(s) = m.get(k).and_then(|x| x.as_str()) {
            return s;
        }
    }
    ""
}

/// 提取消息正文与思考:parts[].text(thought=true 进思考)、字符串 content、或 .text。
fn gemini_message_text(m: &Value) -> (String, Vec<String>) {
    let mut text = String::new();
    let mut thoughts = Vec::new();
    let parts = m
        .get("parts")
        .and_then(|p| p.as_array())
        .or_else(|| {
            m.get("content")
                .and_then(|c| c.get("parts"))
                .and_then(|p| p.as_array())
        });
    if let Some(parts) = parts {
        for p in parts {
            let Some(t) = p.get("text").and_then(|x| x.as_str()) else {
                continue;
            };
            if t.trim().is_empty() {
                continue;
            }
            if p.get("thought").and_then(|x| x.as_bool()).unwrap_or(false) {
                thoughts.push(t.to_string());
            } else {
                text.push_str(t);
                text.push('\n');
            }
        }
    }
    if text.is_empty() {
        if let Some(s) = m.get("content").and_then(|c| c.as_str()) {
            text = s.to_string();
        } else if let Some(s) = m.get("text").and_then(|x| x.as_str()) {
            text = s.to_string();
        }
    }
    (text.trim().to_string(), thoughts)
}

fn gemini_first_user_text(path: &Path) -> String {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(_) => return String::new(),
    };
    let v: Value = match serde_json::from_slice(&bytes) {
        Ok(x) => x,
        Err(_) => return String::new(),
    };
    if let Some(msgs) = gemini_messages(&v) {
        for m in msgs {
            if gemini_role(m) == "user" {
                let (text, _) = gemini_message_text(m);
                let t: String = text.trim().chars().take(60).collect();
                if !t.is_empty() {
                    return t;
                }
            }
        }
    }
    String::new()
}

fn list_gemini(base: &Path) -> Vec<SessionInfo> {
    let mut files = Vec::new();
    collect_gemini_chats(&base.join("tmp"), &mut files);
    let mut out = Vec::new();
    for p in files {
        let (size, modified) = meta(&p);
        let id = p
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let mut title = gemini_first_user_text(&p);
        if title.is_empty() {
            title = id.clone();
        }
        out.push(SessionInfo {
            id,
            path: p.to_string_lossy().to_string(),
            title,
            project: "gemini".into(),
            modified,
            size,
            tool: "gemini".into(),
            cwd: None,
        });
    }
    out
}

fn render_thinking_block(md: &mut String, text: &str) {
    md.push_str("> 💭 思考\n>\n");
    for line in text.lines() {
        md.push_str("> ");
        md.push_str(line);
        md.push('\n');
    }
    md.push('\n');
}

fn build_md_gemini(path: &Path, include_thinking: bool) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let mut md = String::new();
    let Some(msgs) = gemini_messages(&v) else {
        return Ok(md);
    };
    for m in msgs {
        let label = match gemini_role(m) {
            "user" => "用户",
            "model" | "gemini" | "assistant" => "助手",
            _ => continue,
        };
        let (text, thoughts) = gemini_message_text(m);
        if include_thinking {
            for t in &thoughts {
                render_thinking_block(&mut md, t);
            }
        }
        if !text.is_empty() {
            md.push_str(&format!("## {}\n\n{}\n\n", label, text));
        }
    }
    Ok(md)
}

// ============ ChatGPT(官方导出导入) ============

/// 从 ChatGPT mapping 节点提取有效消息:(role, 文本, create_time)。
fn chatgpt_node_message(node: &Value) -> Option<(String, String, f64)> {
    let msg = node.get("message")?;
    if msg.is_null() {
        return None;
    }
    let role = msg
        .get("author")
        .and_then(|a| a.get("role"))
        .and_then(|r| r.as_str())?;
    if role != "user" && role != "assistant" {
        return None;
    }
    let content = msg.get("content")?;
    if content.get("content_type").and_then(|c| c.as_str()) != Some("text") {
        return None;
    }
    let text = content
        .get("parts")
        .and_then(|p| p.as_array())
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| p.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    let text = text.trim().to_string();
    if text.is_empty() {
        return None;
    }
    let create_time = msg.get("create_time").and_then(|c| c.as_f64()).unwrap_or(0.0);
    Some((role.to_string(), text, create_time))
}

/// 重建主分支消息序列:优先从 current_node 沿 parent 回溯再反转;
/// 失败则按 create_time 排序全部有效消息兜底。
fn chatgpt_main_branch(conv: &Value) -> Vec<(String, String, f64)> {
    let Some(mapping) = conv.get("mapping").and_then(|m| m.as_object()) else {
        return Vec::new();
    };
    let mut branch = Vec::new();
    let mut visited = std::collections::HashSet::new();
    let mut cur = conv
        .get("current_node")
        .and_then(|c| c.as_str())
        .map(|s| s.to_string());
    while let Some(id) = cur {
        if !visited.insert(id.clone()) {
            break;
        }
        let Some(node) = mapping.get(&id) else {
            break;
        };
        if let Some(m) = chatgpt_node_message(node) {
            branch.push(m);
        }
        cur = node
            .get("parent")
            .and_then(|p| p.as_str())
            .map(|s| s.to_string());
    }
    branch.reverse();
    if !branch.is_empty() {
        return branch;
    }
    let mut all: Vec<_> = mapping.values().filter_map(chatgpt_node_message).collect();
    all.sort_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal));
    all
}

/// 文件名安全化:替换 Windows 非法字符并截断。
fn safe_file_stem(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| if "\\/:*?\"<>|\r\n".contains(c) { '_' } else { c })
        .take(40)
        .collect();
    cleaned.trim().trim_end_matches('.').to_string()
}

/// 导入 ChatGPT 官方数据导出(解压后的 conversations.json),渲染为 Markdown
/// 写入 <data_dir>/imports/chatgpt/<id或slug>.md(同 id 重复导入覆盖),返回导入条数。
pub fn import_chatgpt(data_dir: &Path, src_path: &str) -> Result<usize, String> {
    let bytes = std::fs::read(src_path).map_err(|e| format!("无法读取 {}: {}", src_path, e))?;
    let v: Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("conversations.json 解析失败: {}", e))?;
    let arr = v
        .as_array()
        .ok_or_else(|| "conversations.json 顶层应为数组".to_string())?;
    let out_dir = data_dir.join("imports").join("chatgpt");
    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    let mut count = 0;
    for (i, conv) in arr.iter().enumerate() {
        let msgs = chatgpt_main_branch(conv);
        if msgs.is_empty() {
            continue;
        }
        let title = conv
            .get("title")
            .and_then(|t| t.as_str())
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "ChatGPT 会话".to_string());
        let mut md = format!("# {}\n\n", title);
        for (role, text, _) in &msgs {
            let label = if role == "user" { "用户" } else { "助手" };
            md.push_str(&format!("## {}\n\n{}\n\n", label, text));
        }
        let stem = conv
            .get("id")
            .and_then(|x| x.as_str())
            .map(safe_file_stem)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                let slug = safe_file_stem(&title);
                if slug.is_empty() {
                    format!("conversation-{}", i)
                } else {
                    slug
                }
            });
        util::atomic_write(&out_dir.join(format!("{}.md", stem)), md.as_bytes())?;
        count += 1;
    }
    Ok(count)
}

/// 读取 Markdown 文件首个 `# ` 标题。
fn md_file_title(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    for line in std::io::BufReader::new(file).lines().map_while(Result::ok).take(20) {
        if let Some(h) = line.trim().strip_prefix("# ") {
            let h = h.trim();
            if !h.is_empty() {
                return Some(h.to_string());
            }
        }
    }
    None
}

fn list_chatgpt(base: &Path) -> Vec<SessionInfo> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(base) {
        for f in rd.flatten() {
            let p = f.path();
            if p.extension().and_then(|e| e.to_str()) != Some("md") {
                continue;
            }
            let (size, modified) = meta(&p);
            let id = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let title = md_file_title(&p).unwrap_or_else(|| id.clone());
            out.push(SessionInfo {
                id,
                path: p.to_string_lossy().to_string(),
                title,
                project: "chatgpt".into(),
                modified,
                size,
                tool: "chatgpt".into(),
                cwd: None,
            });
        }
    }
    out
}

// ============ 来源注册表 / 对外接口 ============

struct ClaudeSource;
struct CodexSource;
struct KimiSource;
struct GeminiSource;
struct ChatGptSource;

/// 导出头部:文件路径来源行。
fn export_header(path: &Path) -> String {
    format!("# 对话导出\n\n> 来源:`{}`\n\n", path.to_string_lossy())
}

impl ConversationSource for ClaudeSource {
    fn id(&self) -> &'static str {
        "claude"
    }
    fn name(&self) -> &'static str {
        "Claude"
    }
    fn default_base(&self, _data_dir: &Path) -> PathBuf {
        paths::claude_dir()
    }
    fn workspace_dir_name(&self) -> Option<&'static str> {
        Some("claude-home")
    }
    fn list(&self, base: &Path) -> Vec<SessionInfo> {
        list_claude(base)
    }
    fn build_md(&self, path: &Path, include_thinking: bool) -> Result<String, String> {
        Ok(format!(
            "{}{}",
            export_header(path),
            build_md_claude(path, include_thinking)?
        ))
    }
    fn session_scope(&self, _data_dir: &Path) -> PathBuf {
        paths::claude_dir().join("projects")
    }
}

impl ConversationSource for CodexSource {
    fn id(&self) -> &'static str {
        "codex"
    }
    fn name(&self) -> &'static str {
        "Codex"
    }
    fn default_base(&self, _data_dir: &Path) -> PathBuf {
        paths::codex_dir()
    }
    fn workspace_dir_name(&self) -> Option<&'static str> {
        Some("codex-home")
    }
    fn list(&self, base: &Path) -> Vec<SessionInfo> {
        list_codex(base)
    }
    fn build_md(&self, path: &Path, include_thinking: bool) -> Result<String, String> {
        Ok(format!(
            "{}{}",
            export_header(path),
            build_md_codex(path, include_thinking)?
        ))
    }
    fn session_scope(&self, _data_dir: &Path) -> PathBuf {
        paths::codex_dir().join("sessions")
    }
}

impl ConversationSource for KimiSource {
    fn id(&self) -> &'static str {
        "kimi"
    }
    fn name(&self) -> &'static str {
        "Kimi Code CLI"
    }
    fn default_base(&self, _data_dir: &Path) -> PathBuf {
        paths::kimi_dir()
    }
    fn workspace_dir_name(&self) -> Option<&'static str> {
        Some("kimi-home")
    }
    fn list(&self, base: &Path) -> Vec<SessionInfo> {
        list_kimi(base)
    }
    fn build_md(&self, path: &Path, include_thinking: bool) -> Result<String, String> {
        Ok(format!(
            "{}{}",
            export_header(path),
            build_md_kimi(path, include_thinking)?
        ))
    }
    fn session_scope(&self, _data_dir: &Path) -> PathBuf {
        paths::kimi_sessions_dir()
    }
}

impl ConversationSource for GeminiSource {
    fn id(&self) -> &'static str {
        "gemini"
    }
    fn name(&self) -> &'static str {
        "Gemini CLI"
    }
    fn default_base(&self, _data_dir: &Path) -> PathBuf {
        paths::home().join(".gemini")
    }
    fn workspace_dir_name(&self) -> Option<&'static str> {
        None
    }
    fn list(&self, base: &Path) -> Vec<SessionInfo> {
        list_gemini(base)
    }
    fn build_md(&self, path: &Path, include_thinking: bool) -> Result<String, String> {
        Ok(format!(
            "{}{}",
            export_header(path),
            build_md_gemini(path, include_thinking)?
        ))
    }
    fn session_scope(&self, _data_dir: &Path) -> PathBuf {
        paths::home().join(".gemini").join("tmp")
    }
}

impl ConversationSource for ChatGptSource {
    fn id(&self) -> &'static str {
        "chatgpt"
    }
    fn name(&self) -> &'static str {
        "ChatGPT(导入)"
    }
    fn default_base(&self, data_dir: &Path) -> PathBuf {
        data_dir.join("imports").join("chatgpt")
    }
    fn workspace_dir_name(&self) -> Option<&'static str> {
        None
    }
    fn list(&self, base: &Path) -> Vec<SessionInfo> {
        list_chatgpt(base)
    }
    fn build_md(&self, path: &Path, _include_thinking: bool) -> Result<String, String> {
        std::fs::read_to_string(path).map_err(|e| e.to_string())
    }
}

/// 全部已注册来源。
pub fn sources() -> Vec<Box<dyn ConversationSource>> {
    vec![
        Box::new(ClaudeSource),
        Box::new(CodexSource),
        Box::new(KimiSource),
        Box::new(GeminiSource),
        Box::new(ChatGptSource),
    ]
}

/// 按 id 查来源;未知 id 显式报错(不再静默按 claude 兜底)。
pub fn find_source(id: &str) -> Result<Box<dyn ConversationSource>, String> {
    sources()
        .into_iter()
        .find(|s| s.id() == id)
        .ok_or_else(|| format!("未知会话来源: {}", id))
}

pub fn source_infos() -> Vec<ConversationSourceInfo> {
    sources()
        .iter()
        .map(|s| ConversationSourceInfo {
            id: s.id().to_string(),
            name: s.name().to_string(),
            workspace_dir_name: s.workspace_dir_name().map(|x| x.to_string()),
        })
        .collect()
}

pub fn list_sessions(
    tool: &str,
    config_dir: Option<&str>,
    data_dir: &Path,
) -> Result<Vec<SessionInfo>, String> {
    let src = find_source(tool)?;
    let base = match config_dir {
        Some(d) if !d.trim().is_empty() => PathBuf::from(d),
        _ => src.default_base(data_dir),
    };
    let mut out = src.list(&base);
    out.sort_by(|a, b| b.modified.cmp(&a.modified));
    Ok(out)
}

fn build_md(tool: &str, path: &Path, include_thinking: bool) -> Result<String, String> {
    find_source(tool)?.build_md(path, include_thinking)
}

pub fn export_to_file(
    data_dir: &Path,
    tool: &str,
    session_path: &str,
    include_thinking: bool,
    out_dir: Option<&str>,
) -> Result<String, String> {
    let path = PathBuf::from(session_path);
    let md = build_md(tool, &path, include_thinking)?;
    // 输出目录:优先用户指定;否则回退应用数据目录下的 exports
    let dir = match out_dir {
        Some(d) if !d.trim().is_empty() => PathBuf::from(d),
        _ => data_dir.join("exports"),
    };
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "session".to_string());
    let out = dir.join(format!("{}.md", stem));
    std::fs::write(&out, md.as_bytes()).map_err(|e| e.to_string())?;
    Ok(out.to_string_lossy().to_string())
}

/// 预览单片最大字节数:长会话分片返回,前端按需"加载更多",避免一次性塞爆 UI。
const PREVIEW_CHUNK_BYTES: usize = 200 * 1024;

/// 一页预览内容:文本分片 + 全文大小 + 下一页偏移(None 表示已读完)。
#[derive(Serialize)]
pub struct PreviewChunk {
    pub text: String,
    pub total_bytes: usize,
    pub next_offset: Option<usize>,
}

pub fn preview_session(
    tool: &str,
    session_path: &str,
    include_thinking: bool,
    offset: usize,
) -> Result<PreviewChunk, String> {
    let md = build_md(tool, &PathBuf::from(session_path), include_thinking)?;
    let (text, next_offset) = slice_preview(&md, offset);
    Ok(PreviewChunk {
        text,
        total_bytes: md.len(),
        next_offset,
    })
}

/// 预览分片:从 offset 起最多取 PREVIEW_CHUNK_BYTES 字节(字符边界对齐),
/// 返回 (分片文本, 下一片偏移);导出不受影响,始终为全文。
fn slice_preview(md: &str, offset: usize) -> (String, Option<usize>) {
    let total = md.len();
    if offset >= total {
        return (String::new(), None);
    }
    let mut end = (offset + PREVIEW_CHUNK_BYTES).min(total);
    while end > offset && !md.is_char_boundary(end) {
        end -= 1;
    }
    let next = if end < total { Some(end) } else { None };
    (md[offset..end].to_string(), next)
}

pub fn delete_session(data_dir: &Path, session_path: &str) -> Result<(), String> {
    let path = PathBuf::from(session_path);
    snapshots::create(
        data_dir,
        "conversation",
        "auto",
        None,
        &format!(
            "删除会话 {}",
            path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
        ),
        &[path.clone()],
    )?;
    if path.is_dir() {
        // 目录型会话(Kimi):整目录删除,并从 session_index.jsonl 剔除对应行
        std::fs::remove_dir_all(&path).map_err(|e| e.to_string())?;
        kimi_index_prune(&path);
    } else if path.exists() {
        std::fs::remove_file(&path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Kimi 会话目录删除后,从最近祖先 sessions 目录的 session_index.jsonl 剔除对应行。
/// 索引不存在或行解析失败时保持原样,静默兜底。
fn kimi_index_prune(session_dir: &Path) {
    let Some(id) = session_dir.file_name().map(|s| s.to_string_lossy().to_string()) else {
        return;
    };
    // sessions/<workDirKey>/<sessionId> → 上两级即 sessions 目录
    let Some(sessions) = session_dir.parent().and_then(|p| p.parent()) else {
        return;
    };
    let index = sessions.join("session_index.jsonl");
    let Ok(text) = std::fs::read_to_string(&index) else {
        return;
    };
    let kept: Vec<&str> = text
        .lines()
        .filter(|line| {
            match serde_json::from_str::<Value>(line) {
                Ok(v) => v.get("sessionId").and_then(|x| x.as_str()) != Some(id.as_str()),
                Err(_) => true, // 解析失败的行保留
            }
        })
        .collect();
    let mut out = kept.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    let _ = util::atomic_write(&index, out.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_export_thinking_toggle() {
        let dir = std::env::temp_dir().join(format!("adc-conv-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("s.jsonl");
        let lines = [
            r#"{"type":"user","message":{"role":"user","content":"你好"}}"#,
            r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"thinking","thinking":"内心想法"},{"type":"text","text":"你好,我能帮你"}]}}"#,
        ];
        std::fs::write(&f, lines.join("\n")).unwrap();
        let with = build_md("claude", &f, true).unwrap();
        let without = build_md("claude", &f, false).unwrap();
        assert!(with.contains("## 用户") && with.contains("你好,我能帮你"));
        assert!(with.contains("内心想法") && !without.contains("内心想法"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn codex_export_parses_response_items() {
        let dir = std::env::temp_dir().join(format!("adc-cx-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("rollout-x.jsonl");
        let lines = [
            r#"{"type":"session_meta","payload":{}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"developer","content":[{"type":"input_text","text":"系统指令"}]}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"帮我写代码"}]}}"#,
            r#"{"type":"response_item","payload":{"type":"reasoning","content":[{"type":"reasoning_text","text":"思考中"}]}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"好的"}]}}"#,
        ];
        std::fs::write(&f, lines.join("\n")).unwrap();
        let with = build_md("codex", &f, true).unwrap();
        let without = build_md("codex", &f, false).unwrap();
        assert!(with.contains("## 用户") && with.contains("帮我写代码"));
        assert!(with.contains("## 助手") && with.contains("好的"));
        assert!(!with.contains("系统指令")); // developer 跳过
        assert!(with.contains("思考中") && !without.contains("思考中"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn unknown_source_is_an_error() {
        // 未知 id 必须显式报错,不再静默按 claude 解析
        assert!(find_source("no-such-tool").is_err());
        let dir = std::env::temp_dir().join(format!("adc-unk-{}", uuid::Uuid::new_v4()));
        assert!(list_sessions("no-such-tool", None, &dir).is_err());
    }

    #[test]
    fn gemini_chats_parse_array_and_object_forms() {
        let dir = std::env::temp_dir().join(format!("adc-gem-{}", uuid::Uuid::new_v4()));
        // 数组形态:role + parts[](thought 标记思考)
        let chats = dir.join("tmp").join("hash1").join("chats");
        std::fs::create_dir_all(&chats).unwrap();
        let f1 = chats.join("s1.json");
        std::fs::write(
            &f1,
            r#"[
            {"role":"user","parts":[{"text":"gemini 你好"}]},
            {"role":"model","parts":[{"text":"内部思考","thought":true},{"text":"你好,有什么可以帮你"}]}
        ]"#,
        )
        .unwrap();
        // 对象嵌套形态(history 字段):type/author 角色、字符串 content、.text
        let f2 = dir.join("tmp").join("deep").join("nest").join("chats").join("s2.json");
        std::fs::create_dir_all(f2.parent().unwrap()).unwrap();
        std::fs::write(
            &f2,
            r#"{"history":[
            {"type":"user","content":"第二个问题"},
            {"author":"assistant","text":"第二个回答"}
        ]}"#,
        )
        .unwrap();

        let list = list_gemini(&dir);
        assert_eq!(list.len(), 2);
        assert!(list.iter().any(|s| s.title == "gemini 你好"));
        assert!(list.iter().any(|s| s.title == "第二个问题"));

        let src = GeminiSource;
        let with = src.build_md(&f1, true).unwrap();
        let without = src.build_md(&f1, false).unwrap();
        assert!(with.contains("## 用户") && with.contains("gemini 你好"));
        assert!(with.contains("## 助手") && with.contains("你好,有什么可以帮你"));
        assert!(with.contains("内部思考") && !without.contains("内部思考"));
        let md2 = src.build_md(&f2, false).unwrap();
        assert!(md2.contains("第二个问题") && md2.contains("第二个回答"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn chatgpt_import_follows_main_branch_and_lists() {
        let dir = std::env::temp_dir().join(format!("adc-gpt-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let data_dir = dir.join("data");
        let src_json = dir.join("conversations.json");
        // conv-1:m2 是旧分支(不导出),m3 是 current_node 所在主分支;m4 是 system 角色(跳过)。
        // 第二个会话无 id / current_node:按标题 slug 命名,按 create_time 兜底排序
        // (BTreeMap 按键名字典序遍历,za 在后,恰好与时间序相反)。
        std::fs::write(
            &src_json,
            r#"[
          {
            "id": "conv-1",
            "title": "分支对话",
            "create_time": 1,
            "current_node": "m3",
            "mapping": {
              "root": {"parent": null, "message": null},
              "m1": {"parent": "root", "message": {"author": {"role": "user"}, "create_time": 1, "content": {"content_type": "text", "parts": ["问题一"]}}},
              "m2": {"parent": "m1", "message": {"author": {"role": "assistant"}, "create_time": 2, "content": {"content_type": "text", "parts": ["旧分支回答"]}}},
              "m3": {"parent": "m1", "message": {"author": {"role": "assistant"}, "create_time": 3, "content": {"content_type": "text", "parts": ["主分支回答"]}}},
              "m4": {"parent": "m3", "message": {"author": {"role": "system"}, "create_time": 4, "content": {"content_type": "text", "parts": ["隐藏内容"]}}}
            }
          },
          {
            "title": "无当前节点",
            "mapping": {
              "za": {"parent": "zb", "message": {"author": {"role": "assistant"}, "create_time": 2, "content": {"content_type": "text", "parts": ["后回答"]}}},
              "zb": {"parent": null, "message": {"author": {"role": "user"}, "create_time": 1, "content": {"content_type": "text", "parts": ["先提问"]}}}
            }
          }
        ]"#,
        )
        .unwrap();

        let n = import_chatgpt(&data_dir, &src_json.to_string_lossy()).unwrap();
        assert_eq!(n, 2);

        let out_dir = data_dir.join("imports").join("chatgpt");
        let md = std::fs::read_to_string(out_dir.join("conv-1.md")).unwrap();
        assert!(md.starts_with("# 分支对话"));
        assert!(md.contains("## 用户\n\n问题一"));
        assert!(md.contains("## 助手\n\n主分支回答"));
        assert!(!md.contains("旧分支回答")); // 非主分支不导出
        assert!(!md.contains("隐藏内容")); // system 角色跳过
        assert!(md.find("问题一").unwrap() < md.find("主分支回答").unwrap());

        // 无 current_node 时按 create_time 兜底排序(先提问在后回答之前)
        let fallback = std::fs::read_to_string(out_dir.join("无当前节点.md")).unwrap();
        assert!(fallback.find("先提问").unwrap() < fallback.find("后回答").unwrap());

        // ChatGptSource 列表可见,标题取首行 # 标题,build_md 原样返回文件内容
        let list = ChatGptSource.list(&out_dir);
        assert_eq!(list.len(), 2);
        let first = list.iter().find(|s| s.id == "conv-1").unwrap();
        assert_eq!(first.title, "分支对话");
        assert_eq!(
            ChatGptSource
                .build_md(&PathBuf::from(&first.path), false)
                .unwrap(),
            md
        );

        // 重复导入同 id 覆盖,不产生新文件
        let n2 = import_chatgpt(&data_dir, &src_json.to_string_lossy()).unwrap();
        assert_eq!(n2, 2);
        assert_eq!(ChatGptSource.list(&out_dir).len(), 2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn kimi_list_build_md_and_delete_roundtrip() {
        let dir = std::env::temp_dir().join(format!("adc-kimi-{}", uuid::Uuid::new_v4()));
        let home = dir.join("kimi-home");
        let sessions = home.join("sessions");
        let s1 = sessions.join("E--proj").join("sid-1");
        let s2 = sessions.join("E--proj").join("sid-2");
        std::fs::create_dir_all(s1.join("agents").join("main")).unwrap();
        std::fs::create_dir_all(s2.join("agents").join("main")).unwrap();
        std::fs::write(
            sessions.join("session_index.jsonl"),
            concat!(
                r#"{"sessionId":"sid-1","sessionDir":"E--proj/sid-1","workDir":"E:/proj"}"#,
                "\n",
                "not json at all\n",
                r#"{"sessionId":"sid-2","workDir":"E:/proj"}"#,
                "\n",
            ),
        )
        .unwrap();
        std::fs::write(s1.join("state.json"), r#"{"title":"重构方案讨论"}"#).unwrap();
        std::fs::write(s2.join("state.json"), r#"{"lastPrompt":"帮我修 bug"}"#).unwrap();
        // wire.jsonl:多种字段形状 + 坏行 + 无关角色,防御式解析不 panic
        std::fs::write(
            s1.join("agents").join("main").join("wire.jsonl"),
            [
                r#"{"role":"user","content":"第一问"}"#,
                r#"{"message":{"role":"assistant","content":[{"type":"text","text":"第一答"}]}}"#,
                r#"{"role":"system","content":"忽略我"}"#,
                "{broken json",
                r#"{"type":"user","message":{"content":"第二问"}}"#,
            ]
            .join("\n"),
        )
        .unwrap();

        // 列表:索引 + state.json(标题 / lastPrompt 兜底);坏行跳过
        let list = KimiSource.list(&home);
        assert_eq!(list.len(), 2);
        let a = list.iter().find(|s| s.id == "sid-1").unwrap();
        assert_eq!(a.title, "重构方案讨论");
        assert_eq!(a.project, "E:/proj");
        assert_eq!(a.cwd.as_deref(), Some("E:/proj"));
        let b = list.iter().find(|s| s.id == "sid-2").unwrap();
        assert_eq!(b.title, "帮我修 bug");

        // 导出:逐行防御式解析,提取 user/assistant 文本
        let md = KimiSource
            .build_md(&PathBuf::from(&a.path), false)
            .unwrap();
        assert!(md.contains("## 用户\n\n第一问"));
        assert!(md.contains("## 助手\n\n第一答"));
        assert!(md.contains("第二问"));
        assert!(!md.contains("忽略我")); // system 跳过

        // 删除:目录删除 + 索引剔除对应行(坏行保留)
        let data_dir = dir.join("data");
        conversations_delete(&data_dir, &a.path);
        assert!(!s1.exists());
        let index = std::fs::read_to_string(sessions.join("session_index.jsonl")).unwrap();
        assert!(!index.contains("sid-1"));
        assert!(index.contains("sid-2"));
        assert!(index.contains("not json at all"));
        // 兜底扫描:索引没有 sid-2 时也能列出
        std::fs::remove_file(sessions.join("session_index.jsonl")).unwrap();
        let list2 = KimiSource.list(&home);
        assert_eq!(list2.len(), 1);
        assert_eq!(list2[0].id, "sid-2");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// delete_session 的轻量封装(签名对齐,失败即 panic)。
    fn conversations_delete(data_dir: &Path, path: &str) {
        delete_session(data_dir, path).unwrap();
    }
}

#[cfg(test)]
mod preview_slice_tests {
    use super::{slice_preview, PREVIEW_CHUNK_BYTES};

    #[test]
    fn short_text_returns_all_in_one_chunk() {
        let (text, next) = slice_preview("hello world", 0);
        assert_eq!(text, "hello world");
        assert_eq!(next, None);
    }

    #[test]
    fn empty_text_returns_empty() {
        let (text, next) = slice_preview("", 0);
        assert_eq!(text, "");
        assert_eq!(next, None);
    }

    #[test]
    fn offset_beyond_end_returns_empty() {
        let (text, next) = slice_preview("abc", 10);
        assert_eq!(text, "");
        assert_eq!(next, None);
    }

    #[test]
    fn long_text_paginates_and_reassembles() {
        let md = "a".repeat(PREVIEW_CHUNK_BYTES * 2 + 5);
        let (c1, o1) = slice_preview(&md, 0);
        assert_eq!(c1.len(), PREVIEW_CHUNK_BYTES);
        let o1 = o1.expect("应有第二页");
        let (c2, o2) = slice_preview(&md, o1);
        assert_eq!(c2.len(), PREVIEW_CHUNK_BYTES);
        let o2 = o2.expect("应有第三页");
        let (c3, o3) = slice_preview(&md, o2);
        assert_eq!(c3.len(), 5);
        assert_eq!(o3, None);
        assert_eq!(format!("{}{}{}", c1, c2, c3), md);
    }

    #[test]
    fn exact_boundary_has_no_extra_page() {
        let md = "b".repeat(PREVIEW_CHUNK_BYTES);
        let (text, next) = slice_preview(&md, 0);
        assert_eq!(text.len(), PREVIEW_CHUNK_BYTES);
        assert_eq!(next, None);
    }

    #[test]
    fn multibyte_boundary_never_splits_char() {
        // 每个汉字 3 字节,总长超过单片:任何分片都必须落在字符边界上
        let md = "汉".repeat(PREVIEW_CHUNK_BYTES);
        let mut offset = 0;
        let mut assembled = String::new();
        loop {
            let (chunk, next) = slice_preview(&md, offset);
            assert!(!chunk.is_empty(), "分片不应为空(死循环保护)");
            assert_eq!(chunk.len() % 3, 0, "分片必须落在字符边界");
            assembled.push_str(&chunk);
            match next {
                Some(o) => {
                    assert!(o > offset, "偏移必须前进");
                    offset = o;
                }
                None => break,
            }
        }
        assert_eq!(assembled, md);
    }
}

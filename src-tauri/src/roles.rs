//! 功能6:多角色工作流预设包。
//! 自研预设包 = 一组 subagents(agents/*.md)+ 斜杠命令(commands/*.md)+ CLAUDE.md 记忆片段。
//! Codex 落点不同:commands 写入 prompts/(Codex 自定义命令目录),不写 agents,memory 用 AGENTS.md。
//! Kimi 无 sub-agent/自定义命令机制:agents 与 commands 都物化为 skills/<name>/SKILL.md,memory 用 AGENTS.md。
//! 应用到全局 ~/.claude、~/.codex、$KIMI_CODE_HOME 或工作区隔离目录
//! (scope = "global" | "codex-global" | "kimi-global" | "ws:<dir>")。
//! memory 用标记块包裹,便于干净移除;应用前自动快照,可一键还原。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{paths, snapshots, util};

const INSTALLERS_JSON: &str = include_str!("../catalog/roles.json");

/// 角色包来源目录:(目录, 来源标记 "builtin" | "user")。
/// 扫描时后者覆盖前者同 id。
pub type PackSource = (PathBuf, &'static str);

fn user_roles_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("user-catalog").join("roles")
}

/// 组装角色包来源目录:内置 dev 路径、打包资源目录(resource_dir 取不到则跳过)、用户目录。
pub fn pack_sources(resource_dir: Option<PathBuf>, data_dir: &Path) -> Vec<PackSource> {
    let mut dirs: Vec<PackSource> = Vec::new();
    if let Some(manifest) = option_env!("CARGO_MANIFEST_DIR") {
        let dev = PathBuf::from(manifest).join("catalog").join("roles");
        if dev.is_dir() {
            dirs.push((dev, "builtin"));
        }
    }
    if let Some(res) = resource_dir {
        let bundled = res.join("catalog").join("roles");
        if bundled.is_dir() {
            dirs.push((bundled, "builtin"));
        }
    }
    dirs.push((user_roles_dir(data_dir), "user"));
    dirs
}

#[derive(Serialize, Deserialize, Clone)]
pub struct TemplateFile {
    pub name: String,
    pub content: String,
}

/// 工作流步骤元数据:把包内命令串成有序流水线,UI 据此展示流程。
#[derive(Serialize, Deserialize, Clone)]
pub struct WorkflowStep {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub command: Option<String>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct RolePack {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub steps: Vec<WorkflowStep>,
    #[serde(default)]
    pub agents: Vec<TemplateFile>,
    #[serde(default)]
    pub commands: Vec<TemplateFile>,
    #[serde(default)]
    pub memory: Option<String>,
    #[serde(default)]
    pub applied: bool,
    #[serde(default)]
    pub claude_applied: bool,
    #[serde(default)]
    pub codex_applied: bool,
    #[serde(default)]
    pub kimi_applied: bool,
    /// 包来源:"builtin" | "user",加载时填入(JSON 文件与 IPC 输入均忽略此字段)。
    #[serde(default, skip_deserializing, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct OfficialInstaller {
    pub id: String,
    pub name: String,
    pub description: String,
    pub command: String,
}

#[derive(Deserialize, Default)]
struct RolesCatalog {
    #[serde(default)]
    packs: Vec<RolePack>,
    #[serde(default)]
    installers: Vec<OfficialInstaller>,
}

#[derive(Serialize)]
pub struct RolesView {
    pub packs: Vec<RolePack>,
    pub installers: Vec<OfficialInstaller>,
    pub errors: Vec<String>,
}

/// 扫描单个目录的 *.json 角色包:同 id 覆盖已有,解析失败记入 errors(文件名+原因),不中断。
fn scan_dir(dir: &Path, source: &str, packs: &mut Vec<RolePack>, errors: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("json"))
        .collect();
    files.sort();
    for path in files {
        let file = path
            .file_name()
            .and_then(|x| x.to_str())
            .unwrap_or("?")
            .to_string();
        let parsed = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| serde_json::from_str::<RolePack>(&text).map_err(|e| e.to_string()));
        match parsed {
            Ok(mut pack) => {
                pack.source = source.to_string();
                if let Some(existing) = packs.iter_mut().find(|p| p.id == pack.id) {
                    *existing = pack;
                } else {
                    packs.push(pack);
                }
            }
            Err(e) => errors.push(format!("{}: {}", file, e)),
        }
    }
}

/// 按顺序扫描来源目录并合并(后者覆盖前者同 id),解析失败收集进 errors。
pub fn load(sources: &[PackSource]) -> (RolesCatalog, Vec<String>) {
    let mut catalog: RolesCatalog = serde_json::from_str(INSTALLERS_JSON).unwrap_or_default();
    let mut errors = Vec::new();
    let mut packs: Vec<RolePack> = Vec::new();
    for (dir, source) in sources {
        scan_dir(dir, source, &mut packs, &mut errors);
    }
    catalog.packs = packs;
    (catalog, errors)
}

fn role_base(scope: &str) -> Result<PathBuf, String> {
    if scope == "global" {
        Ok(paths::claude_dir())
    } else if scope == "codex-global" {
        Ok(paths::codex_dir())
    } else if scope == "kimi-global" {
        Ok(paths::kimi_dir())
    } else if let Some(p) = scope.strip_prefix("ws:") {
        Ok(PathBuf::from(p))
    } else {
        Err(format!("未知范围: {}", scope))
    }
}

/// 斜杠命令落点形态:独立目录(Claude commands/ Codex prompts/)或物化为 skills(Kimi)。
enum CommandsKind {
    Dir(&'static str),
    Skills,
}

/// 某工具主目录下的角色包落点布局。
struct ToolLayout {
    /// 全局指令/记忆文件名(CLAUDE.md / AGENTS.md)。
    memory_file: &'static str,
    /// subagents 目录;None 表示该工具不消费 agents 目录。
    agents_dir: Option<&'static str>,
    commands_kind: CommandsKind,
}

const CLAUDE_LAYOUT: ToolLayout = ToolLayout {
    memory_file: "CLAUDE.md",
    agents_dir: Some("agents"),
    commands_kind: CommandsKind::Dir("commands"),
};
const CODEX_LAYOUT: ToolLayout = ToolLayout {
    memory_file: "AGENTS.md",
    agents_dir: None,
    commands_kind: CommandsKind::Dir("prompts"),
};
/// Kimi:无 sub-agent/自定义命令机制,agents 与 commands 都写成 skills/<name>/SKILL.md。
const KIMI_LAYOUT: ToolLayout = ToolLayout {
    memory_file: "AGENTS.md",
    agents_dir: None,
    commands_kind: CommandsKind::Skills,
};

/// 由 scope + base 目录名决定落点布局。
/// ws:<dir> 按目录名启发式:<tool>-home / 工具默认主目录名,兜底按 Claude 布局。
fn layout_for(base: &Path, scope: &str) -> &'static ToolLayout {
    match scope {
        "global" => &CLAUDE_LAYOUT,
        "codex-global" => &CODEX_LAYOUT,
        "kimi-global" => &KIMI_LAYOUT,
        _ => {
            let name = base
                .file_name()
                .and_then(|x| x.to_str())
                .unwrap_or("");
            if name.eq_ignore_ascii_case("codex-home") || name.eq_ignore_ascii_case(".codex") {
                &CODEX_LAYOUT
            } else if name.eq_ignore_ascii_case("kimi-home")
                || name.eq_ignore_ascii_case(".kimi-code")
            {
                &KIMI_LAYOUT
            } else {
                &CLAUDE_LAYOUT
            }
        }
    }
}

fn memory_file(base: &Path, scope: &str) -> PathBuf {
    base.join(layout_for(base, scope).memory_file)
}

fn role_applied_in(base: &Path, p: &RolePack, scope: &str) -> bool {
    let layout = layout_for(base, scope);
    let memory_path = memory_file(base, scope);
    let memory_ok = match &p.memory {
        Some(_) => std::fs::read_to_string(&memory_path)
            .map(|text| text.contains(&format!("<!-- BEGIN ROLEPACK {} -->", p.id)))
            .unwrap_or(false),
        None => true,
    };
    match layout.commands_kind {
        CommandsKind::Skills => {
            // Kimi:agents 与 commands 都落在 skills/<name>/SKILL.md
            let skills = base.join("skills");
            memory_ok
                && p.agents
                    .iter()
                    .chain(p.commands.iter())
                    .all(|f| skills.join(&f.name).join("SKILL.md").exists())
        }
        CommandsKind::Dir(dir) => {
            // agents_dir 为 None 的工具(如 Codex)不消费 agents,只看 memory + 命令目录
            let agents_ok = match layout.agents_dir {
                Some(a) => p
                    .agents
                    .iter()
                    .all(|f| base.join(a).join(format!("{}.md", f.name)).exists()),
                None => true,
            };
            let commands_ok = p
                .commands
                .iter()
                .all(|c| base.join(dir).join(format!("{}.md", c.name)).exists());
            memory_ok && agents_ok && commands_ok
        }
    }
}

fn is_claude_applied(p: &RolePack) -> bool {
    role_applied_in(&paths::claude_dir(), p, "global")
}

fn is_codex_applied(p: &RolePack) -> bool {
    role_applied_in(&paths::codex_dir(), p, "codex-global")
}

fn is_kimi_applied(p: &RolePack) -> bool {
    role_applied_in(&paths::kimi_dir(), p, "kimi-global")
}

pub fn view(sources: &[PackSource]) -> RolesView {
    let (c, errors) = load(sources);
    let mut packs = c.packs;
    for p in &mut packs {
        p.claude_applied = is_claude_applied(p);
        p.codex_applied = is_codex_applied(p);
        p.kimi_applied = is_kimi_applied(p);
        p.applied = p.claude_applied || p.codex_applied || p.kimi_applied;
    }
    RolesView {
        packs,
        installers: c.installers,
        errors,
    }
}

fn find_pack(sources: &[PackSource], id: &str) -> Result<RolePack, String> {
    load(sources)
        .0
        .packs
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "预设包不存在".to_string())
}

fn memory_block(id: &str, mem: &str) -> String {
    format!(
        "<!-- BEGIN ROLEPACK {} -->\n{}\n<!-- END ROLEPACK {} -->",
        id, mem, id
    )
}

fn strip_block(text: &str, id: &str) -> String {
    let begin = format!("<!-- BEGIN ROLEPACK {} -->", id);
    let end = format!("<!-- END ROLEPACK {} -->", id);
    if let (Some(bi), Some(ei)) = (text.find(&begin), text.find(&end)) {
        let mut s = String::new();
        s.push_str(&text[..bi]);
        s.push_str(&text[ei + end.len()..]);
        return s.trim().to_string();
    }
    text.trim().to_string()
}

pub fn apply(sources: &[PackSource], data_dir: &Path, id: &str, scope: &str) -> Result<(), String> {
    let pack = find_pack(sources, id)?;
    let base = role_base(scope)?;
    let layout = layout_for(&base, scope);
    let memory_path = memory_file(&base, scope);

    // 快照文件集:memory + 命令落点(+ agents 目录,若该布局消费 agents)
    let mut snap_files = vec![memory_path.clone()];
    match layout.commands_kind {
        CommandsKind::Dir(d) => snap_files.push(base.join(d)),
        CommandsKind::Skills => snap_files.push(base.join("skills")),
    }
    if let Some(a) = layout.agents_dir {
        snap_files.push(base.join(a));
    }
    snapshots::create(
        data_dir,
        "role",
        "auto",
        None,
        &format!("应用角色包 {}", id),
        &snap_files,
    )?;

    if let Some(a) = layout.agents_dir {
        let dir = base.join(a);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        for f in &pack.agents {
            util::atomic_write(&dir.join(format!("{}.md", f.name)), f.content.as_bytes())?;
        }
    }
    match layout.commands_kind {
        CommandsKind::Dir(d) => {
            let dir = base.join(d);
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            for f in &pack.commands {
                util::atomic_write(&dir.join(format!("{}.md", f.name)), f.content.as_bytes())?;
            }
        }
        CommandsKind::Skills => {
            // Kimi:agents 与 commands 都物化为 skills/<name>/SKILL.md;
            // pack 内容自带 frontmatter(name/description),直接落盘。
            let skills = base.join("skills");
            for f in pack.agents.iter().chain(pack.commands.iter()) {
                let dir = skills.join(&f.name);
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                util::atomic_write(&dir.join("SKILL.md"), f.content.as_bytes())?;
            }
        }
    }
    if let Some(mem) = &pack.memory {
        let existing = std::fs::read_to_string(&memory_path).unwrap_or_default();
        let mut text = strip_block(&existing, id);
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&memory_block(id, mem));
        text.push('\n');
        util::atomic_write(&memory_path, text.as_bytes())?;
    }
    Ok(())
}

pub fn remove(sources: &[PackSource], data_dir: &Path, id: &str, scope: &str) -> Result<(), String> {
    let pack = find_pack(sources, id)?;
    let base = role_base(scope)?;
    let layout = layout_for(&base, scope);
    let memory_path = memory_file(&base, scope);

    let mut snap_files = vec![memory_path.clone()];
    match layout.commands_kind {
        CommandsKind::Dir(d) => snap_files.push(base.join(d)),
        CommandsKind::Skills => snap_files.push(base.join("skills")),
    }
    if let Some(a) = layout.agents_dir {
        snap_files.push(base.join(a));
    }
    snapshots::create(
        data_dir,
        "role",
        "auto",
        None,
        &format!("移除角色包 {}", id),
        &snap_files,
    )?;

    if let Some(a) = layout.agents_dir {
        for f in &pack.agents {
            let p = base.join(a).join(format!("{}.md", f.name));
            if p.exists() {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    match layout.commands_kind {
        CommandsKind::Dir(d) => {
            for f in &pack.commands {
                let p = base.join(d).join(format!("{}.md", f.name));
                if p.exists() {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
        CommandsKind::Skills => {
            let skills = base.join("skills");
            for f in pack.agents.iter().chain(pack.commands.iter()) {
                let dir = skills.join(&f.name);
                if dir.exists() {
                    let _ = std::fs::remove_dir_all(&dir);
                }
            }
        }
    }
    if memory_path.exists() {
        let existing = std::fs::read_to_string(&memory_path).unwrap_or_default();
        let stripped = strip_block(&existing, id);
        util::atomic_write(&memory_path, format!("{}\n", stripped).as_bytes())?;
    }
    Ok(())
}

fn valid_slug(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn validate_user_pack(pack: &RolePack) -> Result<(), String> {
    if !valid_slug(&pack.id) {
        return Err(format!("id 只允许小写字母、数字、连字符: {}", pack.id));
    }
    if pack.name.trim().is_empty() {
        return Err("名称不能为空".to_string());
    }
    if pack.category.trim().is_empty() {
        return Err("分类不能为空".to_string());
    }
    for f in pack.agents.iter().chain(pack.commands.iter()) {
        if !valid_slug(&f.name) {
            return Err(format!(
                "agents/commands 文件名只允许小写字母、数字、连字符: {}",
                f.name
            ));
        }
    }
    Ok(())
}

/// 保存用户自定义角色包到 <data_dir>/user-catalog/roles/<id>.json(原子写)。
pub fn save_user(data_dir: &Path, pack: &RolePack) -> Result<(), String> {
    validate_user_pack(pack)?;
    let mut pack = pack.clone();
    pack.applied = false;
    pack.claude_applied = false;
    pack.codex_applied = false;
    pack.kimi_applied = false;
    pack.source = String::new();
    let path = user_roles_dir(data_dir).join(format!("{}.json", pack.id));
    let bytes = serde_json::to_vec_pretty(&pack).map_err(|e| e.to_string())?;
    util::atomic_write(&path, &bytes)
}

/// 删除用户自定义角色包;只允许删用户目录下的文件(id 校验防路径逃逸)。
pub fn delete_user(data_dir: &Path, id: &str) -> Result<(), String> {
    if !valid_slug(id) {
        return Err(format!("非法 id: {}", id));
    }
    let path = user_roles_dir(data_dir).join(format!("{}.json", id));
    if !path.exists() {
        return Err(format!("自定义角色包不存在: {}", id));
    }
    std::fs::remove_file(&path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_block_removes_only_its_block() {
        let text =
            "head\n\n<!-- BEGIN ROLEPACK a -->\nX\n<!-- END ROLEPACK a -->\n\ntail";
        let out = strip_block(text, "a");
        assert!(!out.contains("ROLEPACK a"));
        assert!(out.contains("head"));
        assert!(out.contains("tail"));
    }

    #[test]
    fn catalog_parses() {
        let root = std::env::temp_dir().join(format!("adc-roles-cat-{}", uuid::Uuid::new_v4()));
        let data_dir = root.join("data");
        let v = view(&pack_sources(None, &data_dir));
        let dev_count = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/catalog/roles"))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json"))
            .count();
        assert_eq!(v.packs.len(), dev_count, "有预设包解析失败");
        assert!(v.errors.is_empty(), "{:?}", v.errors);
        assert!(!v.installers.is_empty());
        assert!(v.packs.iter().all(|p| !p.category.is_empty()));
        assert!(v.packs.iter().all(|p| p.source == "builtin"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn codex_scope_writes_prompts_and_agents_md_only() {
        let root = std::env::temp_dir().join(format!("adc-roles-cx-{}", uuid::Uuid::new_v4()));
        let data_dir = root.join("data");
        let codex_home = root.join("proj").join(".aiconsole").join("codex-home");
        std::fs::create_dir_all(&codex_home).unwrap();
        let scope = format!("ws:{}", codex_home.to_string_lossy());
        let sources = pack_sources(None, &data_dir);
        let pack = find_pack(&sources, "test-regression").unwrap();

        apply(&sources, &data_dir, "test-regression", &scope).unwrap();
        assert!(codex_home.join("prompts").join("impact.md").exists());
        assert!(codex_home.join("prompts").join("cases.md").exists());
        assert!(codex_home.join("prompts").join("regress.md").exists());
        assert!(!codex_home.join("agents").exists(), "codex 不应写 agents/");
        assert!(!codex_home.join("commands").exists(), "codex 不应写 commands/");
        let mem = std::fs::read_to_string(codex_home.join("AGENTS.md")).unwrap();
        assert!(mem.contains("<!-- BEGIN ROLEPACK test-regression -->"));
        assert!(role_applied_in(&codex_home, &pack, &scope));

        remove(&sources, &data_dir, "test-regression", &scope).unwrap();
        assert!(!codex_home.join("prompts").join("impact.md").exists());
        let mem = std::fs::read_to_string(codex_home.join("AGENTS.md")).unwrap();
        assert!(!mem.contains("ROLEPACK test-regression"));
        assert!(!role_applied_in(&codex_home, &pack, &scope));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn claude_scope_layout_unchanged() {
        let root = std::env::temp_dir().join(format!("adc-roles-cl-{}", uuid::Uuid::new_v4()));
        let data_dir = root.join("data");
        let claude_home = root.join("proj").join(".aiconsole").join("claude-home");
        std::fs::create_dir_all(&claude_home).unwrap();
        let scope = format!("ws:{}", claude_home.to_string_lossy());
        let sources = pack_sources(None, &data_dir);
        let pack = find_pack(&sources, "test-regression").unwrap();

        apply(&sources, &data_dir, "test-regression", &scope).unwrap();
        assert!(claude_home.join("agents").join("test-engineer.md").exists());
        assert!(claude_home.join("commands").join("impact.md").exists());
        assert!(!claude_home.join("prompts").exists(), "claude 不应写 prompts/");
        let mem = std::fs::read_to_string(claude_home.join("CLAUDE.md")).unwrap();
        assert!(mem.contains("<!-- BEGIN ROLEPACK test-regression -->"));
        assert!(role_applied_in(&claude_home, &pack, &scope));

        remove(&sources, &data_dir, "test-regression", &scope).unwrap();
        assert!(!claude_home.join("agents").join("test-engineer.md").exists());
        assert!(!claude_home.join("commands").join("impact.md").exists());
        let mem = std::fs::read_to_string(claude_home.join("CLAUDE.md")).unwrap();
        assert!(!mem.contains("ROLEPACK test-regression"));
        assert!(!role_applied_in(&claude_home, &pack, &scope));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn kimi_scope_writes_skills_and_agents_md_only() {
        let root = std::env::temp_dir().join(format!("adc-roles-km-{}", uuid::Uuid::new_v4()));
        let data_dir = root.join("data");
        let kimi_home = root.join("proj").join(".aiconsole").join("kimi-home");
        std::fs::create_dir_all(&kimi_home).unwrap();
        let scope = format!("ws:{}", kimi_home.to_string_lossy());
        let sources = pack_sources(None, &data_dir);
        let pack = find_pack(&sources, "test-regression").unwrap();

        apply(&sources, &data_dir, "test-regression", &scope).unwrap();
        // agents 与 commands 都物化为 skills/<name>/SKILL.md
        assert!(kimi_home.join("skills").join("test-engineer").join("SKILL.md").exists());
        assert!(kimi_home.join("skills").join("impact").join("SKILL.md").exists());
        assert!(kimi_home.join("skills").join("cases").join("SKILL.md").exists());
        assert!(kimi_home.join("skills").join("regress").join("SKILL.md").exists());
        // SKILL.md 保留 pack 自带 frontmatter(kimi 要求 name/description)
        let skill =
            std::fs::read_to_string(kimi_home.join("skills").join("test-engineer").join("SKILL.md"))
                .unwrap();
        assert!(skill.starts_with("---\nname: test-engineer\ndescription:"));
        assert!(!kimi_home.join("agents").exists(), "kimi 不应写 agents/");
        assert!(!kimi_home.join("commands").exists(), "kimi 不应写 commands/");
        assert!(!kimi_home.join("prompts").exists(), "kimi 不应写 prompts/");
        let mem = std::fs::read_to_string(kimi_home.join("AGENTS.md")).unwrap();
        assert!(mem.contains("<!-- BEGIN ROLEPACK test-regression -->"));
        assert!(role_applied_in(&kimi_home, &pack, &scope));

        remove(&sources, &data_dir, "test-regression", &scope).unwrap();
        assert!(!kimi_home.join("skills").join("test-engineer").exists());
        assert!(!kimi_home.join("skills").join("impact").exists());
        let mem = std::fs::read_to_string(kimi_home.join("AGENTS.md")).unwrap();
        assert!(!mem.contains("ROLEPACK test-regression"));
        assert!(!role_applied_in(&kimi_home, &pack, &scope));
        std::fs::remove_dir_all(&root).ok();
    }

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("adc-roles-{}-{}", tag, uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_pack(dir: &Path, id: &str, name: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(
            dir.join(format!("{}.json", id)),
            format!(
                r#"{{"id":"{}","name":"{}","description":"d","category":"qa"}}"#,
                id, name
            ),
        )
        .unwrap();
    }

    fn test_pack(id: &str) -> RolePack {
        RolePack {
            id: id.to_string(),
            name: "测试包".to_string(),
            description: "d".to_string(),
            category: "qa".to_string(),
            steps: vec![],
            agents: vec![],
            commands: vec![],
            memory: None,
            applied: false,
            claude_applied: false,
            codex_applied: false,
            kimi_applied: false,
            source: String::new(),
        }
    }

    #[test]
    fn load_merges_dirs_and_later_overrides_same_id() {
        let root = temp_root("merge");
        let a = root.join("a");
        let b = root.join("b");
        write_pack(&a, "x", "A");
        write_pack(&a, "y", "Y");
        write_pack(&b, "x", "B");
        let (c, errors) = load(&[(a, "builtin"), (b, "user")]);
        assert!(errors.is_empty());
        assert_eq!(c.packs.len(), 2);
        let x = c.packs.iter().find(|p| p.id == "x").unwrap();
        assert_eq!(x.name, "B", "后者目录应覆盖同 id 包");
        assert_eq!(x.source, "user");
        let y = c.packs.iter().find(|p| p.id == "y").unwrap();
        assert_eq!(y.source, "builtin");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn load_bad_json_goes_to_errors_without_aborting() {
        let root = temp_root("bad");
        let dir = root.join("roles");
        write_pack(&dir, "good", "Good");
        std::fs::write(dir.join("bad.json"), "{ not json").unwrap();
        let (c, errors) = load(&[(dir, "user")]);
        assert_eq!(c.packs.len(), 1, "坏文件不应中断其它包加载");
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("bad.json"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn save_and_delete_user_role_roundtrip() {
        let root = temp_root("crud");
        let data_dir = root.join("data");
        let mut pack = test_pack("my-pack");
        pack.agents.push(TemplateFile {
            name: "dev-1".to_string(),
            content: "x".to_string(),
        });
        save_user(&data_dir, &pack).unwrap();

        let (c, errors) = load(&pack_sources(None, &data_dir));
        assert!(errors.is_empty());
        let saved = c.packs.iter().find(|p| p.id == "my-pack").unwrap();
        assert_eq!(saved.source, "user");
        assert_eq!(saved.agents.len(), 1);

        // 非法输入拒绝
        assert!(save_user(&data_dir, &test_pack("Bad_ID")).is_err());
        assert!(save_user(&data_dir, &test_pack("")).is_err());
        let mut bad = test_pack("ok-id");
        bad.name = "  ".to_string();
        assert!(save_user(&data_dir, &bad).is_err());
        let mut bad = test_pack("ok-id");
        bad.category = "".to_string();
        assert!(save_user(&data_dir, &bad).is_err());
        let mut bad = test_pack("ok-id");
        bad.commands.push(TemplateFile {
            name: "../evil".to_string(),
            content: "x".to_string(),
        });
        assert!(save_user(&data_dir, &bad).is_err());
        assert!(!user_roles_dir(&data_dir).join("ok-id.json").exists());

        delete_user(&data_dir, "my-pack").unwrap();
        assert!(!user_roles_dir(&data_dir).join("my-pack.json").exists());
        assert!(delete_user(&data_dir, "my-pack").is_err());
        assert!(delete_user(&data_dir, "../evil").is_err());
        std::fs::remove_dir_all(&root).ok();
    }
}

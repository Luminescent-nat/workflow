//! Editable project teams. The leader assigns work once and the scheduler delivers
//! predecessor results along the saved edges before one project-wide review.
use super::workspace_paths::{canonical_workspace, overlaps};
use super::*;
use std::collections::HashSet;
pub(crate) mod local;
mod collaboration;
pub mod preflight;
pub use collaboration::PeerExchange;

#[cfg(test)]
mod tests;

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Leader,
    Worker,
    Reviewer,
}

impl Role {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Leader => "leader",
            Self::Worker => "worker",
            Self::Reviewer => "reviewer",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ExternalCli {
    pub program: String,
    pub args: Vec<String>,
    pub home_env: String,
    pub key_env: String,
    #[serde(default)]
    pub key_target: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct TeamNode {
    pub id: String,
    pub name: String,
    pub role: Role,
    pub agent: AgentSpec,
    pub directory: String,
    pub x: f64,
    pub y: f64,
    pub external: Option<ExternalCli>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct Link {
    pub from: String,
    pub to: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct TeamDesign {
    pub nodes: Vec<TeamNode>,
    pub edges: Vec<Link>,
    pub verification_command: Option<String>,
    pub budget: DeliveryBudget,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct MemberResult {
    pub node_id: String,
    pub name: String,
    pub evidence: StageEvidence,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub handoffs: Vec<Handoff>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Handoff {
    pub from: String,
    pub summary: String,
}

fn workspace_scope(root: &Path, relative: &str) -> Result<PathBuf, String> {
    if Path::new(relative).components().any(|c| {
        !matches!(
            c,
            std::path::Component::Normal(_) | std::path::Component::CurDir
        )
    }) {
        return Err(format!("工作目录必须位于注册工作区内：{relative}"));
    }
    let canonical = canonical_workspace(&root.join(relative))?;
    if !canonical.starts_with(canonical_workspace(root)?) {
        return Err(format!("工作目录在工作区之外：{relative}"));
    }
    Ok(canonical)
}

impl TeamDesign {
    fn role(&self, role: Role) -> Result<&TeamNode, String> {
        self.nodes
            .iter()
            .find(|n| n.role == role)
            .ok_or_else(|| "缺少团队角色".into())
    }

    fn workers(&self) -> impl Iterator<Item = &TeamNode> {
        self.nodes.iter().filter(|n| n.role == Role::Worker)
    }

    fn upstream<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a str> {
        self.edges
            .iter()
            .filter(move |e| e.to == id)
            .map(|e| e.from.as_str())
    }

    fn validate(&self) -> Result<(), String> {
        if !(3..=10).contains(&self.nodes.len()) || self.edges.len() > 45 {
            return Err("团队需要一个主节点、1–8 个执行节点和一个审核节点".into());
        }
        let mut ids = HashSet::new();
        for n in &self.nodes {
            validate_id(&n.id)?;
            if n.id.bytes().any(|b| b.is_ascii_uppercase())
                || !ids.insert(n.id.as_str())
                || n.name.trim().is_empty()
                || n.name.chars().count() > 64
                || !n.x.is_finite()
                || !n.y.is_finite()
                || n.agent.instructions.chars().count() > 1000
            {
                return Err("节点 ID、名称、坐标或职责无效".into());
            }
        }
        let leader = self.role(Role::Leader)?;
        let reviewer = self.role(Role::Reviewer)?;
        if self.workers().count() + 2 != self.nodes.len() {
            return Err("主节点和审核节点各需一个".into());
        }
        let mut edges = HashSet::new();
        for e in &self.edges {
            if !ids.contains(e.from.as_str())
                || !ids.contains(e.to.as_str())
                || e.from == reviewer.id
                || e.to == leader.id
                || e.from == e.to
                || !edges.insert(e)
            {
                return Err("连线重复、方向错误或端点无效".into());
            }
        }
        let mut reached = HashSet::from([leader.id.as_str()]);
        for _ in &self.nodes {
            for n in &self.nodes {
                let mut inputs = self.upstream(&n.id).peekable();
                if inputs.peek().is_some() && inputs.all(|id| reached.contains(id)) {
                    reached.insert(&n.id);
                }
            }
        }
        if reached.len() != ids.len()
            || self
                .workers()
                .any(|n| !self.edges.iter().any(|e| e.from == n.id))
        {
            return Err("每个执行节点均需位于主节点至审核节点的路径上，连线不能成环".into());
        }
        Ok(())
    }
}

fn valid_env(name: &str) -> bool {
    name.is_empty()
        || (name.len() <= 96
            && name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
}

// Resolve the program before changing cwd so a project file cannot shadow it.
fn installed(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|p| p.is_absolute())
        .map(|dir| {
            dir.join(if cfg!(windows) {
                format!("{name}.exe")
            } else {
                name.to_string()
            })
        })
        .find(|p| p.is_file())
}

fn external_command(program: &str) -> Result<Command, String> {
    let requested = Path::new(program);
    let mut path = requested.to_path_buf();
    if !requested.is_absolute() {
        let package = match program {
            "gemini" => "@google/gemini-cli",
            "opencode" => "opencode-ai",
            "aider" => "",
            _ => return Err("请选择可执行文件的绝对路径".into()),
        };
        if let Some(exe) = installed(program) {
            return Ok(Command::new(exe));
        }
        let dirs = std::env::var_os("PATH").unwrap_or_default();
        let entry = std::env::split_paths(&dirs)
            .filter(|p| p.is_absolute())
            .find_map(|dir| {
                let root = dir.join("node_modules").join(package);
                let meta: Value =
                    serde_json::from_slice(&fs::read(root.join("package.json")).ok()?).ok()?;
                let bin = meta["bin"]
                    .as_str()
                    .or_else(|| meta["bin"][program].as_str())?;
                let path = root.join(bin);
                path.is_file().then_some(path)
            });
        path = entry.ok_or_else(|| format!("找不到 {program}，请安装后重试或选择其可执行文件"))?;
    }
    if !path.is_file() {
        return Err(format!("CLI 文件不存在：{}", path.display()));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "js" | "mjs" | "cjs")
        || (cfg!(windows) && ext.is_empty() && !requested.is_absolute())
    {
        let mut cmd = Command::new(installed("node").ok_or("找不到 Node.js")?);
        cmd.arg(path);
        return Ok(cmd);
    }
    if cfg!(windows) && ext != "exe" {
        return Err("请选择原生 exe 或 Node.js CLI 入口文件".into());
    }
    Ok(Command::new(path))
}

fn check_external(node: &TeamNode, spec: &ExternalCli) -> Result<(), String> {
    if node.role != Role::Worker || node.agent.tool != "external" {
        return Err("外部 CLI 需要执行节点".into());
    }
    external_command(&spec.program).map_err(|e| format!("{}：{e}", node.name))?;
    if !valid_env(&spec.home_env)
        || !valid_env(&spec.key_env)
        || !valid_env(&spec.key_target)
        || (!spec.key_target.is_empty()
            && (spec.key_env.is_empty() || spec.key_target.eq_ignore_ascii_case(&spec.home_env)))
        || (!spec.key_env.is_empty() && spec.key_env == spec.home_env)
        || spec.args.len() > 64
        || spec.args.iter().any(|a| a.len() > 2048 || a.contains('\0'))
    {
        return Err(format!("{}：CLI 参数或环境变量名无效", node.name));
    }
    if spec
        .args
        .iter()
        .any(|a| a.contains("{prompt}") && a != "{prompt}")
    {
        return Err("请把 {prompt} 放在独立的参数行".into());
    }
    if node
        .agent
        .model
        .as_deref()
        .is_some_and(|m| !m.trim().is_empty())
        && !spec.args.iter().any(|a| a.contains("{model}"))
    {
        return Err("自定义 CLI 的模型覆盖需要在启动参数中引用 {model}".into());
    }
    if !spec.key_env.is_empty() && std::env::var(&spec.key_env).unwrap_or_default().is_empty() {
        return Err(format!("{}：未设置环境变量 {}", node.name, spec.key_env));
    }
    if spec.args.iter().any(|a| a.contains("{model}"))
        && node.agent.model.as_deref().unwrap_or("").trim().is_empty()
    {
        return Err(format!("{}：参数需要模型名称", node.name));
    }
    Ok(())
}

pub(crate) fn design_secrets(
    design: &TeamDesign,
    providers: &[Provider],
) -> Result<Vec<String>, String> {
    let mut keys: Vec<_> = providers
        .iter()
        .filter(|p| !p.key.is_empty())
        .map(|p| p.key.clone())
        .collect();
    for e in design.nodes.iter().filter_map(|n| n.external.as_ref()) {
        if valid_env(&e.key_env) && !e.key_env.is_empty() {
            if let Ok(secret) = std::env::var(&e.key_env) {
                if !secret.is_empty() {
                    keys.push(secret);
                }
            }
        }
    }
    let raw = serde_json::to_string(design).map_err(|e| e.to_string())?;
    if raw.len() > 180_000 || design.nodes.len() > 10 || keys.iter().any(|key| raw.contains(key)) {
        return Err("画布过大或包含已配置密钥".into());
    }
    Ok(keys)
}

pub fn start(
    dispatcher: &Dispatcher,
    data_dir: &Path,
    workspace_id: String,
    objective: String,
    design: TeamDesign,
    workspaces: &[Workspace],
    providers: &[Provider],
) -> Result<DeliveryRun, String> {
    start_with_interaction(
        dispatcher,
        data_dir,
        workspace_id,
        objective,
        design,
        workspaces,
        providers,
        Interaction::Automatic,
    )
}

/// 发布团队任务；interaction 省略（Automatic）时与旧 IPC 行为完全一致。
pub fn start_with_interaction(
    dispatcher: &Dispatcher,
    data_dir: &Path,
    workspace_id: String,
    objective: String,
    mut design: TeamDesign,
    workspaces: &[Workspace],
    providers: &[Provider],
    interaction: Interaction,
) -> Result<DeliveryRun, String> {
    design.validate()?;
    let workspace = workspaces
        .iter()
        .find(|w| w.id == workspace_id)
        .ok_or("请选择已注册的工作区")?;
    let root = Path::new(&workspace.project_path);
    if objective.trim().is_empty() || objective.chars().count() > 4000 {
        return Err("请输入 1–4000 字的工程任务".into());
    }
    let mut keys = design_secrets(&design, providers)?;
    let mut resolved = providers.to_vec();
    let mut local_profiles = HashMap::new();
    for n in &mut design.nodes {
        workspace_scope(root, &n.directory)?;
        if n.role != Role::Worker && !n.directory.is_empty() {
            return Err("规划和审核节点需要项目根目录".into());
        }
        if let Some(spec) = &n.external {
            check_external(n, spec)?;
        } else {
            if !preflight::executable(&n.agent.tool) {
                return Err(format!("{}：未找到所选 CLI，请先安装或更换连接", n.name));
            }
            if n.agent.provider_id == local::ID {
                let profile = local::LocalProfile::load(&n.agent.tool, n.agent.model.as_deref())
                    .map_err(|e| format!("{}：{e}", n.name))?;
                keys.extend(profile.secrets.iter().filter(|s| !s.is_empty()).cloned());
                n.agent.model = profile.model.clone();
                if !resolved
                    .iter()
                    .any(|p| p.id == local::ID && p.tool == n.agent.tool)
                {
                    resolved.push(Provider {
                        id: local::ID.into(),
                        name: "Local CLI".into(),
                        tool: n.agent.tool.clone(),
                        model: None,
                        key: String::new(),
                        base_url: String::new(),
                        active: false,
                        wire_api: None,
                    });
                }
                local_profiles.insert(n.id.clone(), profile);
            }
            let provider = validate_agent(&n.agent, &resolved)?;
            n.agent.model = n
                .agent
                .model
                .take()
                .filter(|m| !m.trim().is_empty())
                .or(provider.model);
        }
    }
    let serialized = serde_json::to_string(&design).map_err(|e| e.to_string())?;
    if keys
        .iter()
        .any(|key| objective.contains(key) || serialized.contains(key))
    {
        return Err("画布或任务包含已配置密钥，请使用环境变量名".into());
    }
    let leader = design.role(Role::Leader)?.agent.clone();
    let reviewer = design.role(Role::Reviewer)?.agent.clone();
    // Legacy summary fields are still supplied; the team snapshot drives execution.
    let first = design.workers().next().ok_or("缺少执行节点")?.agent.clone();
    let mut run = prepare_run(
        NewDeliveryRun {
            title: objective
                .trim()
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(80)
                .collect(),
            objective: objective.clone(),
            workspace_id,
            acceptance_criteria: vec![objective],
            verification_command: design.verification_command.clone(),
            leader: leader.clone(),
            worker: if first.tool == "external" {
                leader
            } else {
                first.clone()
            },
            reviewer,
            budget: design.budget.clone(),
        },
        workspaces,
        &resolved,
    )?;
    run.worker = first;
    let canonical = canonical_workspace(root)?;
    run.workspace_path = dunce::simplified(&canonical).to_string_lossy().into_owned();
    run.provider_keys = keys;
    run.team = Some(design);
    run.interaction = interaction;
    let directory = run_dir(data_dir, &run.id);
    fs::create_dir_all(data_dir.join("deliveries")).map_err(|e| e.to_string())?;
    fs::create_dir(&directory).map_err(|e| e.to_string())?;
    // 任务室句柄在发布时注册：排队期间即可接收持久化消息，执行器共享同一把锁。
    let run_id = run.id.clone();
    room::register(data_dir, &run_id, run.provider_keys.clone());
    let prepared = (|| {
        for (id, profile) in local_profiles {
            profile.install(&directory.join("homes").join(id))?;
        }
        dispatcher.schedule_team(data_dir, run, &resolved)
    })();
    if prepared.is_err() {
        room::unregister(&run_id);
        fs::remove_dir_all(directory).map_err(|e| format!("创建失败，清理角色配置失败：{e}"))?;
    }
    prepared
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Assignment {
    node_id: String,
    task: String,
    acceptance: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    clarification: Option<Clarification>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Clarification {
    question: String,
    choices: Vec<String>,
}

impl Clarification {
    fn valid(&self) -> bool {
        !self.question.trim().is_empty()
            && self.question.chars().count() <= 300
            && (2..=3).contains(&self.choices.len())
            && self.choices.iter().all(|s| !s.trim().is_empty() && s.chars().count() <= 100)
    }
}

pub(super) fn parse_plan(text: &str, design: &TeamDesign) -> Result<HashMap<String, Assignment>, String> {
    let text = text.trim();
    let json = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
        .and_then(|s| s.trim().strip_suffix("```"))
        .unwrap_or(text)
        .trim();
    let assignments: Vec<Assignment> =
        serde_json::from_str(json).map_err(|_| "主节点未返回有效 JSON 分工表")?;
    let mut tasks = HashMap::new();
    for a in assignments {
        if !design.workers().any(|n| n.id == a.node_id)
            || a.task.trim().is_empty()
            || a.acceptance.trim().is_empty()
            || a.task.chars().count() > 2000
            || a.acceptance.chars().count() > 500
            || a.clarification.as_ref().is_some_and(|q| !q.valid())
            || tasks.insert(a.node_id.clone(), a).is_some()
        {
            return Err("分工表含未知、重复或无有效任务和验收标准的节点".into());
        }
    }
    if tasks.len() != design.workers().count() {
        return Err("分工表遗漏已连接的执行节点".into());
    }
    Ok(tasks)
}

fn call(
    run: &DeliveryRun,
    dir: &Path,
    n: &TeamNode,
    providers: &[Provider],
    attempt: Option<u32>,
    prompt: String,
) -> StageEvidence {
    call_worker(run, dir, n, providers, attempt, prompt, None, None)
}

/// 团队节点调用扩展：session/observer 仅作用于内置 Claude worker（任务室流式事件与续问）。
/// 外部 CLI 与其他内置 CLI 保持原参数与下次调用消费语义。
fn call_worker(
    run: &DeliveryRun,
    dir: &Path,
    n: &TeamNode,
    providers: &[Provider],
    attempt: Option<u32>,
    prompt: String,
    session: Option<(String, bool)>,
    observer: Option<StreamObserver>,
) -> StageEvidence {
    let role = n.role.as_str();
    if let Some(spec) = &n.external {
        let home = run_dir(dir, &run.id).join("homes").join(&n.id);
        let mut stage = failed_stage(role, String::new());
        stage.tool = "external".into();
        stage.model = n.agent.model.clone();
        stage.attempt = attempt;
        stage.prompt = truncate_chars(&prompt, MAX_PROMPT_CHARS);
        if let Err(e) = fs::create_dir_all(&home) {
            stage.stderr = e.to_string();
            return stage;
        }
        let mut cmd = match external_command(&spec.program) {
            Ok(cmd) => cmd,
            Err(e) => {
                stage.stderr = e;
                return stage;
            }
        };
        let model = n.agent.model.as_deref().unwrap_or("");
        let mut via_arg = false;
        for arg in &spec.args {
            // A task remains a single OS argument and is never parsed as command text.
            if arg == "{prompt}" {
                via_arg = true;
                cmd.arg(&stage.prompt);
            } else {
                cmd.arg(
                    arg.replace("{model}", model)
                        .replace("{home}", &home.to_string_lossy()),
                );
            }
        }
        cmd.stdin(Stdio::null())
            .current_dir(&run.workspace_path)
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("XDG_CACHE_HOME", home.join("cache"));
        #[cfg(windows)]
        cmd.env("APPDATA", home.join("roaming"))
            .env("LOCALAPPDATA", home.join("local"));
        if !spec.home_env.is_empty() {
            cmd.env(&spec.home_env, &home);
        }
        if !spec.key_target.is_empty() {
            match std::env::var(&spec.key_env) {
                Ok(secret) if !secret.is_empty() => {
                    cmd.env(&spec.key_target, secret);
                }
                _ => {
                    stage.stderr = format!("缺少凭证环境变量 {}", spec.key_env);
                    return stage;
                }
            }
        }
        util::apply_fresh_path(&mut cmd);
        let (out, timeout, ms) = capture_process(
            cmd,
            run.budget.stage_timeout_secs,
            (!via_arg).then(|| stage.prompt.clone()),
        );
        stage.finished_at = now();
        stage.duration_ms = ms;
        stage.success = out.success;
        stage.exit_code = out.code;
        stage.timed_out = timeout;
        stage.stdout = truncate_chars(&run.redact(out.stdout), MAX_EVIDENCE_CHARS);
        stage.stderr = truncate_chars(&run.redact(out.stderr), MAX_EVIDENCE_CHARS);
        stage.final_text = stage.stdout.clone();
        return stage;
    }
    match validate_agent(&n.agent, providers) {
        Ok(p) => run_node_agent_inner(
            run, dir, &n.agent, &p, role, &n.id, attempt, prompt,
            n.agent.tool == "claude" && observer.is_some(),
            session.as_ref().map(|(id, resume)| (id.as_str(), *resume)),
            observer,
        ),
        Err(e) => failed_stage(role, e),
    }
}

/// 用户消息块放在 Prompt 末尾，但先把基础 Prompt 截短，保证消息不会被 24000 字符上限裁掉。
/// 只有进程真正启动后调用方才标记 included。
fn with_user_messages(prompt: String, messages: &str) -> String {
    if messages.is_empty() {
        return prompt;
    }
    let block = format!("\n\n用户消息（来自任务室，必须处理并在总结中回应）：\n{messages}");
    let budget = MAX_PROMPT_CHARS.saturating_sub(block.chars().count() + 32);
    format!("{}{}", truncate_chars(&prompt, budget), block)
}

/// 发给工人的已消费决定随交接进入下游（前置截断，受既有 850/600 摘要上限约束）。
fn handoff_with_decisions(text: &str, decisions: &str) -> String {
    if decisions.is_empty() {
        return text.to_string();
    }
    format!("[用户决定] {}\n{}", truncate_chars(decisions, 400), text)
}

fn received_handoffs(stage: &StageEvidence, inputs: Vec<Handoff>, block: &str) -> Vec<Handoff> {
    if !inputs.is_empty() && room::process_ran(stage)
        && stage.prompt.contains(&format!("前置节点交接：{block}\n整体目标："))
    {
        inputs
    } else {
        Vec::new()
    }
}

fn push_decision(decisions: &mut HashMap<String, String>, node_id: &str, messages: &str) {
    if messages.is_empty() {
        return;
    }
    let entry = decisions.entry(node_id.to_owned()).or_default();
    if !entry.is_empty() {
        entry.push('\n');
    }
    entry.push_str(messages);
    if entry.chars().count() > 1_200 {
        // Prefer the most recent clarification when space is limited.
        *entry = entry.chars().skip(entry.chars().count() - 1_200).collect();
    }
}

fn stop_at_boundary(dir: &Path, run: &mut DeliveryRun) -> Result<bool, String> {
    if !room::stopping(&run.id) { return Ok(false); }
    finish(run, DeliveryStatus::Interrupted, Some("已按用户请求停止，保留已完成的改动和证据".into()));
    save(run, dir)?;
    Ok(true)
}

fn checkpoint(dir: &Path, run: &mut DeliveryRun) -> Result<bool, String> {
    if let Some(e) = budget_violation(run) {
        finish(run, DeliveryStatus::BudgetExceeded, Some(e));
        save(run, dir)?;
        return Ok(false);
    }
    if stop_at_boundary(dir, run)? { return Ok(false); }
    touch(run);
    save(run, dir)?;
    Ok(true)
}

fn stage_start(
    dir: &Path,
    run: &mut DeliveryRun,
    status: DeliveryStatus,
    ids: Vec<String>,
) -> Result<(), String> {
    run.status = status;
    run.active_nodes = ids;
    touch(run);
    save(run, dir)
}

pub(super) fn execute_team(
    dir: &Path,
    run: &mut DeliveryRun,
    design: &TeamDesign,
    providers: &[Provider],
) -> Result<(), String> {
    if stop_at_boundary(dir, run)? { return Ok(()); }
    let room = room::handle(&run.id);
    let guided = run.interaction == Interaction::Guided;
    let decisions_only = run.interaction == Interaction::Decisions;
    // 只读 --help 探测本机 Claude 是否支持原生会话；不支持时续问明确标记为上下文后续调用。
    let native_session =
        design.workers().any(|n| n.agent.tool == "claude") && room::claude_native_session();
    room::activity(
        &room,
        None,
        &format!("团队任务开始（{}模式）", if guided { "引导" } else if decisions_only { "关键决策" } else { "自动" }),
    );
    let root = PathBuf::from(&run.workspace_path);
    let leader = design.role(Role::Leader)?;
    let reviewer = design.role(Role::Reviewer)?;
    let roster: Vec<_> = design.nodes.iter().map(|n| serde_json::json!({
        "id": n.id, "name": n.name, "role": n.role.as_str(), "cli": n.agent.tool, "model":n.agent.model,
        "directory":n.directory, "instructions":n.agent.instructions
    })).collect();
    run.started_at = Some(now());
    let (head, diff) = git_evidence(&root);
    run.initial_head = head;
    run.initial_diff = run.redact(diff);
    stage_start(dir, run, DeliveryStatus::Planning, vec![leader.id.clone()])?;
    room::activity(&room, Some(&leader.id), "负责人开始规划");
    // 规划提示词强化：显式枚举合法 worker ID 并给出逐项 JSON 形状模板，防止模型输出
    // leader/reviewer 记录、外层对象或占位字段；parse_plan 校验保持不变。
    // 注意：开头短语与结尾「节点：…\n连线：…」顺序被测试夹具用于角色识别与名册解析，须原样保留。
    let worker_ids: Vec<&str> = design.workers().map(|n| n.id.as_str()).collect();
    let plan_template = serde_json::to_string(
        &design
            .workers()
            .map(|n| serde_json::json!({"node_id": n.id, "task": "", "acceptance": ""}))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let role_scopes = design
        .workers()
        .map(|n| format!("{}（{}）：{}", n.id, n.name, truncate_chars(&n.agent.instructions, 200)))
        .collect::<Vec<_>>()
        .join("；");
    let guidance = if guided || decisions_only {
        r#"仅当有不影响安全和授权范围的产品偏好需要用户选择时，允许在对应执行者这一项额外增加 clarification 字段，例如 {"question":"导出哪些订单？","choices":["全部筛选结果","仅当前页"]}。问题不超过 300 字，2–3 个选项，每项不超过 100 字。无此偏好则省略。task 必须描述无回复时仍可安全执行的默认范围；不得将未回复视为授权、索要凭证或扩大权限。"#
    } else { "" };
    let base_prompt = format!("你是只读工程负责人。根据工程目标、节点职责和有向交接关系拆分工作。仅返回 JSON 数组，每位 worker 恰好一项，字段 node_id、task、acceptance 均为字符串。每个工人都从其 directory 内启动，分配的文件路径应相对该目录，不重复目录前缀。不得自行增加节点或运行命令。每项 task 最多 2000 字，acceptance 最多 500 字。\n允许的 node_id 仅限：{}。输出必须遵循下方模板：恰好 {} 项，node_id 逐一取上述合法值；不得包含负责人或 Reviewer 的记录，不得添加未声明字段、说明文字或占位内容，顶层必须是数组本身，不得包裹任何外层对象。请把模板中空的 task 与 acceptance 替换为该节点职责范围内可执行、可检验的真实任务与验收标准。{guidance}\n模板：{}\n职责范围：{}\n目标：{}\n节点：{}\n连线：{}",
        worker_ids.join("、"), worker_ids.len(), plan_template, role_scopes,
        run.objective, serde_json::to_string(&roster).unwrap(), serde_json::to_string(&design.edges).unwrap());
    let (leader_msgs, leader_seqs) = room::take_queued(&room, &leader.id);
    if stop_at_boundary(dir, run)? { return Ok(()); }
    let plan = call(
        run, dir, leader, providers, None,
        with_user_messages(base_prompt, &leader_msgs),
    );
    if room::process_ran(&plan) {
        room::mark_included(&room, &leader_seqs);
    }
    let planned = if plan.success {
        parse_plan(&plan.final_text, design)
    } else {
        Err(format!("{} 规划失败", leader.name))
    };
    record_model_stage(run, &plan);
    room::output(&room, &leader.id, &plan.final_text);
    room::activity(
        &room,
        Some(&leader.id),
        if planned.is_ok() { "规划完成" } else { "规划失败" },
    );
    run.plan = Some(plan);
    if !checkpoint(dir, run)? {
        return Ok(());
    }
    let tasks = planned?;
    run.acceptance_criteria = design
        .workers()
        .map(|n| format!("{}：{}", n.name, tasks[&n.id].acceptance))
        .collect();
    let mut feedback = String::new();
    // Preserve prior decisions across rework, without re-queuing or sending to siblings.
    let mut node_decisions: HashMap<String, String> = HashMap::new();
    let mut retained: HashMap<&str, String> = HashMap::new();
    let mut sources: HashMap<&str, u32> = HashMap::new();
    let mut retry: Option<HashSet<String>> = None;
    for number in 1..=run.budget.max_attempts {
        if let Some(mut dirty) = retry.take() {
            for n in design.workers() {
                if !retained.contains_key(n.id.as_str()) || !room::take_queued(&room, &n.id).1.is_empty() {
                    dirty.insert(n.id.clone());
                }
            }
            collaboration::invalidate(design, &root, &run.attempts, &mut dirty)?;
            retained.retain(|id, _| !dirty.contains(*id));
        } else {
            retained.clear();
        }
        let reused = retained.keys().map(|id| (id.to_string(), sources[id])).collect();
        for n in design.workers().filter(|n| retained.contains_key(n.id.as_str())) {
            room::activity(&room, Some(&n.id), &format!("第 {number} 轮复用第 {} 轮成果，未重复调用", sources[n.id.as_str()]));
        }
        run.current_attempt = number;
        run.attempts.push(DeliveryAttempt {
            number,
            reused,
            exchanges: Vec::new(),
            members: Vec::new(),
            worker: None,
            review: None,
            verification: None,
            feedback: None,
            passed: false,
        });
        let index = run.attempts.len() - 1;
        let mut done = std::mem::take(&mut retained);
        done.insert(leader.id.as_str(), String::new());
        let mut failure = None;
        while done.len() <= design.workers().count() && failure.is_none() {
            let mut wave = Vec::new();
            let mut paths = Vec::new();
            for n in design
                .workers()
                .filter(|n| !done.contains_key(n.id.as_str()))
            {
                if !design.upstream(&n.id).all(|id| done.contains_key(id)) {
                    continue;
                }
                let path = workspace_scope(&root, &n.directory)?;
                if paths.iter().any(|p: &PathBuf| overlaps(p, &path)) {
                    continue;
                }
                paths.push(path);
                wave.push(n);
            }
            if wave.is_empty() {
                return Err("工作节点无法推进".into());
            }
            let wave_ids: Vec<String> = wave.iter().map(|n| n.id.clone()).collect();
            // 引导模式：每个就绪工人首次调用前独立设门；每个决定只唤醒对应工人。
            // 等待期间不启动供应商进程，不产生模型费用；空闲上限 300 秒后自动继续。
            let waiting: Vec<_> = wave_ids.iter().filter(|id| guided || (decisions_only && number == 1
                && tasks[*id].clarification.is_some() && room::take_queued(&room, id).1.is_empty())).cloned().collect();
            if !waiting.is_empty() {
                // The plan and round are already known; no process is active while waiting.
                stage_start(dir, run, DeliveryStatus::Working, Vec::new())?;
                room::open_gates(&room, &waiting);
                for id in &waiting {
                    room::wait_gate(&room, id);
                }
            }
            if stop_at_boundary(dir, run)? { return Ok(()); }
            let offer_consult = decisions_only && run.attempts.iter().all(|a| a.exchanges.is_empty());
            stage_start(dir, run, DeliveryStatus::Working, wave_ids.clone())?;
            thread::scope(|scope| -> Result<(), String> {
                let (sender, receiver) = std::sync::mpsc::channel();
                for n in wave {
                    let a = &tasks[&n.id];
                    let inputs: Vec<Handoff> = design
                        .upstream(&n.id)
                        .filter(|id| *id != leader.id)
                        .map(|id| Handoff { from: id.into(), summary: truncate_chars(&run.redact(done[id].clone()), 850) })
                        .collect();
                    let handoffs = inputs.iter()
                        .map(|input| format!("{}: {}", input.from, input.summary))
                        .collect::<Vec<_>>()
                        .join("\n");
                    let recipients = design
                        .edges
                        .iter()
                        .filter(|e| e.from == n.id)
                        .filter_map(|e| design.nodes.iter().find(|other| other.id == e.to))
                        .map(|other| other.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    let mut context = run.clone();
                    let cwd = workspace_scope(&root, &n.directory)?;
                    context.workspace_path = dunce::simplified(&cwd).to_string_lossy().into_owned();
                    let cwd = &context.workspace_path;
                    let workspace = &run.workspace_path;
                    let peer = if offer_consult {
                        collaboration::instructions(n, design.workers().filter(|other| wave_ids.contains(&other.id) || done.contains_key(other.id.as_str())))
                    } else { String::new() };
                    let clarification = if guided || decisions_only {
                        a.clarification.as_ref().map(|q| format!(
                            "\n负责人提出的可选偏好：{}。仅按用户明确回复调整，否则遵守原任务，不扩大授权。", q.question
                        )).unwrap_or_default()
                    } else { String::new() };
                    let previous = node_decisions.get(&n.id).map(|text| format!(
                        "\n此前已纳入的用户要求（本轮新要求优先）：{text}"
                    )).unwrap_or_default();
                    let base_prompt = format!("你是交付 Worker {}。工程根目录 {workspace}，你的实际启动目录 {cwd}。任务和验收若使用工程相对路径，应先转换为当前目录相对路径。仅在分配的目录实际写入、核对文件；遇到写入失败要明确报告。禁止 commit、push、reset、rebase 或发布。请向下游节点 {recipients} 报告修改文件、接口、验证与注意事项。\n任务：{}{clarification}{previous}{peer}\n验收：{}\n职责：{}\n上轮反馈：{}\n前置节点交接：{}\n整体目标：{}",
                        n.name, a.task, a.acceptance, n.agent.instructions, truncate_chars(&feedback, 2200), handoffs, run.objective);
                    // 自动/引导共用的持久化消息：只在实际进入本次 Prompt 且进程启动后标记 included。
                    let (msgs, seqs) = room::take_queued(&room, &n.id);
                    let prompt = run.redact(with_user_messages(base_prompt, &msgs));
                    let session = (native_session && n.agent.tool == "claude")
                        .then(|| (uuid::Uuid::new_v4().to_string(), false));
                    if room::stopping(&run.id) { break; }
                    let observer = (n.agent.tool == "claude")
                        .then(|| room::stream_observer(room.clone(), n.id.clone()))
                        .flatten();
                    room::activity(&room, Some(&n.id), &format!("第 {number} 轮开始执行"));
                    let sender = sender.clone();
                    scope.spawn(move || {
                        let evidence =
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                call_worker(
                                    &context, dir, n, providers, Some(number), prompt,
                                    session.clone(), observer,
                                )
                            }))
                            .unwrap_or_else(|_| failed_stage("worker", "执行线程异常".into()));
                        let _ = sender.send((n, evidence, seqs, msgs, session, inputs, handoffs));
                    });
                }
                drop(sender);
                // Commit completed evidence while siblings are still running.
                // This wave is already in flight. Budget is checked before any next wave.
                for (n, stage, seqs, msgs, session, inputs, handoffs) in receiver {
                    // Record only a complete handoff block in a prompt that actually ran.
                    let received = received_handoffs(&stage, inputs, &handoffs);
                    if room::process_ran(&stage) {
                        room::mark_included(&room, &seqs);
                        if !msgs.is_empty() {
                            push_decision(&mut node_decisions, &n.id, &msgs);
                        }
                    }
                    if !stage.success {
                        let error = format!(
                            "{} 执行失败：{} {}",
                            n.name,
                            truncate_chars(&stage.stderr, 1200),
                            truncate_chars(&stage.final_text, 800)
                        );
                        failure
                            .get_or_insert_with(String::new)
                            .push_str(&format!("{error}\n"));
                    }
                    run.active_nodes.retain(|id| id != &n.id);
                    record_model_stage(run, &stage);
                    room::output(&room, &n.id, &stage.final_text);
                    room::activity(
                        &room,
                        Some(&n.id),
                        &format!(
                            "执行{}（退出码 {}）",
                            if stage.success { "成功" } else { "失败" },
                            stage.exit_code.map(|n| n.to_string()).unwrap_or_else(|| "—".into())
                        ),
                    );
                    let mut succeeded = stage.success;
                    let mut handoff = stage.final_text.clone();
                    run.attempts[index].members.push(MemberResult {
                        node_id: n.id.clone(),
                        name: n.name.clone(),
                        handoffs: received,
                        evidence: stage,
                    });
                    save(run, dir)?;
                    // Claude 或关键决策模式下的内置成员，运行中消息：下游/Reviewer 之前最多一次有界续问。
                    // 额外调用先过预算门，独立留证并计入用量；未消费消息保留排队。
                    // 续问失败必须使本轮失败：不释放陈旧交接、不进入下游/审核，保留有限返工。
                    if succeeded && (n.agent.tool == "claude" || (decisions_only && n.external.is_none()))
                        && !room::stopping(&run.id) {
                        let (pending, pseqs) = room::take_queued(&room, &n.id);
                        if !pending.is_empty() {
                            if budget_violation(run).is_some() {
                                room::activity(
                                    &room,
                                    Some(&n.id),
                                    "预算已超，跳过运行中消息续问；消息保留排队",
                                );
                            } else {
                                let native = native_session && session.is_some();
                                room::activity(
                                    &room,
                                    Some(&n.id),
                                    if native {
                                        "运行中消息：一次有界续问（--resume 恢复原生会话）"
                                    } else {
                                        "运行中消息：一次有界续问（上下文后续调用，非原生会话恢复）"
                                    },
                                );
                                let mut context = run.clone();
                                let cwd = workspace_scope(&root, &n.directory)?;
                                context.workspace_path =
                                    dunce::simplified(&cwd).to_string_lossy().into_owned();
                                let cont_prompt = if native {
                                    format!(
                                        "【任务室续问｜原生会话恢复】用户在本次执行期间发来消息：\n{pending}\n请继续完成当前任务，处理这些消息，并更新完成总结（修改文件、验证、遗留风险）。不要执行 git commit、push、reset 或发布。"
                                    )
                                } else {
                                    format!(
                                        "【上下文后续调用｜非原生会话恢复】本次使用上下文后续调用，不是原进程。仅在自己的目录内处理原任务，不扩大范围。\n任务：{}\n验收：{}\n职责：{}\n此前完成总结：\n{}\n用户在本次执行期间发来消息：\n{pending}\n请继续完成当前任务，处理这些消息，并更新完成总结（修改文件、验证、遗留风险）。不要执行 git commit、push、reset 或发布。",
                                        tasks[&n.id].task, tasks[&n.id].acceptance, n.agent.instructions, truncate_chars(&handoff, 3_000)
                                    )
                                };
                                if room::stopping(&run.id) { continue; }
                                run.active_nodes.push(n.id.clone());
                                save(run, dir)?;
                                let cont = call_worker(
                                    &context, dir, n, providers, Some(number), cont_prompt,
                                    session.map(|(id, _)| (id, true)), None,
                                );
                                // 进程真正启动即说明消息已进入实际 Prompt；included 如实标记。
                                if room::process_ran(&cont) {
                                    room::mark_included(&room, &pseqs);
                                    push_decision(&mut node_decisions, &n.id, &pending);
                                }
                                run.active_nodes.retain(|id| id != &n.id);
                                record_model_stage(run, &cont);
                                room::output(&room, &n.id, &cont.final_text);
                                room::activity(
                                    &room,
                                    Some(&n.id),
                                    if cont.success { "续问完成" } else { "续问失败" },
                                );
                                if cont.success {
                                    handoff = cont.final_text.clone();
                                } else {
                                    // 续问失败：本轮不通过，阻断下游与审核，不释放陈旧交接。
                                    // 已纳入的决定由本节点保留，不广播给无关成员。
                                    succeeded = false;
                                    let error = format!(
                                        "{} 运行中续问失败（退出码 {:?}）：{} {}",
                                        n.name,
                                        cont.exit_code,
                                        truncate_chars(&cont.stderr, 1000),
                                        truncate_chars(&cont.final_text, 600)
                                    );
                                    failure
                                        .get_or_insert_with(String::new)
                                        .push_str(&format!("{error}\n"));
                                }
                                run.attempts[index].members.push(MemberResult {
                                    node_id: n.id.clone(),
                                    name: n.name.clone(),
                                    handoffs: Vec::new(),
                                    evidence: cont,
                                });
                                save(run, dir)?;
                            }
                        }
                    }
                    if succeeded {
                        let decisions = node_decisions.get(&n.id).cloned().unwrap_or_default();
                        done.insert(n.id.as_str(), handoff_with_decisions(&handoff, &decisions));
                    }
                }
                Ok(())
            })?;
            room::clear_gates(&room, &wave_ids);
            if !checkpoint(dir, run)? {
                return Ok(());
            }
            for n in design.workers().filter(|n| wave_ids.contains(&n.id)) {
                if done.contains_key(n.id.as_str()) { sources.insert(n.id.as_str(), number); }
            }
            if failure.is_some() {
                // Preserve only successful, independent siblings. An unanswered
                // consultation is never safe to reuse as a completed result.
                let mut dirty = HashSet::new();
                for m in &run.attempts[index].members {
                    if !m.evidence.success || m.evidence.final_text.contains("TEAM_ASK:") {
                        dirty.insert(m.node_id.clone());
                    }
                }
                retry = Some(dirty);
            } else if decisions_only && !collaboration::consult(dir, run, design, providers, &tasks,
                &node_decisions, &wave_ids, &mut done, &mut failure)? { return Ok(()); }
        }
        if failure.is_none() {
            if let Some(cmd) = run.verification_command.clone() {
                stage_start(dir, run, DeliveryStatus::Verifying, Vec::new())?;
                room::activity(&room, None, "确定性验证开始");
                if stop_at_boundary(dir, run)? { return Ok(()); }
                let ev = run_verification(run, number, &cmd);
                room::activity(
                    &room,
                    None,
                    if ev.success { "确定性验证通过" } else { "确定性验证失败" },
                );
                if !ev.success {
                    failure = Some(format!(
                        "验证失败：{}\n{}",
                        truncate_chars(&ev.stdout, 1700),
                        truncate_chars(&ev.stderr, 1700)
                    ));
                }
                run.attempts[index].verification = Some(ev);
                save(run, dir)?;
            }
        }
        if stop_at_boundary(dir, run)? { return Ok(()); }
        if failure.is_none() {
            stage_start(
                dir,
                run,
                DeliveryStatus::Reviewing,
                vec![reviewer.id.clone()],
            )?;
            let (_, diff) = git_evidence(&root);
            run.final_diff = run.redact(diff);
            let summary = design.workers().map(|n| {
                format!("{} [{}] 第 {} 轮：{}", n.name, n.id, sources[n.id.as_str()],
                    truncate_chars(&done[n.id.as_str()], 850))
            }).collect::<Vec<_>>().join("\n");
            let verification = run.attempts[index]
                .verification
                .as_ref()
                .map(|v| {
                    format!(
                        "{}，exit {:?}\n{}\n{}",
                        v.prompt,
                        v.exit_code,
                        truncate_chars(&v.stdout, 1200),
                        truncate_chars(&v.stderr, 800)
                    )
                })
                .unwrap_or_else(|| "未配置验证命令".into());
            room::activity(&room, Some(&reviewer.id), "开始独立验收");
            // 发给工人的已消费决定随交接进入 Reviewer 输入，受大小上限约束。
            let attempt_decisions: Vec<_> = design.workers().filter_map(|n| {
                node_decisions.get(&n.id).map(|text| format!("{}：{text}", n.name))
            }).collect();
            let decisions_section = if attempt_decisions.is_empty() {
                String::new()
            } else {
                format!(
                    "\n用户决定（已随工人交接下发）：{}",
                    truncate_chars(&attempt_decisions.join("\n"), 1_500)
                )
            };
            let base_prompt = format!("你是只读 Reviewer。检查实际文件、所有分工、确定性验证和整体目标。最后一行只写 DELIVERY_VERDICT: PASS 或 DELIVERY_VERDICT: FAIL。失败时列出具体原因；仅当明确知道责任成员时，在 FAIL 前一行写 REWORK_NODES: [\"执行者ID\"]（JSON 数组，只能填上述实际 Worker ID），否则省略并全组返工。\n职责：{}\n目标：{}\n标准：{}\n验证：{}\n交接：{}\nGit 证据：{}{}",
                reviewer.agent.instructions,run.objective,acceptance_text(run),verification,summary,truncate_chars(&run.final_diff,4500),decisions_section);
            let (reviewer_msgs, reviewer_seqs) = room::take_queued(&room, &reviewer.id);
            if stop_at_boundary(dir, run)? { return Ok(()); }
            let ev = call(
                run, dir, reviewer, providers, Some(number),
                with_user_messages(base_prompt, &reviewer_msgs),
            );
            if room::process_ran(&ev) {
                room::mark_included(&room, &reviewer_seqs);
            }
            room::output(&room, &reviewer.id, &ev.final_text);
            let passed = ev.success && parse_verdict(&ev.final_text) == Some(true);
            room::activity(
                &room,
                Some(&reviewer.id),
                if passed { "验收通过" } else { "验收未通过" },
            );
            if !passed {
                if ev.success { retry = collaboration::review_scope(&ev.final_text, design); }
                failure = Some(format!(
                    "{}：{}\n{}",
                    reviewer.name,
                    truncate_chars(&ev.final_text, 1800),
                    truncate_chars(&ev.stderr, 500)
                ));
            }
            record_model_stage(run, &ev);
            run.attempts[index].review = Some(ev);
            if !checkpoint(dir, run)? {
                return Ok(());
            }
        }
        if let Some(error) = failure {
            feedback = error;
            run.attempts[index].feedback = Some(feedback.clone());
            done.remove(leader.id.as_str());
            retained = done;
            let reason = if number >= run.budget.max_attempts { "已达轮次上限" }
                else if retry.is_some() { "按失败节点、目录与依赖检查返工范围" } else { "无法安全定位，整组返工" };
            room::activity(&room, None, &format!("第 {number} 轮未通过；{reason}"));
            save(run, dir)?;
        } else {
            run.attempts[index].passed = true;
            finish(run, DeliveryStatus::Passed, None);
            return save(run, dir);
        }
    }
    Err(format!("已用尽返工轮数。{feedback}"))
}

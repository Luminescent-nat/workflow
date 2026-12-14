//! 多 CLI 交付运行：任务契约、隔离执行、确定性验证、独立验收、预算与证据。
//!
//! 每次运行使用独立的 JSON 文件和 CLI 配置目录。运行记录不保存 API Key；
//! 供应商密钥只写入该次运行的 CLI home，删除运行时一并删除。

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::graph::{DeliveryGraph, EdgeCondition, GraphNode, NodeKind};
use crate::providers::{self, Provider};
use crate::util::{self, CmdOutput};
use crate::workspaces::Workspace;

mod dispatch;
pub mod team;
pub mod catalog;
pub mod room;
mod workspace_paths;
pub use dispatch::Dispatcher;

/// 流式输出观察者：逐行接收子进程 stdout（公开结构化事件），用于任务室真实活动事件。
pub(crate) type StreamObserver = Arc<dyn Fn(&str) + Send + Sync>;

const MAX_EVIDENCE_CHARS: usize = 200_000;
const MAX_PROMPT_CHARS: usize = 24_000;

/// Kimi 只读角色(Leader/Reviewer)的 agent 定义:工具白名单 + 禁止委派子代理。
/// 内置 plan/explore 作为主代理时仍可委派可写子代理,故用显式文件硬性收紧。
const READ_ONLY_KIMI_AGENT: &str = "---\nname: delivery-readonly\ndescription: Read-only delivery leader and reviewer agent\ntools:\n  - Read\n  - Grep\n  - Glob\nsubagents: []\n---\n${base_prompt}\n\nYou are bound to a read-only delivery role. Only read, search and inspect the workspace. Never modify files or run shell commands. Follow the task prompt and output the required conclusion.\n";

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryStatus {
    Queued,
    Planning,
    Working,
    Verifying,
    Reviewing,
    Passed,
    Failed,
    BudgetExceeded,
    Interrupted,
}

impl DeliveryStatus {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Passed | Self::Failed | Self::BudgetExceeded | Self::Interrupted
        )
    }
}

/// 团队任务交互模式：自动（消息下次调用消费）或引导（就绪工人首次调用前设门）。
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Interaction {
    #[default]
    Automatic,
    Decisions,
    Guided,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AgentSpec {
    /// "claude" | "codex" | "kimi"
    pub tool: String,
    pub provider_id: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub instructions: String,
    /// 每百万输入 Token 的用户自定义价格，0 表示未配置。
    #[serde(default)]
    pub input_price_per_million: f64,
    /// 每百万输出 Token 的用户自定义价格，0 表示未配置。
    #[serde(default)]
    pub output_price_per_million: f64,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct DeliveryBudget {
    pub max_tokens: Option<u64>,
    pub max_cost_usd: Option<f64>,
    pub max_attempts: u32,
    pub stage_timeout_secs: u64,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    /// CLI 未上报 usage 时为 false；缺失绝不能按 0 消耗展示。
    pub reported: bool,
    /// True when both the input and output token counts are available.
    #[serde(default)]
    pub breakdown_reported: bool,
    pub reported_cost_usd: Option<f64>,
}

impl Usage {
    fn add(&mut self, other: &Usage) {
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.total_tokens = self.total_tokens.saturating_add(other.total_tokens);
        if other.reported {
            self.breakdown_reported = (!self.reported || self.breakdown_reported) && other.breakdown_reported;
            self.reported = true;
        }
        if let Some(cost) = other.reported_cost_usd {
            *self.reported_cost_usd.get_or_insert(0.0) += cost;
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct StageEvidence {
    pub id: String,
    /// leader | worker | verification | reviewer
    pub kind: String,
    pub attempt: Option<u32>,
    pub tool: String,
    pub model: Option<String>,
    pub started_at: String,
    pub finished_at: String,
    pub duration_ms: u64,
    pub success: bool,
    pub timed_out: bool,
    pub exit_code: Option<i32>,
    pub prompt: String,
    pub stdout: String,
    pub stderr: String,
    pub final_text: String,
    pub usage: Usage,
    pub estimated_cost_usd: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct DeliveryAttempt {
    /// Source round for carried-forward results. No duplicated usage or synthetic stage.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub reused: std::collections::BTreeMap<String, u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exchanges: Vec<team::PeerExchange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<team::MemberResult>,
    pub number: u32,
    pub worker: Option<StageEvidence>,
    pub verification: Option<StageEvidence>,
    pub review: Option<StageEvidence>,
    pub passed: bool,
    pub feedback: Option<String>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct DeliveryRun {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assurance: Option<Assurance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<team::TeamDesign>,
    /// 旧记录无此字段时按自动模式读取，无需迁移。
    #[serde(default)]
    pub interaction: Interaction,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub active_nodes: Vec<String>,
    #[serde(skip)]
    provider_keys: Vec<String>,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch_id: Option<String>,
    pub title: String,
    pub objective: String,
    pub workspace_id: String,
    pub workspace_path: String,
    pub acceptance_criteria: Vec<String>,
    pub verification_command: Option<String>,
    pub leader: AgentSpec,
    pub worker: AgentSpec,
    pub reviewer: AgentSpec,
    pub budget: DeliveryBudget,
    pub status: DeliveryStatus,
    pub current_attempt: u32,
    pub created_at: String,
    pub updated_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub plan: Option<StageEvidence>,
    pub attempts: Vec<DeliveryAttempt>,
    pub usage: Usage,
    pub estimated_cost_usd: Option<f64>,
    #[serde(default)]
    pub cost_complete: bool,
    /// 所有已执行模型阶段均有 usage 时才为 true。
    pub usage_complete: bool,
    pub error: Option<String>,
    pub initial_head: Option<String>,
    pub final_head: Option<String>,
    pub initial_diff: String,
    pub final_diff: String,
}

#[derive(Clone, Deserialize)]
pub struct NewDeliveryRun {
    pub title: String,
    pub objective: String,
    pub workspace_id: String,
    pub acceptance_criteria: Vec<String>,
    pub verification_command: Option<String>,
    pub leader: AgentSpec,
    pub worker: AgentSpec,
    pub reviewer: AgentSpec,
    pub budget: DeliveryBudget,
}

fn now() -> String {
    chrono::Local::now().to_rfc3339()
}

fn run_dir(data_dir: &Path, id: &str) -> PathBuf {
    data_dir.join("deliveries").join(id)
}

fn run_path(data_dir: &Path, id: &str) -> PathBuf {
    run_dir(data_dir, id).join("run.json")
}

fn validate_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err("交付运行 ID 无效".into());
    }
    Ok(())
}

pub fn save(run: &DeliveryRun, data_dir: &Path) -> Result<(), String> {
    let value = serde_json::to_value(run).map_err(|e| e.to_string())?;
    util::write_json(&run_path(data_dir, &run.id), &value)
}

pub fn load(data_dir: &Path, id: &str) -> Result<DeliveryRun, String> {
    validate_id(id)?;
    let value = util::read_json(&run_path(data_dir, id))?;
    let legacy = value.get("cost_complete").is_none();
    let mut run: DeliveryRun = serde_json::from_value(value).map_err(|e| format!("读取交付运行失败: {}", e))?;
    if legacy {
        run.normalize_legacy_costs();
    }
    // Never trust a cached label from a prior schema or an imported file.
    run.assurance = assurance(&run);
    Ok(run)
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Assurance { Verified, ReviewOnly, Incomplete }

fn assurance(run: &DeliveryRun) -> Option<Assurance> {
    if run.status != DeliveryStatus::Passed { return None; }
    let Some(last) = run.attempts.last() else { return Some(Assurance::Incomplete) };
    if !last.passed || !last.review.as_ref().is_some_and(|v| v.success && parse_verdict(&v.final_text) == Some(true)) {
        return Some(Assurance::Incomplete);
    }
    Some(match (&run.verification_command, &last.verification) {
        (Some(_), Some(v)) if v.success && v.exit_code == Some(0) && !v.timed_out => Assurance::Verified,
        (None, None) => Assurance::ReviewOnly,
        _ => Assurance::Incomplete,
    })
}

pub fn list(data_dir: &Path) -> Vec<DeliveryRun> {
    let root = data_dir.join("deliveries");
    let mut runs = fs::read_dir(root)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| {
            let id = entry.file_name().to_string_lossy().to_string();
            load(data_dir, &id).ok()
        })
        .collect::<Vec<_>>();
    runs.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    runs
}

fn validate_agent(agent: &AgentSpec, providers: &[Provider]) -> Result<Provider, String> {
    if !matches!(agent.tool.as_str(), "claude" | "codex" | "kimi") {
        return Err(format!("不支持的 CLI: {}", agent.tool));
    }
    if !agent.input_price_per_million.is_finite()
        || !agent.output_price_per_million.is_finite()
        || agent.input_price_per_million < 0.0
        || agent.output_price_per_million < 0.0
    {
        return Err("模型价格必须是非负有限数值".into());
    }
    providers
        .iter()
        .find(|p| p.id == agent.provider_id && p.tool == agent.tool)
        .cloned()
        .ok_or_else(|| format!("{} 角色没有选择匹配的供应商", agent.tool))
}

fn prepare_run(
    mut input: NewDeliveryRun,
    workspaces: &[Workspace],
    providers: &[Provider],
) -> Result<DeliveryRun, String> {
    input.title = input.title.trim().to_string();
    input.objective = input.objective.trim().to_string();
    input.acceptance_criteria = input
        .acceptance_criteria
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if input.title.is_empty() || input.title.chars().count() > 120 {
        return Err("交付标题不能为空且不能超过 120 个字符".into());
    }
    if input.objective.is_empty() || input.objective.chars().count() > 20_000 {
        return Err("交付目标不能为空且不能超过 20000 个字符".into());
    }
    if input.acceptance_criteria.is_empty() {
        return Err("至少需要一条可检查的验收标准".into());
    }
    if input.acceptance_criteria.iter().map(|s| s.chars().count()).sum::<usize>() > 10_000 {
        return Err("验收标准总长度不能超过 10000 个字符".into());
    }
    if !(1..=5).contains(&input.budget.max_attempts) {
        return Err("返工次数范围为 1 到 5 次".into());
    }
    if !(30..=7200).contains(&input.budget.stage_timeout_secs) {
        return Err("单阶段超时范围为 30 到 7200 秒".into());
    }
    if input
        .verification_command
        .as_deref()
        .is_some_and(|c| c.chars().count() > 8_000)
    {
        return Err("验证命令不能超过 8000 字符（Windows cmd 命令行长度限制）".into());
    }
    if input.budget.max_tokens == Some(0) {
        return Err("Token 预算必须大于 0，或留空表示不限".into());
    }
    if input
        .budget
        .max_cost_usd
        .is_some_and(|v| !v.is_finite() || v <= 0.0)
    {
        return Err("费用预算必须大于 0，或留空表示不限".into());
    }

    let workspace = workspaces
        .iter()
        .find(|w| w.id == input.workspace_id)
        .cloned()
        .ok_or_else(|| "请选择已注册的工作区".to_string())?;
    let project = PathBuf::from(&workspace.project_path);
    if !project.is_dir() {
        return Err(format!("工作区目录不存在: {}", workspace.project_path));
    }

    let leader_provider = validate_agent(&input.leader, providers)?;
    let worker_provider = validate_agent(&input.worker, providers)?;
    let reviewer_provider = validate_agent(&input.reviewer, providers)?;
    for (agent, provider) in [
        (&mut input.leader, leader_provider),
        (&mut input.worker, worker_provider),
        (&mut input.reviewer, reviewer_provider),
    ] {
        if agent.model.as_deref().unwrap_or("").trim().is_empty() {
            agent.model = provider.model;
        }
        agent.model = agent.model.as_deref().map(str::trim).filter(|m| !m.is_empty()).map(str::to_owned);
        agent.instructions = agent.instructions.trim().to_string();
    }

    let provider_keys: Vec<String> = providers.iter().filter(|p| !p.key.is_empty()).map(|p| p.key.clone()).collect();
    let free_text = [&input.title, &input.objective, &input.leader.instructions, &input.worker.instructions, &input.reviewer.instructions];
    if free_text.into_iter().chain(&input.acceptance_criteria).chain(&input.verification_command)
        .any(|text| provider_keys.iter().any(|key| text.contains(key))) {
        return Err("交付文本包含已保存的供应商密钥，请移除后重试".into());
    }
    let timestamp = now();
    let id = uuid::Uuid::new_v4().to_string();
    let run = DeliveryRun {
        assurance: None,
        team: None,
        interaction: Interaction::Automatic,
        active_nodes: Vec::new(),
        provider_keys,
        id,
        batch_id: None,
        title: input.title,
        objective: input.objective,
        workspace_id: workspace.id,
        workspace_path: workspace.project_path,
        acceptance_criteria: input.acceptance_criteria,
        verification_command: input
            .verification_command
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        leader: input.leader,
        worker: input.worker,
        reviewer: input.reviewer,
        budget: input.budget,
        status: DeliveryStatus::Queued,
        current_attempt: 0,
        created_at: timestamp.clone(),
        updated_at: timestamp,
        started_at: None,
        finished_at: None,
        plan: None,
        attempts: Vec::new(),
        usage: Usage::default(),
        estimated_cost_usd: None,
        cost_complete: true,
        usage_complete: true,
        error: None,
        initial_head: None,
        final_head: None,
        initial_diff: String::new(),
        final_diff: String::new(),
    };
    Ok(run)
}

#[cfg(test)]
fn create(data_dir: &Path, input: NewDeliveryRun, workspaces: &[Workspace], providers: &[Provider]) -> Result<DeliveryRun, String> {
    let run = prepare_run(input, workspaces, providers)?;
    save(&run, data_dir)?;
    Ok(run)
}

fn touch(run: &mut DeliveryRun) {
    run.updated_at = now();
}

fn finish(run: &mut DeliveryRun, status: DeliveryStatus, error: Option<String>) {
    run.active_nodes.clear();
    run.status = status;
    run.assurance = assurance(run);
    run.error = error;
    run.finished_at = Some(now());
    let workspace = PathBuf::from(&run.workspace_path);
    if workspace.is_dir() {
        let (head, diff) = git_evidence(&workspace);
        run.final_head = head;
        run.final_diff = run.redact(diff);
    }
    touch(run);
}

pub fn delete(data_dir: &Path, id: &str) -> Result<(), String> {
    let run = load(data_dir, id)?;
    if !run.status.is_terminal() {
        return Err("运行尚未结束，不能删除证据".into());
    }
    fs::remove_dir_all(run_dir(data_dir, id)).map_err(|e| format!("删除交付运行失败: {}", e))
}

/// 应用重启后，上次未完成的运行无法继续安全推进，明确标记为中断。
pub fn recover_interrupted(data_dir: &Path) {
    for mut run in list(data_dir) {
        if !run.status.is_terminal() {
            run.status = DeliveryStatus::Interrupted;
            run.active_nodes.clear();
            run.error = Some("应用重启导致运行中断；已保留中断前证据".into());
            run.finished_at = Some(now());
            touch(&mut run);
            let _ = save(&run, data_dir);
            if run.team.is_some() {
                room::finish_run(data_dir, &run.id, DeliveryStatus::Interrupted);
            }
        }
    }
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut result = text.chars().take(max).collect::<String>();
    result.push_str("\n\n…[证据过长，已截断]…");
    result
}

fn u64_field(value: &Value, key: &str) -> Option<u64> {
    value.get(key)?.as_u64().or_else(|| value.get(key)?.as_f64().map(|v| v as u64))
}

fn usage_from_value(value: &Value) -> Usage {
    let input = u64_field(value, "input_tokens").unwrap_or(0);
    let output = u64_field(value, "output_tokens").unwrap_or(0);
    let total = u64_field(value, "total_tokens").unwrap_or(input.saturating_add(output));
    // 字段存在即视为已上报:真实零用量(字段齐全值为 0)不能与"未上报"混淆。
    let reported = value.is_object()
        && (u64_field(value, "input_tokens").is_some()
            || u64_field(value, "output_tokens").is_some()
            || u64_field(value, "total_tokens").is_some());
    Usage {
        input_tokens: input,
        output_tokens: output,
        total_tokens: total,
        reported,
        breakdown_reported: u64_field(value, "input_tokens").is_some() && u64_field(value, "output_tokens").is_some(),
        reported_cost_usd: None,
    }
}

fn claude_usage(value: &Value) -> Usage {
    let mut usage = value.get("usage").map(usage_from_value).unwrap_or_default();
    if let Some(raw) = value.get("usage") {
        // Anthropic reports uncached input, cache writes and cache reads separately.
        let write = u64_field(raw, "cache_creation_input_tokens");
        let read = u64_field(raw, "cache_read_input_tokens");
        usage.input_tokens = usage.input_tokens.saturating_add(write.unwrap_or(0)).saturating_add(read.unwrap_or(0));
        usage.total_tokens = usage.total_tokens.max(usage.input_tokens.saturating_add(usage.output_tokens));
        usage.reported |= write.is_some() || read.is_some();
    }
    usage.reported_cost_usd = value.get("total_cost_usd").and_then(Value::as_f64).filter(|v| *v >= 0.0);
    usage
}

fn content_text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Array(parts) => {
            let text = parts
                .iter()
                .filter_map(|part| {
                    part.get("text")
                        .and_then(Value::as_str)
                        .or_else(|| part.as_str())
                })
                .collect::<Vec<_>>()
                .join("\n");
            (!text.is_empty()).then_some(text)
        }
        _ => None,
    }
}

/// 将不同 CLI 的结构化输出规整为最终文本与用量。无法识别时保留原文并标记 usage 未上报。
fn parse_agent_output(tool: &str, stdout: &str, last_message: Option<String>) -> (String, Usage) {
    match tool {
        "claude" => {
            if let Ok(value) = serde_json::from_str::<Value>(stdout) {
                let text = value
                    .get("result")
                    .and_then(Value::as_str)
                    .unwrap_or(stdout)
                    .to_string();
                let usage = claude_usage(&value);
                return (text, usage);
            }
            // stream-json（任务室 Claude worker）：取最后一条 result 事件的最终文本与用量。
            let mut result_value = None;
            for line in stdout.lines() {
                let Ok(value) = serde_json::from_str::<Value>(line) else {
                    continue;
                };
                if value.get("type").and_then(Value::as_str) == Some("result")
                    && value.get("result").and_then(Value::as_str).is_some()
                {
                    result_value = Some(value);
                }
            }
            if let Some(value) = result_value {
                let text = value
                    .get("result")
                    .and_then(Value::as_str)
                    .unwrap_or(stdout)
                    .to_string();
                let usage = claude_usage(&value);
                return (text, usage);
            }
            (stdout.to_string(), Usage::default())
        }
        "codex" => {
            let mut fallback_text = String::new();
            let mut usage = Usage::default();
            let mut turns = Usage::default();
            for line in stdout.lines() {
                let Ok(value) = serde_json::from_str::<Value>(line) else {
                    continue;
                };
                if let Some(item) = value.get("item") {
                    if item.get("type").and_then(Value::as_str) == Some("agent_message") {
                        if let Some(text) = item.get("text").and_then(Value::as_str) {
                            fallback_text = text.to_string();
                        }
                    }
                }
                if value["type"]=="turn.completed" {
                    if let Some(v)=value.get("usage"){turns.add(&usage_from_value(v));}
                }
                if let Some(value) = value
                    .get("info")
                    .and_then(|i| i.get("total_token_usage"))
                {
                    usage = usage_from_value(value);
                }
            }
            if !usage.reported { usage=turns; }
            let final_text = last_message.filter(|s|!s.trim().is_empty()).unwrap_or_else(||
                if fallback_text.is_empty(){stdout.to_string()}else{fallback_text});
            (final_text, usage)
        }
        "kimi" => {
            // stream-json:每行一个独立 JSON 事件;取最后一条不带工具调用的 assistant 回复。
            // 官方未定义 usage 字段,保持未上报;解析失败保留原文,不猜测 Token。
            let mut final_text = String::new();
            for line in stdout.lines() {
                let Ok(value) = serde_json::from_str::<Value>(line) else {
                    continue;
                };
                if value.get("role").and_then(Value::as_str) != Some("assistant") {
                    continue;
                }
                let no_tools = value
                    .get("tool_calls")
                    .map(|t| t.is_null() || t.as_array().is_some_and(|a| a.is_empty()))
                    .unwrap_or(true);
                if !no_tools {
                    continue;
                }
                if let Some(content) = value.get("content").and_then(Value::as_str) {
                    if !content.trim().is_empty() {
                        final_text = content.to_string();
                    }
                }
            }
            if final_text.is_empty() {
                final_text = stdout.to_string();
            }
            (final_text, Usage::default())
        }
        _ => (stdout.to_string(), Usage::default()),
    }
}

fn estimate_cost(agent: &AgentSpec, usage: &Usage) -> Option<f64> {
    if let Some(cost) = usage.reported_cost_usd {
        return Some(cost);
    }
    if !usage.reported || !usage.breakdown_reported
        || usage.input_tokens.saturating_add(usage.output_tokens) != usage.total_tokens
        || (usage.input_tokens > 0 && agent.input_price_per_million == 0.0)
        || (usage.output_tokens > 0 && agent.output_price_per_million == 0.0)
    {
        return None;
    }
    Some((usage.input_tokens as f64 * agent.input_price_per_million
        + usage.output_tokens as f64 * agent.output_price_per_million)
        / 1_000_000.0)
}

impl DeliveryRun {
    fn redact(&self, mut text: String) -> String {
        for secret in &self.provider_keys {
            if text.contains(secret) {
                text = text.replace(secret, "[REDACTED]");
            }
        }
        text
    }

    fn normalize_legacy_costs(&mut self) {
        let mut total = None;
        let mut complete = true;
        let mut breakdown = true;
        let mut restore = |e: &mut StageEvidence, spec: &AgentSpec| {
            if e.usage.reported {
                let (_, corrected) = parse_agent_output(&e.tool, &e.stdout, None);
                if corrected.reported {
                    e.usage.breakdown_reported = corrected.breakdown_reported;
                    if corrected.total_tokens > e.usage.total_tokens {
                        self.usage.input_tokens = self.usage.input_tokens.saturating_add(corrected.input_tokens.saturating_sub(e.usage.input_tokens));
                        self.usage.total_tokens = self.usage.total_tokens.saturating_add(corrected.total_tokens - e.usage.total_tokens);
                        self.usage.reported = true;
                        e.usage = corrected;
                    }
                } else {
                    // Truncated legacy output can still have an explicitly recorded split.
                    e.usage.breakdown_reported = e.usage.total_tokens != 0
                        && e.usage.input_tokens.saturating_add(e.usage.output_tokens) == e.usage.total_tokens;
                }
                breakdown &= e.usage.breakdown_reported;
            }
            e.estimated_cost_usd = estimate_cost(spec, &e.usage);
            if let Some(cost) = e.estimated_cost_usd {
                *total.get_or_insert(0.0) += cost;
            } else {
                complete = false;
            }
        };
        if let Some(e) = &mut self.plan { restore(e, &self.leader); }
        for a in &mut self.attempts {
            if let Some(e) = &mut a.worker { restore(e, &self.worker); }
            if let Some(e) = &mut a.review { restore(e, &self.reviewer); }
            if let Some(e) = &mut a.verification { e.estimated_cost_usd = None; }
        }
        // Older interrupted records can have a checkpoint subtotal without its
        // in-flight attempt. Preserve the known subtotal in that case.
        if self.estimated_cost_usd.unwrap_or_default() > total.unwrap_or_default() {
            complete = false;
        } else {
            self.estimated_cost_usd = total;
        }
        self.cost_complete = complete;
        self.usage_complete &= breakdown;
        self.usage.breakdown_reported = self.usage.reported && breakdown;
    }
}

fn materialize_agent(agent: &AgentSpec, provider: &Provider, home: &Path, kind: &str) -> Result<(), String> {
    fs::create_dir_all(home).map_err(|e| e.to_string())?;
    if provider.id == team::local::ID {
        let config = if agent.tool == "claude" {"settings.json"} else {"config.toml"};
        if !home.join(config).is_file() { return Err("缺少运行专用 CLI 配置".into()); }
        if agent.tool == "kimi" && kind != "worker" {
            fs::write(home.join("agent.md"),READ_ONLY_KIMI_AGENT).map_err(|e|e.to_string())?;
        }
        return Ok(());
    }
    let mut provider = provider.clone();
    if agent.model.as_deref().is_some_and(|m| !m.trim().is_empty()) {
        provider.model = agent.model.clone();
    }
    match agent.tool.as_str() {
        "claude" => providers::write_claude_to(&home.join("settings.json"), &provider),
        "codex" => providers::write_codex_to(
            &home.join("config.toml"),
            &home.join("auth.json"),
            &provider,
        ),
        "kimi" => {
            providers::write_kimi_to(&home.join("config.toml"), &provider)?;
            if kind != "worker" {
                fs::write(home.join("agent.md"), READ_ONLY_KIMI_AGENT)
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        }
        _ => Err("不支持的 CLI".into()),
    }
}

fn cli_args(
    run: &DeliveryRun,
    agent: &AgentSpec,
    kind: &str,
    prompt: &str,
    last_message_path: &Path,
    home: &Path,
) -> Vec<String> {
    let read_only = kind != "worker";
    let mut args = match agent.tool.as_str() {
        "claude" => {
            let mut a = vec![
                "--print".into(),
                "--output-format".into(),
                "json".into(),
                "--permission-prompts".into(),
                "none".into(),
            ];
            if read_only {
                a.extend([
                    "--permission-mode".into(),
                    "dontAsk".into(),
                    "--tools".into(),
                    "Read,Glob,Grep".into(),
                ]);
            } else {
                a.extend([
                    "--permission-mode".into(),
                    "acceptEdits".into(),
                    "--allowedTools".into(),
                    "Read,Glob,Grep,Edit,Write,MultiEdit,Bash".into(),
                ]);
            }
            // 无位置参数时，--print 从 stdin 读取任务，避免 cmd 特殊字符与长度限制。
            a
        }
        "codex" => {
            let mut a = vec![
                "exec".into(),
                "--json".into(),
                "--skip-git-repo-check".into(),
                "--cd".into(),
                run.workspace_path.clone(),
                "--sandbox".into(),
                if read_only { "read-only".into() } else { "workspace-write".into() },
                // exec 子命令不接受 --ask-for-approval(仅顶层交互模式参数,0.171.x 实测报错);
                // 用 -c 覆盖审批策略。TOML 单引号字面量避免 Windows cmd/shim 多层双引号转义。
                "-c".into(),
                "approval_policy='never'".into(),
                "--output-last-message".into(),
                last_message_path.to_string_lossy().to_string(),
            ];
            if let Some(model) = agent.model.as_deref().filter(|m| !m.trim().is_empty()) {
                a.extend(["--model".into(), model.into()]);
            }
            a.push("-".into()); // 从 stdin 读取 Prompt。
            a
        }
        "kimi" => {
            // --prompt 与 --plan/--yolo/--auto 互斥(启动即拒绝);非交互模式默认 auto 权限。
            // stream-json 避免 text 模式的 • 段落前缀破坏 DELIVERY_VERDICT 解析。
            let mut a = vec![
                "--prompt".into(),
                prompt.into(),
                "--output-format".into(),
                "stream-json".into(),
            ];
            if read_only {
                // 只读角色绑定自定义 agent 文件:工具白名单 + 禁止子代理委派,硬性保证不修改文件。
                a.extend([
                    "--agent-file".into(),
                    home.join("agent.md").to_string_lossy().to_string(),
                ]);
            }
            // write_kimi_to already maps the requested wire model to default_model.
            // Kimi's --model accepts a local alias, not the upstream model ID.
            a
        }
        _ => Vec::new(),
    };
    if agent.tool == "claude" {
        if let Some(model) = agent.model.as_deref().filter(|m| !m.trim().is_empty()) {
            args.extend(["--model".into(), model.into()]);
        }
    }
    args
}

fn kill_child(child: &mut std::process::Child) {
    #[cfg(windows)]
    {
        let pid = child.id().to_string();
        let _ = util::run("taskkill", &["/PID", &pid, "/T", "/F"]);
    }
    let _ = child.kill();
}

fn capture_process(
    command: Command,
    timeout_secs: u64,
    stdin_text: Option<String>,
) -> (CmdOutput, bool, u64) {
    capture_process_streaming(command, timeout_secs, stdin_text, None)
}

/// 与 capture_process 相同的超时/清理语义；observer 存在时逐行流式接收 stdout，
/// 在进程退出前即可产生真实活动事件。累计输出仍在结束后一次性返回供证据解析。
fn capture_process_streaming(
    mut command: Command,
    timeout_secs: u64,
    stdin_text: Option<String>,
    observer: Option<StreamObserver>,
) -> (CmdOutput, bool, u64) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    if stdin_text.is_some() {
        command.stdin(Stdio::piped());
    }
    let started = Instant::now();
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            return (
                CmdOutput {
                    success: false,
                    code: None,
                    stdout: String::new(),
                    stderr: e.to_string(),
                },
                false,
                started.elapsed().as_millis() as u64,
            )
        }
    };
    // stdin 写线程独立运行:进程被终止后管道关闭自然结束;不 join,避免阻塞主流程。
    let _stdin_writer = child.stdin.take().map(|mut stdin| {
        thread::spawn(move || {
            if let Some(text) = stdin_text {
                let _ = stdin.write_all(text.as_bytes());
            }
        })
    });
    let mut stdout = child.stdout.take().expect("stdout pipe");
    let mut stderr = child.stderr.take().expect("stderr pipe");
    let (out_tx, out_rx) = std::sync::mpsc::channel();
    let (err_tx, err_rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(observer) = observer {
            let mut reader = BufReader::new(stdout);
            let mut line = Vec::new();
            loop {
                line.clear();
                match reader.read_until(b'\n', &mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        bytes.extend_from_slice(&line);
                        observer(&String::from_utf8_lossy(&line));
                    }
                }
            }
        } else {
            let _ = stdout.read_to_end(&mut bytes);
        }
        let _ = out_tx.send(bytes);
    });
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes);
        let _ = err_tx.send(bytes);
    });

    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if started.elapsed() >= Duration::from_secs(timeout_secs) {
                    timed_out = true;
                    kill_child(&mut child);
                    break child.wait().ok();
                }
                thread::sleep(Duration::from_millis(100));
            }
            Err(_) => break None,
        }
    };
    // 超时 kill 后若孙进程仍持有管道,read_to_end 永不返回;
    // 限时接收避免运行永久挂起,并把清理失败如实记入 stderr。
    let collect_timeout = Duration::from_secs(5);
    let (stdout, out_stalled) = match out_rx.recv_timeout(collect_timeout) {
        Ok(bytes) => (bytes, false),
        Err(_) => (Vec::new(), true),
    };
    let (stderr, err_stalled) = match err_rx.recv_timeout(collect_timeout) {
        Ok(bytes) => (bytes, false),
        Err(_) => (Vec::new(), true),
    };
    let mut stderr_text = String::from_utf8_lossy(&stderr).into_owned();
    if timed_out {
        stderr_text.push_str(&format!("\n阶段超过 {} 秒，已终止。", timeout_secs));
    }
    if out_stalled || err_stalled {
        stderr_text.push_str("\n输出收集超时：进程树可能未被完全清理，部分输出缺失。");
    }
    (
        CmdOutput {
            success: !timed_out && status.as_ref().is_some_and(|s| s.success()),
            code: status.and_then(|s| s.code()),
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
            stderr: stderr_text,
        },
        timed_out,
        started.elapsed().as_millis() as u64,
    )
}

fn cli_command(tool: &str, args: &[String]) -> Command {
    if cfg!(windows) {
        // Respect PATH order. A later desktop runtime executable may require
        // services that the installed standalone CLI does not expose.
        let located = util::run("where", &[tool]);
        if located.success {
            for line in located.stdout.lines().map(str::trim) {
                let path=Path::new(line);
                if path.is_file() && path.extension().is_some_and(|e| ["exe","cmd","bat"].iter().any(|ext| e.eq_ignore_ascii_case(ext))) {
                    let mut command = Command::new(path);
                    command.args(args);
                    return command;
                }
            }
        }
    }
    let mut command = Command::new(tool);
    command.args(args);
    command
}

fn run_agent(
    run: &DeliveryRun,
    data_dir: &Path,
    agent: &AgentSpec,
    provider: &Provider,
    kind: &str,
    attempt: Option<u32>,
    prompt: String,
) -> StageEvidence {
    run_node_agent(run, data_dir, agent, provider, kind, kind, attempt, prompt)
}

fn run_node_agent(
    run: &DeliveryRun, data_dir: &Path, agent: &AgentSpec, provider: &Provider,
    kind: &str, node_id: &str, attempt: Option<u32>, prompt: String,
) -> StageEvidence {
    run_node_agent_inner(run, data_dir, agent, provider, kind, node_id, attempt, prompt, false, None, None)
}

/// 团队任务扩展执行：stream=true 时 Claude 使用 stream-json 逐行输出真实活动事件；
/// session=Some((id,false)) 以 --session-id 建立原生会话，Some((id,true)) 以 --resume 恢复。
/// 其余 CLI 不受影响；observer 只接收公开结构化事件。
fn run_node_agent_inner(
    run: &DeliveryRun, data_dir: &Path, agent: &AgentSpec, provider: &Provider,
    kind: &str, node_id: &str, attempt: Option<u32>, prompt: String,
    stream: bool, session: Option<(&str, bool)>, observer: Option<StreamObserver>,
) -> StageEvidence {
    let prompt = truncate_chars(&prompt, MAX_PROMPT_CHARS);
    let started_at = now();
    let id = uuid::Uuid::new_v4().to_string();
    let home = run_dir(data_dir, &run.id)
        .join("homes")
        .join(node_id);
    let last_message_path = run_dir(data_dir, &run.id)
        .join("artifacts")
        .join(format!("{node_id}-{id}-last-message.txt"));
    if let Some(parent) = last_message_path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let config_result = materialize_agent(agent, provider, &home, kind);
    let mut args = cli_args(run, agent, kind, &prompt, &last_message_path, &home);
    if agent.tool == "claude" {
        if stream {
            if let Some(i) = args.iter().position(|a| a == "--output-format") {
                if let Some(fmt) = args.get_mut(i + 1) {
                    *fmt = "stream-json".into();
                }
            }
            args.push("--verbose".into());
        }
        if let Some((id, resume)) = session {
            args.push(if resume { "--resume".into() } else { "--session-id".into() });
            args.push(id.to_owned());
        }
    }
    let mut command = cli_command(&agent.tool, &args);
    command.current_dir(&run.workspace_path);
    util::apply_fresh_path(&mut command);
    match agent.tool.as_str() {
        "claude" => {
            command.env("CLAUDE_CONFIG_DIR", &home);
            if provider.id != team::local::ID {
                command.env("ANTHROPIC_BASE_URL", &provider.base_url)
                    .env("ANTHROPIC_AUTH_TOKEN", &provider.key)
                    .env_remove("ANTHROPIC_API_KEY");
            }
        }
        "codex" => {
            command.env("CODEX_HOME", &home);
            if provider.id != team::local::ID { command.env("OPENAI_API_KEY", &provider.key); }
        }
        "kimi" => {
            command.env("KIMI_CODE_HOME", &home);
        }
        _ => {}
    }

    let (output, timed_out, duration_ms) = if let Err(error) = config_result {
        (
            CmdOutput {
                success: false,
                code: None,
                stdout: String::new(),
                stderr: error,
            },
            false,
            0,
        )
    } else {
        let stdin_text = (agent.tool != "kimi").then_some(prompt.clone());
        capture_process_streaming(command, run.budget.stage_timeout_secs, stdin_text, observer)
    };
    let last_message = fs::read_to_string(&last_message_path).ok();
    let (final_text, usage) = parse_agent_output(&agent.tool, &output.stdout, last_message);
    // A successful Codex process may only have reported an OS policy rejection.
    let denied = agent.tool == "codex" && kind == "worker" && codex_policy_denial(&final_text);
    let estimated_cost_usd = estimate_cost(agent, &usage);
    StageEvidence {
        id,
        kind: kind.into(),
        attempt,
        tool: agent.tool.clone(),
        model: agent.model.clone(),
        started_at,
        finished_at: now(),
        duration_ms,
        success: output.success && !denied,
        timed_out,
        exit_code: output.code,
        prompt: truncate_chars(&prompt, MAX_PROMPT_CHARS),
        stdout: truncate_chars(&run.redact(output.stdout), MAX_EVIDENCE_CHARS),
        stderr: truncate_chars(&run.redact(output.stderr), MAX_EVIDENCE_CHARS),
        final_text: truncate_chars(&run.redact(final_text), MAX_EVIDENCE_CHARS),
        usage,
        estimated_cost_usd,
    }
}

fn codex_policy_denial(text: &str) -> bool {
    let text = text.trim_start().to_ascii_lowercase();
    text.starts_with("exec_command failed: createprocess") && text.contains("blocked by policy")
}

fn run_verification(run: &DeliveryRun, attempt: u32, command_text: &str) -> StageEvidence {
    let started_at = now();
    let mut command = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(command_text);
        c
    } else {
        let mut c = Command::new("sh");
        c.arg("-c").arg(command_text);
        c
    };
    command.current_dir(&run.workspace_path);
    util::apply_fresh_path(&mut command);
    let (output, timed_out, duration_ms) =
        capture_process(command, run.budget.stage_timeout_secs, None);
    StageEvidence {
        id: uuid::Uuid::new_v4().to_string(),
        kind: "verification".into(),
        attempt: Some(attempt),
        tool: "shell".into(),
        model: None,
        started_at,
        finished_at: now(),
        duration_ms,
        success: output.success,
        timed_out,
        exit_code: output.code,
        prompt: command_text.into(),
        stdout: truncate_chars(&run.redact(output.stdout), MAX_EVIDENCE_CHARS),
        stderr: truncate_chars(&run.redact(output.stderr), MAX_EVIDENCE_CHARS),
        final_text: String::new(),
        usage: Usage::default(),
        estimated_cost_usd: None,
    }
}

fn record_model_stage(run: &mut DeliveryRun, stage: &StageEvidence) {
    run.usage.add(&stage.usage);
    if let Some(cost) = stage.estimated_cost_usd {
        *run.estimated_cost_usd.get_or_insert(0.0) += cost;
    } else {
        run.cost_complete = false;
    }
    run.usage_complete = run.usage_complete && stage.usage.reported && stage.usage.breakdown_reported;
    touch(run);
}

fn budget_violation(run: &DeliveryRun) -> Option<String> {
    if run
        .budget
        .max_tokens
        .is_some_and(|max| run.usage.total_tokens > max)
    {
        return Some(format!(
            "已上报 Token 总量 {} 超过预算 {}",
            run.usage.total_tokens,
            run.budget.max_tokens.unwrap_or_default()
        ));
    }
    if run
        .budget
        .max_cost_usd
        .is_some_and(|max| run.estimated_cost_usd.is_some_and(|cost| cost > max))
    {
        return Some(format!(
            "已上报/估算费用 ${:.4} 超过预算 ${:.4}",
            run.estimated_cost_usd.unwrap_or_default(),
            run.budget.max_cost_usd.unwrap_or_default()
        ));
    }
    None
}

fn acceptance_text(run: &DeliveryRun) -> String {
    run.acceptance_criteria
        .iter()
        .enumerate()
        .map(|(i, item)| format!("{}. {}", i + 1, item))
        .collect::<Vec<_>>()
        .join("\n")
}

fn leader_prompt(run: &DeliveryRun) -> String {
    format!(
        "你是交付 Leader，只负责规划，不修改文件，不宣告验收通过。\n工作区：{}\n交付目标：\n{}\n\n验收标准：\n{}\n\n额外角色要求：{}\n\n请输出给 Worker 的精简任务契约：实施步骤、涉及范围、风险与建议验证方式。不要复制无关项目历史。",
        run.workspace_path,
        run.objective,
        acceptance_text(run),
        run.leader.instructions
    )
}

fn worker_prompt(run: &DeliveryRun, plan: &str, feedback: Option<&str>) -> String {
    let feedback = feedback.unwrap_or("无；这是首次执行。 ");
    format!(
        "你是交付 Worker。请直接在工作区内完成实现，不要只给建议，不要执行 git commit、git push、git reset 或发布操作。\n交付目标：\n{}\n\n验收标准：\n{}\n\nLeader 任务契约：\n{}\n\n上一轮验收反馈：\n{}\n\n额外角色要求：{}\n\n完成后简要列出修改文件、已执行验证和遗留风险。不要自行宣告整体验收通过。",
        run.objective,
        acceptance_text(run),
        truncate_chars(plan, 8_000),
        truncate_chars(feedback, 8_000),
        run.worker.instructions
    )
}

fn reviewer_prompt(run: &DeliveryRun, attempt: &DeliveryAttempt) -> String {
    let worker_text = attempt
        .worker
        .as_ref()
        .map(|s| s.final_text.as_str())
        .unwrap_or("无 Worker 总结");
    let verification = attempt
        .verification
        .as_ref()
        .map(|s| {
            format!(
                "命令：{}\n结果：{}，退出码：{:?}\nstdout：\n{}\nstderr：\n{}",
                s.prompt,
                if s.success { "通过" } else { "失败" },
                s.exit_code,
                truncate_chars(&s.stdout, 6_000),
                truncate_chars(&s.stderr, 6_000)
            )
        })
        .unwrap_or_else(|| "未配置确定性验证命令；必须依据实际代码和可检查证据判断。".into());
    format!(
        "你是独立 Reviewer，只读检查，不修改文件。你不能相信 Worker 的自我汇报，必须核对实际工作区、当前 diff 和验证证据。\n交付目标：\n{}\n\n验收标准：\n{}\n\nWorker 总结：\n{}\n\n确定性验证：\n{}\n\n当前工作区证据：\n{}\n\n额外角色要求：{}\n\n逐条给出验收结论、证据和阻塞问题。只有全部标准满足且已配置的验证通过时才可通过。最后一行必须且只能写：DELIVERY_VERDICT: PASS 或 DELIVERY_VERDICT: FAIL",
        run.objective,
        acceptance_text(run),
        truncate_chars(worker_text, 6_000),
        verification,
        truncate_chars(&run.final_diff, 10_000),
        run.reviewer.instructions
    )
}

fn parse_verdict(text: &str) -> Option<bool> {
    match text.trim_end().lines().last()?.trim() {
        "DELIVERY_VERDICT: PASS" => Some(true),
        "DELIVERY_VERDICT: FAIL" => Some(false),
        _ => None,
    }
}

fn git_evidence(workspace: &Path) -> (Option<String>, String) {
    // Interactive CLI homes may contain provider credentials.
    const SKIP_HOMES: &str = ":(exclude,glob)**/.aiconsole/**";
    let path = workspace.to_string_lossy().to_string();
    let head = util::run("git", &["-C", &path, "rev-parse", "HEAD"]);
    let diff = util::run("git", &["-C", &path, "diff", "--relative", "--no-ext-diff", "--unified=3", "--", ".", SKIP_HOMES]);
    let status = util::run("git", &["-C", &path, "status", "--short", "--", ".", SKIP_HOMES]);
    let mut evidence = if diff.success || status.success {
        format!("$ git status --short\n{}\n$ git diff\n{}", status.stdout, diff.stdout)
    } else {
        format!("非 Git 工作区或 Git 不可用：{}{}", status.stderr, diff.stderr)
    };
    // git diff 不含未跟踪新文件;Worker 新建文件是常见场景,
    // 只读追加文件内容到证据(不修改索引),避免 Reviewer 与导出缺失关键证据。
    if diff.success || status.success {
        let untracked = util::run("git", &["-C", &path, "ls-files", "-z", "--others", "--exclude-standard", "--", ".", SKIP_HOMES]);
        let root = workspace.canonicalize().ok();
        if untracked.success && !untracked.stdout.trim().is_empty() {
            evidence.push_str("\n$ untracked new files (not included in git diff)\n");
            for name in untracked.stdout.split('\0').filter(|n| !n.is_empty()).take(50) {
                let file = workspace.join(name);
                if !file.canonicalize().ok().zip(root.as_ref()).is_some_and(|(f, r)| f.starts_with(r)) {
                    continue;
                }
                match fs::read_to_string(&file) {
                    Ok(content) => evidence.push_str(&format!(
                        "--- {} ---\n{}\n",
                        name,
                        truncate_chars(&content, 4_000)
                    )),
                    Err(_) => evidence.push_str(&format!("--- {} --- (unreadable or binary)\n", name)),
                }
            }
        }
    }
    (
        head.success.then(|| head.stdout.trim().to_string()),
        truncate_chars(&evidence, MAX_EVIDENCE_CHARS),
    )
}

fn latest_feedback(attempt: &DeliveryAttempt) -> String {
    if let Some(review) = &attempt.review {
        return if review.success {
            truncate_chars(&review.final_text, 8_000)
        } else {
            format!("Reviewer 执行失败：{}{}", review.stderr, review.final_text)
        };
    }
    if let Some(verification) = &attempt.verification {
        return format!(
            "确定性验证失败：\n{}\n{}",
            truncate_chars(&verification.stdout, 4_000),
            truncate_chars(&verification.stderr, 4_000)
        );
    }
    if let Some(worker) = &attempt.worker {
        return format!(
            "Worker 执行失败：\n{}\n{}",
            truncate_chars(&worker.stderr, 4_000),
            truncate_chars(&worker.final_text, 4_000)
        );
    }
    "未知失败".into()
}

fn execute(data_dir: &Path, mut run: DeliveryRun, providers: Vec<Provider>) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        execute_inner(data_dir, &mut run, &providers)
    }));
    match result {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            finish(&mut run, DeliveryStatus::Failed, Some(error));
            let _ = save(&run, data_dir);
        }
        Err(_) => {
            finish(
                &mut run,
                DeliveryStatus::Failed,
                Some("执行器发生内部错误；已保留现有证据".into()),
            );
            let _ = save(&run, data_dir);
        }
    }
    // 团队任务终态：未消费消息标为 unused，记录真实终态事件并释放任务室句柄。
    if run.team.is_some() {
        room::finish_run(data_dir, &run.id, run.status);
    }
}

fn execute_inner(
    data_dir: &Path,
    run: &mut DeliveryRun,
    provider_list: &[Provider],
) -> Result<(), String> {
    if let Some(design) = run.team.clone() {
        return team::execute_team(data_dir, run, &design, provider_list);
    }
    // 以默认图驱动执行：拓扑与原线性流水线行为等价，证据落盘格式不变。
    let graph = crate::graph::default_graph(
        run.leader.clone(),
        run.worker.clone(),
        run.reviewer.clone(),
        run.verification_command.clone(),
    );
    crate::graph::validate(&graph, &run.budget)?;
    let mut runner = CliRunner {
        data_dir,
        providers: provider_list,
        resolved: HashMap::new(),
    };
    execute_graph(&graph, run, &mut runner, data_dir)
}

/// Agent 执行抽象：解耦图遍历逻辑与真实 CLI 调用，使图路由可用 mock 零成本测试。
trait AgentRunner {
    /// 在初始证据保存后校验并解析各角色供应商（对应原 execute_inner 的 validate 时机）。
    fn prepare(&mut self, run: &DeliveryRun) -> Result<(), String>;
    fn agent(
        &mut self,
        run: &DeliveryRun,
        node: &GraphNode,
        attempt: Option<u32>,
        prompt: String,
    ) -> StageEvidence;
    fn verify(&mut self, run: &DeliveryRun, node: &GraphNode, attempt: u32) -> StageEvidence;
}

/// 真实 CLI 执行器：包装现有 run_agent / run_verification。
struct CliRunner<'a> {
    data_dir: &'a Path,
    providers: &'a [Provider],
    resolved: HashMap<String, Provider>,
}

impl AgentRunner for CliRunner<'_> {
    fn prepare(&mut self, run: &DeliveryRun) -> Result<(), String> {
        for (role, spec) in [
            ("leader", &run.leader),
            ("worker", &run.worker),
            ("reviewer", &run.reviewer),
        ] {
            let provider = validate_agent(spec, self.providers)?;
            self.resolved.insert(role.to_string(), provider);
        }
        Ok(())
    }

    fn agent(
        &mut self,
        run: &DeliveryRun,
        node: &GraphNode,
        attempt: Option<u32>,
        prompt: String,
    ) -> StageEvidence {
        let role = node.role.clone().unwrap_or_else(|| "agent".into());
        let Some(spec) = node.agent.clone() else {
            return failed_stage(&role, "Agent 节点缺少供应商配置".into());
        };
        let provider = self
            .resolved
            .get(&role)
            .cloned()
            .or_else(|| validate_agent(&spec, self.providers).ok());
        match provider {
            Some(p) => run_agent(run, self.data_dir, &spec, &p, &role, attempt, prompt),
            None => failed_stage(&role, format!("供应商不可用：{}", spec.provider_id)),
        }
    }

    fn verify(&mut self, run: &DeliveryRun, node: &GraphNode, attempt: u32) -> StageEvidence {
        run_verification(run, attempt, node.command.as_deref().unwrap_or(""))
    }
}

/// 构造最小失败证据（仅用于供应商缺失等无法启动 CLI 的场景）。
fn failed_stage(kind: &str, error: String) -> StageEvidence {
    StageEvidence {
        id: uuid::Uuid::new_v4().to_string(),
        kind: kind.into(),
        attempt: None,
        tool: "shell".into(),
        model: None,
        started_at: now(),
        finished_at: now(),
        duration_ms: 0,
        success: false,
        timed_out: false,
        exit_code: None,
        prompt: String::new(),
        stdout: String::new(),
        stderr: error,
        final_text: String::new(),
        usage: Usage::default(),
        estimated_cost_usd: None,
    }
}

/// 取节点在指定条件下的唯一出边终点。
fn next_node(graph: &DeliveryGraph, from: &str, on: EdgeCondition) -> Result<String, String> {
    graph
        .edges
        .iter()
        .find(|e| e.from == from && e.on == on)
        .map(|e| e.to.clone())
        .ok_or_else(|| format!("节点 {} 缺少 {:?} 出边", from, on))
}

fn failed_terminal(graph: &DeliveryGraph) -> Result<String, String> {
    graph
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::End && n.terminal == Some(DeliveryStatus::Failed))
        .map(|n| n.id.clone())
        .ok_or_else(|| "图缺少 failed 终态节点".into())
}

/// 当前轮从开始执行就包含在 run.json 中，重启时仍能看到已完成的证据。
fn settle_feedback(attempt: Option<&mut DeliveryAttempt>, feedback: &mut Option<String>) {
    if let Some(a) = attempt {
        if a.feedback.is_none() {
            a.feedback = Some(latest_feedback(a));
        }
        *feedback = a.feedback.clone();
    }
}

/// 失败后的路由：返工次数用尽则进入 failed 终态，否则沿返工边回到 Worker。
fn rework_route(
    graph: &DeliveryGraph,
    run: &DeliveryRun,
    current: &str,
    attempt_number: u32,
    on: EdgeCondition,
    pending_error: &mut Option<String>,
) -> Result<String, String> {
    if attempt_number >= run.budget.max_attempts {
        *pending_error = Some(format!(
            "达到最大执行次数 {}，最后一次验收仍未通过",
            run.budget.max_attempts
        ));
        failed_terminal(graph)
    } else {
        next_node(graph, current, on)
    }
}

/// 图执行引擎：按节点类型分派执行、按边条件路由，在每个 Agent 节点后内置预算检查点。
/// 默认模板下与原 execute_inner 的状态机、证据结构与错误文案完全一致。
fn execute_graph<R: AgentRunner>(
    graph: &DeliveryGraph,
    run: &mut DeliveryRun,
    runner: &mut R,
    data_dir: &Path,
) -> Result<(), String> {
    run.status = DeliveryStatus::Planning;
    run.started_at = Some(now());
    touch(run);
    let workspace = PathBuf::from(&run.workspace_path);
    let (head, diff) = git_evidence(&workspace);
    run.initial_head = head;
    run.initial_diff = run.redact(diff);
    save(run, data_dir)?;
    runner.prepare(run)?;

    let mut plan_text = String::new();
    let mut feedback: Option<String> = None;
    let mut attempt_number = 0u32;
    let mut pending_error: Option<String> = None;

    let mut current = graph.entry.clone();
    loop {
        let node = graph
            .nodes
            .iter()
            .find(|n| n.id == current)
            .ok_or_else(|| format!("图节点不存在：{}", current))?
            .clone();
        match node.kind {
            NodeKind::End => {
                let status = node.terminal.unwrap_or(DeliveryStatus::Failed);
                finish(run, status, pending_error.take());
                return save(run, data_dir);
            }
            NodeKind::Verify => {
                run.status = DeliveryStatus::Verifying;
                touch(run);
                save(run, data_dir)?;
                let ev = runner.verify(run, &node, attempt_number);
                let ok = ev.success;
                if let Some(a) = run.attempts.last_mut() {
                    a.verification = Some(ev);
                }
                save(run, data_dir)?;
                if ok {
                    current = next_node(graph, &current, EdgeCondition::Success)?;
                } else {
                    settle_feedback(run.attempts.last_mut(), &mut feedback);
                    current = rework_route(graph, run, &current, attempt_number, EdgeCondition::Fail, &mut pending_error)?;
                }
            }
            NodeKind::Agent => match node.role.as_deref().unwrap_or("") {
                "leader" => {
                    let ev = runner.agent(run, &node, None, leader_prompt(run));
                    record_model_stage(run, &ev);
                    plan_text = ev.final_text.clone();
                    let ok = ev.success;
                    run.plan = Some(ev);
                    save(run, data_dir)?;
                    if let Some(e) = budget_violation(run) {
                        finish(run, DeliveryStatus::BudgetExceeded, Some(e));
                        return save(run, data_dir);
                    }
                    if !ok {
                        pending_error = Some("Leader 规划失败，未启动 Worker".into());
                    }
                    current = next_node(graph, &current, if ok { EdgeCondition::Success } else { EdgeCondition::Fail })?;
                }
                "worker" => {
                    attempt_number += 1;
                    run.current_attempt = attempt_number;
                    run.status = DeliveryStatus::Working;
                    touch(run);
                    save(run, data_dir)?;
                    run.attempts.push(DeliveryAttempt {
                        reused: Default::default(), exchanges: Vec::new(),
                        members: Vec::new(),
                        number: attempt_number,
                        worker: None,
                        verification: None,
                        review: None,
                        passed: false,
                        feedback: None,
                    });
                    let ev = runner.agent(run, &node, Some(attempt_number), worker_prompt(run, &plan_text, feedback.as_deref()));
                    record_model_stage(run, &ev);
                    let ok = ev.success;
                    if let Some(a) = run.attempts.last_mut() {
                        a.worker = Some(ev);
                    }
                    save(run, data_dir)?;
                    if let Some(e) = budget_violation(run) {
                        finish(run, DeliveryStatus::BudgetExceeded, Some(e));
                        return save(run, data_dir);
                    }
                    if ok {
                        current = next_node(graph, &current, EdgeCondition::Success)?;
                    } else {
                        settle_feedback(run.attempts.last_mut(), &mut feedback);
                        current = rework_route(graph, run, &current, attempt_number, EdgeCondition::Fail, &mut pending_error)?;
                    }
                }
                "reviewer" => {
                    run.status = DeliveryStatus::Reviewing;
                    touch(run);
                    let (_, current_diff) = git_evidence(&workspace);
                    run.final_diff = run.redact(current_diff);
                    save(run, data_dir)?;
                    let prompt = reviewer_prompt(run, run.attempts.last().ok_or("Reviewer 缺少当前 attempt")?);
                    let ev = runner.agent(run, &node, Some(attempt_number), prompt);
                    record_model_stage(run, &ev);
                    let review_ok = ev.success;
                    let verdict = parse_verdict(&ev.final_text);
                    let passed = review_ok && verdict == Some(true);
                    if let Some(a) = run.attempts.last_mut() {
                        a.passed = passed;
                        if review_ok && verdict.is_none() {
                            a.feedback = Some("Reviewer 未输出明确 DELIVERY_VERDICT，按未通过处理".into());
                        }
                        a.review = Some(ev);
                    }
                    save(run, data_dir)?;
                    if let Some(e) = budget_violation(run) {
                        finish(run, DeliveryStatus::BudgetExceeded, Some(e));
                        return save(run, data_dir);
                    }
                    if passed {
                        current = next_node(graph, &current, EdgeCondition::VerdictPass)?;
                    } else {
                        settle_feedback(run.attempts.last_mut(), &mut feedback);
                        current = rework_route(graph, run, &current, attempt_number, EdgeCondition::VerdictFail, &mut pending_error)?;
                    }
                }
                other => {
                    return Err(format!("未知 Agent 角色：{}", other));
                }
            },
        }
    }
}

fn status_label(status: DeliveryStatus) -> &'static str {
    match status {
        DeliveryStatus::Queued => "排队中",
        DeliveryStatus::Planning => "Leader 规划中",
        DeliveryStatus::Working => "Worker 执行中",
        DeliveryStatus::Verifying => "确定性验证中",
        DeliveryStatus::Reviewing => "Reviewer 验收中",
        DeliveryStatus::Passed => "验收通过",
        DeliveryStatus::Failed => "交付失败",
        DeliveryStatus::BudgetExceeded => "超出预算",
        DeliveryStatus::Interrupted => "已中断",
    }
}

/// 动态选择比内容中任何连续反引号都长的围栏,防止证据里的 ``` 破坏 Markdown 结构。
fn fenced_block(text: &str) -> String {
    let max_run = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(max_run.max(2) + 1);
    format!("{}text\n{}\n{}", fence, text, fence)
}

fn display_cost(value: Option<f64>) -> String {
    value.map(|v| format!("${v:.6}")).unwrap_or_else(|| "未知".into())
}

fn push_stage_markdown(lines: &mut Vec<String>, stage: &StageEvidence) {
    lines.push(format!(
        "### {} · {} · {}",
        stage.kind,
        stage.tool,
        if stage.success { "执行成功" } else { "执行失败" }
    ));
    lines.push(format!(
        "- 时间：{} → {}\n- 耗时：{} ms\n- 退出码：{:?}\n- 输入 Token：{}\n- 输出 Token：{}\n- 用量已上报：{}\n- 估算/上报费用：{}",
        stage.started_at,
        stage.finished_at,
        stage.duration_ms,
        stage.exit_code,
        if stage.usage.breakdown_reported { stage.usage.input_tokens.to_string() } else { "未知".into() },
        if stage.usage.breakdown_reported { stage.usage.output_tokens.to_string() } else { "未知".into() },
        stage.usage.reported,
        display_cost(stage.estimated_cost_usd)
    ));
    lines.push(format!("- 模型：{}", stage.model.as_deref().unwrap_or("默认")));
    lines.push("#### 最终输出\n\n".to_string() + &fenced_block(&stage.final_text));
    lines.push("#### stdout\n\n".to_string() + &fenced_block(&stage.stdout));
    lines.push("#### stderr\n\n".to_string() + &fenced_block(&stage.stderr));
}

pub fn evidence_markdown(run: &DeliveryRun) -> String {
    let mut lines = vec![
        format!("# 交付证据：{}", run.title),
        format!("- 运行 ID：`{}`", run.id),
        format!("- 状态：{}", status_label(run.status)),
        format!("- 工作区：`{}`", run.workspace_path),
        format!("- 创建：{}", run.created_at),
        format!("- 费用预算（USD）：{} · Token 预算：{} · 最大轮数：{} · 阶段超时：{} 秒", run.budget.max_cost_usd.map(|v| v.to_string()).unwrap_or_else(|| "不限".into()), run.budget.max_tokens.map(|v| v.to_string()).unwrap_or_else(|| "不限".into()), run.budget.max_attempts, run.budget.stage_timeout_secs),
        format!("- 完成：{}", run.finished_at.as_deref().unwrap_or("未结束")),
        format!("- Token（仅已上报）：{}", if run.usage.reported { run.usage.total_tokens.to_string() } else { "未知".into() }),
        format!("- 用量完整：{}", run.usage_complete),
        format!("- 已知费用小计：{}\n- 费用完整：{}", display_cost(run.estimated_cost_usd), run.cost_complete),
        format!("- 初始 HEAD：{}", run.initial_head.as_deref().unwrap_or("未知")),
        format!("- 最终 HEAD：{}", run.final_head.as_deref().unwrap_or("未知")),
        format!("- 错误：{}", run.error.as_deref().unwrap_or("无")),
        "## 交付目标\n\n".to_string() + &run.objective,
        "## 验收标准\n\n".to_string() + &acceptance_text(run),
    ];
    if let Some(level) = assurance(run) {
        lines.push(format!("- 验收依据：{}", match level {
            Assurance::Verified => "工程验证与审核均通过",
            Assurance::ReviewOnly => "仅审核通过，未配置工程验证",
            Assurance::Incomplete => "证据不完整，不能确认工程验证通过",
        }));
    }
    if let Some(batch) = &run.batch_id { lines.insert(2, format!("- 派发批次：{batch}")); }
    if let Some(plan) = &run.plan {
        lines.push("## Leader 规划".into());
        push_stage_markdown(&mut lines, plan);
    }
    for attempt in &run.attempts {
        lines.push(format!("## 第 {} 次执行", attempt.number));
        for (node, source) in &attempt.reused {
            lines.push(format!("复用 {node} 第 {source} 轮成果（未重复调用）"));
        }
        for exchange in &attempt.exchanges {
            lines.push(format!("### 成员问答 · {} → {}\n\n{}", exchange.from, exchange.to, fenced_block(&exchange.question)));
            push_stage_markdown(&mut lines, &exchange.answer);
        }
        for member in &attempt.members {
            lines.push(format!("### {} · {}", member.name, member.node_id));
            for handoff in &member.handoffs {
                lines.push(format!("已纳入的上游摘要 · {} → {}\n\n{}",
                    handoff.from, member.node_id, fenced_block(&handoff.summary)));
            }
            push_stage_markdown(&mut lines, &member.evidence);
        }
        if let Some(worker) = &attempt.worker {
            push_stage_markdown(&mut lines, worker);
        }
        if let Some(verification) = &attempt.verification {
            push_stage_markdown(&mut lines, verification);
        }
        if let Some(review) = &attempt.review {
            push_stage_markdown(&mut lines, review);
        }
        lines.push(format!(
            "本轮结论：{}\n\n反馈：{}",
            if attempt.passed { "通过" } else { "未通过" },
            attempt.feedback.as_deref().unwrap_or("无")
        ));
    }
    lines.push("## 初始工作区证据（运行前）\n\n".to_string() + &fenced_block(&run.initial_diff));
    lines.push("## 最终工作区证据\n\n".to_string() + &fenced_block(&run.final_diff));
    lines.join("\n\n")
}

pub fn export(data_dir: &Path, id: &str, out_dir: &str) -> Result<String, String> {
    let run = load(data_dir, id)?;
    let output = PathBuf::from(out_dir);
    if !output.is_dir() {
        return Err("导出目录不存在".into());
    }
    let stem = format!("delivery-{}-evidence", run.id);
    let markdown = output.join(format!("{}.md", stem));
    util::atomic_write(&markdown, evidence_markdown(&run).as_bytes())?;
    let json = output.join(format!("{}.json", stem));
    util::write_json(&json, &serde_json::to_value(run).map_err(|e| e.to_string())?)?;
    Ok(markdown.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_denied_process_is_not_a_successful_worker() {
        assert!(codex_policy_denial("exec_command failed: CreateProcess { message: rejected: blocked by policy }"));
        assert!(!codex_policy_denial("I wrote documentation about blocked by policy errors"));
        assert!(!codex_policy_denial("exec_command failed: CreateProcess: missing tool"));
    }

    #[test]
    fn verdict_requires_explicit_marker() {
        assert_eq!(parse_verdict("looks good\nDELIVERY_VERDICT: PASS"), Some(true));
        assert_eq!(parse_verdict("reason\nDELIVERY_VERDICT: FAIL\n"), Some(false));
        assert_eq!(parse_verdict("DELIVERY_VERDICT: FAIL\nreason"), None);
        assert_eq!(parse_verdict("DELIVERY_VERDICT: PASS\nreason"), None);
        assert_eq!(parse_verdict("DELIVERY_VERDICT:PASS"), None);
        assert_eq!(parse_verdict("PASS"), None);
        assert_eq!(parse_verdict("delivery_verdict: pass"), None);
    }

    #[test]
    fn parses_claude_usage_and_cost() {
        let stdout = r#"{"result":"done","usage":{"input_tokens":120,"output_tokens":30},"total_cost_usd":0.012}"#;
        let (text, usage) = parse_agent_output("claude", stdout, None);
        assert_eq!(text, "done");
        assert_eq!(usage.total_tokens, 150);
        assert!(usage.reported);
        assert_eq!(usage.reported_cost_usd, Some(0.012));
    }

    #[test]
    fn claude_cached_tokens_count_towards_budget_at_the_worker_checkpoint() {
        let (root, mut run) = test_run();
        run.budget.max_tokens = Some(60_000);
        for (kind, input, output, created, cached) in [
            ("leader", 20, 1169, 5494, 10177),
            ("worker", 48, 3770, 18632, 98087),
        ] {
            let raw = serde_json::json!({"result":"done","usage":{
                "input_tokens":input, "output_tokens":output,
                "cache_creation_input_tokens":created, "cache_read_input_tokens":cached
            }});
            let mut stage = mock_ev(kind, true, "done");
            stage.usage = parse_agent_output("claude", &raw.to_string(), None).1;
            record_model_stage(&mut run, &stage);
            assert_eq!(budget_violation(&run).is_some(), kind == "worker");
        }
        assert_eq!(run.usage.total_tokens, 137397);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parses_codex_cumulative_usage() {
        let stdout = concat!(
            "{\"item\":{\"type\":\"agent_message\",\"text\":\"working\"}}\n",
            "{\"info\":{\"total_token_usage\":{\"input_tokens\":100,\"output_tokens\":20,\"total_tokens\":120}}}\n",
            "{\"info\":{\"total_token_usage\":{\"input_tokens\":140,\"output_tokens\":30,\"total_tokens\":170}}}\n"
        );
        let (text, usage) = parse_agent_output("codex", stdout, Some("done".into()));
        assert_eq!(text, "done");
        assert_eq!(usage.total_tokens, 170);
        assert_eq!(usage.input_tokens, 140);
    }

    #[test]
    fn codex_turn_usage_counts_cached_input_once_and_preserves_last_handoff() {
        let stdout=concat!(
            "{\"item\":{\"type\":\"agent_message\",\"text\":\"working\"}}\n",
            "{\"type\":\"turn.completed\",\"usage\":{\"input_tokens\":12359,\"cached_input_tokens\":150,\"output_tokens\":114}}\n",
            "{\"item\":{\"type\":\"agent_message\",\"text\":\"handoff\"}}\n");
        let (message,usage)=parse_agent_output("codex",stdout,None);
        assert_eq!(message,"handoff");assert_eq!(usage.total_tokens,12473);
        let mixed=format!("{stdout}{{\"info\":{{\"total_token_usage\":{{\"input_tokens\":15000,\"output_tokens\":200}}}}}}");
        assert_eq!(parse_agent_output("codex",&mixed,None).1.total_tokens,15200);
    }

    #[test]
    fn unknown_usage_is_not_reported_as_measured_zero() {
        let (_text, usage) = parse_agent_output("kimi", "plain response", None);
        assert!(!usage.reported);
        assert_eq!(usage.total_tokens, 0);
        let agent = AgentSpec {
            tool: "kimi".into(),
            provider_id: "p".into(),
            model: None,
            instructions: String::new(),
            input_price_per_million: 10.0,
            output_price_per_million: 10.0,
        };
        assert_eq!(estimate_cost(&agent, &usage), None);
    }

    #[test]
    fn truncation_preserves_char_boundaries() {
        let result = truncate_chars("汉".repeat(10).as_str(), 4);
        assert_eq!(result.chars().take(4).collect::<String>(), "汉汉汉汉");
        assert!(result.contains("已截断"));
    }

    #[test]
    fn partial_pricing_and_legacy_unknown_do_not_report_zero_cost() {
        let (root, mut run) = test_run();
        let mut stage = mock_ev_with_tokens("leader", 100);
        assert_eq!(estimate_cost(&run.leader, &usage_from_value(&serde_json::json!({"input_tokens":10}))), None);
        run.leader.input_price_per_million = 0.0;
        assert_eq!(estimate_cost(&run.leader, &stage.usage), None);
        let mut old = serde_json::to_value(&run).unwrap();
        old.as_object_mut().unwrap().remove("cost_complete");
        old.as_object_mut().unwrap().remove("batch_id");
        old["estimated_cost_usd"] = 0.into();
        old["plan"] = serde_json::to_value(&stage).unwrap();
        old["plan"]["estimated_cost_usd"] = 0.into();
        let data = root.join("data");
        util::write_json(&run_path(&data, &run.id), &old).unwrap();
        let restored = load(&data, &run.id).unwrap();
        assert_eq!(restored.estimated_cost_usd, None);
        assert!(!restored.cost_complete);
        assert_eq!(restored.plan.unwrap().estimated_cost_usd, None);

        record_model_stage(&mut run, &stage);
        stage.usage.reported_cost_usd = Some(0.0);
        assert_eq!(estimate_cost(&run.leader, &stage.usage), Some(0.0));
        stage.estimated_cost_usd = Some(1.01);
        record_model_stage(&mut run, &stage);
        assert_eq!(run.estimated_cost_usd, Some(1.01));
        assert!(!run.cost_complete);
        assert!(budget_violation(&run).unwrap().contains("费用"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn git_evidence_is_scoped_to_the_registered_subproject() {
        let (root, run) = test_run();
        let project = Path::new(&run.workspace_path);
        assert!(util::run("git", &["-C", &run.workspace_path, "init", "-q"]).success);
        let ui = project.join("ui");
        fs::create_dir_all(ui.join(".aiconsole")).unwrap();
        fs::write(ui.join(".aiconsole/key"), "home-private").unwrap();
        fs::write(project.join("other.txt"), "other-project").unwrap();
        fs::write(ui.join("交付.txt"), "changed-here").unwrap();
        let (_, evidence) = git_evidence(&ui);
        assert!(evidence.contains("changed-here"));
        assert!(!evidence.contains("other-project"));
        assert!(!evidence.contains("home-private"));
        fs::remove_dir_all(root).unwrap();
    }

    fn test_agent(tool: &str) -> AgentSpec {
        AgentSpec {
            tool: tool.into(),
            provider_id: format!("{}-provider", tool),
            model: Some("test-model".into()),
            instructions: String::new(),
            input_price_per_million: 1.0,
            output_price_per_million: 2.0,
        }
    }

    pub(super) fn test_run() -> (PathBuf, DeliveryRun) {
        let root = std::env::temp_dir().join(format!("delivery-test-{}", uuid::Uuid::new_v4()));
        let data_dir = root.join("data");
        let project = root.join("project");
        fs::create_dir_all(&project).unwrap();
        let workspace = Workspace {
            id: "workspace".into(),
            name: "Test".into(),
            project_path: project.to_string_lossy().to_string(),
            tool: "both".into(),
            provider_id: None,
            claude_provider_id: None,
            codex_provider_id: None,
            kimi_provider_id: None,
            model: None,
        };
        let providers = ["claude", "codex", "kimi"]
            .iter()
            .map(|tool| Provider {
                id: format!("{}-provider", tool),
                tool: (*tool).into(),
                name: (*tool).into(),
                base_url: "https://example.invalid/v1".into(),
                key: "sk-test-secret".into(),
                model: Some("test-model".into()),
                wire_api: None,
                active: false,
            })
            .collect::<Vec<_>>();
        let input = NewDeliveryRun {
            title: "Test delivery".into(),
            objective: "Implement and verify a small change".into(),
            workspace_id: workspace.id.clone(),
            acceptance_criteria: vec!["Tests pass".into()],
            verification_command: Some("cargo test".into()),
            leader: test_agent("claude"),
            worker: test_agent("codex"),
            reviewer: test_agent("kimi"),
            budget: DeliveryBudget {
                max_tokens: Some(1000),
                max_cost_usd: Some(1.0),
                max_attempts: 2,
                stage_timeout_secs: 30,
            },
        };
        let run = create(&data_dir, input, &[workspace], &providers).unwrap();
        (root, run)
    }

    // ── 图执行引擎的零成本 mock 测试：以脚本化证据驱动图遍历，作为行为规格 ──

    use std::collections::VecDeque;

    fn mock_ev(role: &str, success: bool, final_text: &str) -> StageEvidence {
        StageEvidence {
            id: uuid::Uuid::new_v4().to_string(),
            kind: role.into(),
            attempt: None,
            tool: "mock".into(),
            model: None,
            started_at: now(),
            finished_at: now(),
            duration_ms: 0,
            success,
            timed_out: false,
            exit_code: Some(if success { 0 } else { 1 }),
            prompt: String::new(),
            stdout: String::new(),
            stderr: String::new(),
            final_text: final_text.into(),
            usage: Usage::default(),
            estimated_cost_usd: None,
        }
    }

    fn mock_ev_with_tokens(role: &str, total_tokens: u64) -> StageEvidence {
        let mut e = mock_ev(role, true, "plan");
        e.usage = Usage {
            input_tokens: total_tokens,
            output_tokens: 0,
            total_tokens,
            reported: true,
            breakdown_reported: true,
            reported_cost_usd: None,
        };
        e
    }

    struct MockRunner {
        agent: HashMap<String, VecDeque<StageEvidence>>,
        verify: VecDeque<StageEvidence>,
        log: Vec<String>,
    }

    impl MockRunner {
        fn new() -> Self {
            Self {
                agent: HashMap::new(),
                verify: VecDeque::new(),
                log: Vec::new(),
            }
        }
        fn push_agent(&mut self, role: &str, evidence: StageEvidence) {
            self.agent.entry(role.into()).or_default().push_back(evidence);
        }
        fn push_verify(&mut self, evidence: StageEvidence) {
            self.verify.push_back(evidence);
        }
    }

    impl AgentRunner for MockRunner {
        fn prepare(&mut self, _run: &DeliveryRun) -> Result<(), String> {
            Ok(())
        }
        fn agent(&mut self, _run: &DeliveryRun, node: &GraphNode, attempt: Option<u32>, _prompt: String) -> StageEvidence {
            let role = node.role.clone().unwrap_or_default();
            self.log.push(format!("{}#{}", role, attempt.unwrap_or(0)));
            self.agent
                .get_mut(&role)
                .and_then(|q| q.pop_front())
                .unwrap_or_else(|| mock_ev(&role, true, ""))
        }
        fn verify(&mut self, _run: &DeliveryRun, _node: &GraphNode, attempt: u32) -> StageEvidence {
            self.log.push(format!("verify#{}", attempt));
            self.verify
                .pop_front()
                .unwrap_or_else(|| mock_ev("verification", true, ""))
        }
    }

    fn graph_for(run: &DeliveryRun) -> DeliveryGraph {
        crate::graph::default_graph(
            run.leader.clone(),
            run.worker.clone(),
            run.reviewer.clone(),
            run.verification_command.clone(),
        )
    }

    #[test]
    fn graph_success_path_with_verification() {
        let (root, mut run) = test_run();
        let data_dir = root.join("data");
        let graph = graph_for(&run);
        let mut runner = MockRunner::new();
        runner.push_agent("leader", mock_ev("leader", true, "plan"));
        runner.push_agent("worker", mock_ev("worker", true, "done"));
        runner.push_verify(mock_ev("verification", true, ""));
        runner.push_agent("reviewer", mock_ev("reviewer", true, "DELIVERY_VERDICT: PASS"));
        execute_graph(&graph, &mut run, &mut runner, &data_dir).unwrap();
        assert_eq!(run.status, DeliveryStatus::Passed);
        assert_eq!(run.attempts.len(), 1);
        assert!(run.attempts[0].passed);
        assert!(run.plan.is_some());
        assert_eq!(runner.log, vec!["leader#0", "worker#1", "verify#1", "reviewer#1"]);
        assert_eq!(run.assurance, Some(Assurance::Verified));
        run.attempts[0].verification = None;
        save(&run, &data_dir).unwrap();
        assert_eq!(load(&data_dir, &run.id).unwrap().assurance, Some(Assurance::Incomplete));
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn graph_success_path_without_verification() {
        let (root, mut run) = test_run();
        run.verification_command = None;
        let data_dir = root.join("data");
        let graph = graph_for(&run);
        let mut runner = MockRunner::new();
        runner.push_agent("leader", mock_ev("leader", true, "plan"));
        runner.push_agent("worker", mock_ev("worker", true, "done"));
        runner.push_agent("reviewer", mock_ev("reviewer", true, "DELIVERY_VERDICT: PASS"));
        execute_graph(&graph, &mut run, &mut runner, &data_dir).unwrap();
        assert_eq!(run.status, DeliveryStatus::Passed);
        assert_eq!(runner.log, vec!["leader#0", "worker#1", "reviewer#1"]);
        assert_eq!(run.assurance, Some(Assurance::ReviewOnly));
        assert!(evidence_markdown(&run).contains("仅审核通过"));
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn graph_rework_after_worker_failure() {
        let (root, mut run) = test_run();
        let data_dir = root.join("data");
        let graph = graph_for(&run);
        let mut runner = MockRunner::new();
        runner.push_agent("leader", mock_ev("leader", true, "plan"));
        runner.push_agent("worker", mock_ev("worker", false, "boom"));
        runner.push_agent("worker", mock_ev("worker", true, "done"));
        runner.push_verify(mock_ev("verification", true, ""));
        runner.push_agent("reviewer", mock_ev("reviewer", true, "DELIVERY_VERDICT: PASS"));
        execute_graph(&graph, &mut run, &mut runner, &data_dir).unwrap();
        assert_eq!(run.status, DeliveryStatus::Passed);
        assert_eq!(run.attempts.len(), 2);
        assert!(!run.attempts[0].passed);
        assert!(run.attempts[1].passed);
        assert_eq!(runner.log, vec!["leader#0", "worker#1", "worker#2", "verify#2", "reviewer#2"]);
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn graph_verification_failure_exhausts_attempts() {
        let (root, mut run) = test_run();
        let data_dir = root.join("data");
        let graph = graph_for(&run);
        let mut runner = MockRunner::new();
        runner.push_agent("leader", mock_ev("leader", true, "plan"));
        runner.push_agent("worker", mock_ev("worker", true, "done"));
        runner.push_verify(mock_ev("verification", false, ""));
        runner.push_agent("worker", mock_ev("worker", true, "done"));
        runner.push_verify(mock_ev("verification", false, ""));
        execute_graph(&graph, &mut run, &mut runner, &data_dir).unwrap();
        assert_eq!(run.status, DeliveryStatus::Failed);
        assert!(run.error.unwrap().contains("达到最大执行次数 2"));
        assert_eq!(run.attempts.len(), 2);
        assert_eq!(runner.log, vec!["leader#0", "worker#1", "verify#1", "worker#2", "verify#2"]);
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn graph_review_fail_triggers_rework() {
        let (root, mut run) = test_run();
        let data_dir = root.join("data");
        let graph = graph_for(&run);
        let mut runner = MockRunner::new();
        runner.push_agent("leader", mock_ev("leader", true, "plan"));
        runner.push_agent("worker", mock_ev("worker", true, "done"));
        runner.push_verify(mock_ev("verification", true, ""));
        runner.push_agent("reviewer", mock_ev("reviewer", true, "DELIVERY_VERDICT: FAIL"));
        runner.push_agent("worker", mock_ev("worker", true, "done"));
        runner.push_verify(mock_ev("verification", true, ""));
        runner.push_agent("reviewer", mock_ev("reviewer", true, "DELIVERY_VERDICT: PASS"));
        execute_graph(&graph, &mut run, &mut runner, &data_dir).unwrap();
        assert_eq!(run.status, DeliveryStatus::Passed);
        assert_eq!(run.attempts.len(), 2);
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn graph_missing_verdict_not_passed() {
        let (root, mut run) = test_run();
        run.budget.max_attempts = 1;
        let data_dir = root.join("data");
        let graph = graph_for(&run);
        let mut runner = MockRunner::new();
        runner.push_agent("leader", mock_ev("leader", true, "plan"));
        runner.push_agent("worker", mock_ev("worker", true, "done"));
        runner.push_verify(mock_ev("verification", true, ""));
        runner.push_agent("reviewer", mock_ev("reviewer", true, "没有标记的输出"));
        execute_graph(&graph, &mut run, &mut runner, &data_dir).unwrap();
        assert_eq!(run.status, DeliveryStatus::Failed);
        assert!(run.attempts[0].feedback.as_ref().unwrap().contains("DELIVERY_VERDICT"));
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn graph_budget_checkpoint_stops_run() {
        let (root, mut run) = test_run();
        run.budget.max_tokens = Some(1);
        let data_dir = root.join("data");
        let graph = graph_for(&run);
        let mut runner = MockRunner::new();
        runner.push_agent("leader", mock_ev_with_tokens("leader", 100));
        execute_graph(&graph, &mut run, &mut runner, &data_dir).unwrap();
        assert_eq!(run.status, DeliveryStatus::BudgetExceeded);
        assert!(run.plan.is_some());
        assert!(run.attempts.is_empty());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn graph_leader_failure_never_starts_worker() {
        let (root, mut run) = test_run();
        let data_dir = root.join("data");
        let graph = graph_for(&run);
        let mut runner = MockRunner::new();
        runner.push_agent("leader", mock_ev("leader", false, ""));
        execute_graph(&graph, &mut run, &mut runner, &data_dir).unwrap();
        assert_eq!(run.status, DeliveryStatus::Failed);
        assert!(run.error.unwrap().contains("Leader 规划失败"));
        assert!(run.attempts.is_empty());
        assert_eq!(runner.log, vec!["leader#0"]);
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn persisted_run_contains_no_provider_secret() {
        let (root, run) = test_run();
        let data_dir = root.join("data");
        let json = fs::read_to_string(run_path(&data_dir, &run.id)).unwrap();
        assert!(!json.contains("sk-test-secret"));
        assert!(json.contains("Tests pass"));
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn active_run_cannot_be_deleted_and_recovers_as_interrupted() {
        let (root, run) = test_run();
        let data_dir = root.join("data");
        assert!(delete(&data_dir, &run.id).is_err());
        recover_interrupted(&data_dir);
        let recovered = load(&data_dir, &run.id).unwrap();
        assert_eq!(recovered.status, DeliveryStatus::Interrupted);
        assert!(recovered.error.unwrap().contains("应用重启"));
        delete(&data_dir, &run.id).unwrap();
        assert!(!run_dir(&data_dir, &run.id).exists());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn export_writes_markdown_and_json_without_secret() {
        let (root, run) = test_run();
        let data_dir = root.join("data");
        let out = root.join("out");
        fs::create_dir_all(&out).unwrap();
        let markdown = export(&data_dir, &run.id, &out.to_string_lossy()).unwrap();
        let report = fs::read_to_string(markdown).unwrap();
        assert!(report.contains("交付证据"));
        assert!(report.contains("Tests pass"));
        assert!(!report.contains("sk-test-secret"));
        assert!(out.join(format!("delivery-{}-evidence.json", run.id)).exists());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn budget_uses_only_reported_usage() {
        let (root, mut run) = test_run();
        assert!(budget_violation(&run).is_none());
        run.usage.reported = false;
        run.usage.total_tokens = 0;
        assert!(budget_violation(&run).is_none(), "未知用量不能伪造成超预算数值");
        run.usage.reported = true;
        run.usage.total_tokens = 1001;
        assert!(budget_violation(&run).unwrap().contains("超过预算"));
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn claude_and_codex_prompts_use_stdin_contract() {
        let (root, run) = test_run();
        let output = root.join("message.txt");
        let home = root.join("home");
        let prompt = "hello & \"world\"";
        let claude = cli_args(&run, &run.leader, "leader", prompt, &output, &home);
        assert!(!claude.iter().any(|arg| arg == prompt));
        let codex = cli_args(&run, &run.worker, "worker", prompt, &output, &home);
        assert_eq!(codex.last().map(String::as_str), Some("-"));
        // exec 子命令不接受 --ask-for-approval;必须用 -c 覆盖审批策略。
        assert!(!codex.iter().any(|arg| arg == "--ask-for-approval"));
        assert!(codex.iter().any(|arg| arg == "approval_policy='never'"));
        let kimi = cli_args(&run, &run.reviewer, "reviewer", prompt, &output, &home);
        assert!(kimi.iter().any(|arg| arg == prompt));
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn kimi_prompt_mode_never_uses_conflicting_flags() {
        let (root, run) = test_run();
        let output = root.join("message.txt");
        let home = root.join("home");
        let kimi_agent = test_agent("kimi");
        for kind in ["leader", "worker", "reviewer"] {
            let args = cli_args(&run, &kimi_agent, kind, "task", &output, &home);
            // --prompt 与 --plan/--yolo/--auto 互斥,组合会在启动时被拒绝。
            assert!(!args.iter().any(|a| a == "--plan" || a == "--yolo" || a == "--auto"));
            assert!(args.iter().any(|a| a == "stream-json"));
            if kind == "worker" {
                assert!(!args.iter().any(|a| a == "--agent-file"));
            } else {
                assert!(args.iter().any(|a| a == "--agent-file"));
            }
        }
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn kimi_readonly_home_contains_agent_file() {
        let root = std::env::temp_dir().join(format!("delivery-test-{}", uuid::Uuid::new_v4()));
        let provider = Provider {
            id: "kimi-provider".into(),
            tool: "kimi".into(),
            name: "kimi".into(),
            base_url: "https://example.invalid/v1".into(),
            key: "sk-test-secret".into(),
            model: Some("test-model".into()),
            wire_api: None,
            active: false,
        };
        let home = root.join("leader-home");
        materialize_agent(&test_agent("kimi"), &provider, &home, "leader").unwrap();
        let agent_md = fs::read_to_string(home.join("agent.md")).unwrap();
        assert!(agent_md.contains("tools:"));
        assert!(agent_md.contains("subagents: []"));
        let worker_home = root.join("worker-home");
        materialize_agent(&test_agent("kimi"), &provider, &worker_home, "worker").unwrap();
        assert!(!worker_home.join("agent.md").exists());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn parses_kimi_stream_json_final_reply() {
        let stdout = concat!(
            "{\"role\":\"assistant\",\"content\":\"working\",\"tool_calls\":[{\"name\":\"Read\"}]}\n",
            "{\"role\":\"assistant\",\"content\":\"DELIVERY_VERDICT: PASS\"}\n",
            "{\"type\":\"session.resume_hint\",\"session_id\":\"s1\"}\n"
        );
        let (text, usage) = parse_agent_output("kimi", stdout, None);
        assert_eq!(text, "DELIVERY_VERDICT: PASS");
        assert!(!usage.reported);
        assert_eq!(parse_verdict(&text), Some(true));
        // 无法解析时保留原文,不猜测用量。
        let (text2, _) = parse_agent_output("kimi", "plain fallback", None);
        assert_eq!(text2, "plain fallback");
    }

    #[test]
    fn verdict_invalid_last_marker_does_not_fallback_to_earlier_pass() {
        assert_eq!(parse_verdict("DELIVERY_VERDICT: PASS\nDELIVERY_VERDICT: MAYBE"), None);
        assert_eq!(parse_verdict("DELIVERY_VERDICT: PASS\nDELIVERY_VERDICT: FAILED"), None);
        assert_eq!(parse_verdict("DELIVERY_VERDICT: FAIL\nDELIVERY_VERDICT: PASS"), Some(true));
    }

    #[test]
    fn explicit_zero_usage_is_reported_not_missing() {
        let usage = usage_from_value(&serde_json::json!({"input_tokens":0,"output_tokens":0}));
        assert!(usage.reported, "字段齐全的真实零用量必须标记为已上报");
        assert_eq!(usage.total_tokens, 0);
        assert!(!usage_from_value(&serde_json::json!({})).reported);
    }

    #[test]
    fn markdown_fence_survives_embedded_backticks() {
        let block = fenced_block("before\n```\ncode\n```\nafter");
        assert!(block.starts_with("````text\n"));
        assert!(block.ends_with("\n````"));
        assert!(fenced_block("no backticks").starts_with("```text\n"));
    }

    #[test]
    fn overlong_verification_command_is_rejected() {
        let input = NewDeliveryRun {
            title: "t".into(),
            objective: "o".into(),
            workspace_id: "ws".into(),
            acceptance_criteria: vec!["c".into()],
            verification_command: Some("x".repeat(8_001)),
            leader: test_agent("claude"),
            worker: test_agent("codex"),
            reviewer: test_agent("kimi"),
            budget: DeliveryBudget { max_tokens: None, max_cost_usd: None, max_attempts: 1, stage_timeout_secs: 30 },
        };
        let root = std::env::temp_dir().join(format!("delivery-test-{}", uuid::Uuid::new_v4()));
        assert!(create(&root, input, &[], &[]).is_err());
    }

    #[test]
    fn process_captures_stdin_stdout_and_stderr() {
        let command = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/C", "more"]);
            c
        } else {
            Command::new("cat")
        };
        let (output, timed_out, _duration) = capture_process(
            command,
            5,
            Some("prompt with & special characters\n".into()),
        );
        assert!(output.success, "{}", output.stderr);
        assert!(!timed_out);
        assert!(output.stdout.contains("prompt with & special characters"));
    }

    // ---- 真实 CLI 端到端验收(授权后手动运行,默认不执行) ----
    // cargo test --manifest-path src-tauri/Cargo.toml real_cli -- --ignored --nocapture --test-threads=1
    // 消耗模型额度,只修改临时测试项目;供应商来自应用自身 config.json,密钥绝不打印。

    /// 授权维护工具:从全局 CLI 配置导入供应商到应用 config.json(密钥不打印)。
    /// cargo test --manifest-path src-tauri/Cargo.toml e2e_import -- --ignored --nocapture
    #[test]
    #[ignore]
    fn e2e_import_providers_from_global() {
        let config_path = dirs::data_dir().unwrap().join("auto-flows").join("config.json");
        let (mut cfg, _) = crate::store::load(&config_path);
        for tool in ["claude", "codex", "kimi"] {
            match providers::import_current(tool) {
                Ok(p) => {
                    let has_key = !p.key.trim().is_empty();
                    eprintln!(
                        "[import] {} baseSet={} hasKey={} model={:?} wire={:?}",
                        tool,
                        !p.base_url.trim().is_empty(),
                        has_key,
                        p.model,
                        p.wire_api
                    );
                    if has_key {
                        // 同名导入记录幂等替换,避免重复运行产生重复供应商。
                        cfg.providers.retain(|x| !(x.tool == p.tool && x.name == p.name));
                        providers::upsert(&mut cfg.providers, p);
                    }
                }
                Err(e) => eprintln!("[import] {} 失败: {}", tool, e),
            }
        }
        crate::store::save(&config_path, &cfg).unwrap();
        eprintln!("[import] 已保存 {} 个供应商到应用配置", cfg.providers.len());
    }

    fn e2e_providers() -> Option<Vec<Provider>> {
        let config_path = match std::env::var_os("AUTOFLOWS_TEST_CONFIG") {
            Some(path) => PathBuf::from(path),
            None => dirs::data_dir()?.join("auto-flows").join("config.json"),
        };
        let (cfg, _) = crate::store::load(&config_path);
        let out: Vec<Provider> = cfg
            .providers
            .iter()
            .filter(|p| !p.key.trim().is_empty())
            .cloned()
            .collect();
        if out.is_empty() {
            None
        } else {
            Some(out)
        }
    }

    /// 临时 Git 项目:含一个 todo!() 的 add 函数与必然失败的测试,任务可确定完成。
    fn e2e_project(root: &Path) -> PathBuf {
        let project = root.join("project");
        fs::create_dir_all(project.join("src")).unwrap();
        fs::write(
            project.join("Cargo.toml"),
            "[package]\nname = \"e2e-target\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        fs::write(
            project.join("src/lib.rs"),
            "pub fn add(a: i32, b: i32) -> i32 { todo!() }\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n    #[test]\n    fn adds() { assert_eq!(add(2, 3), 5); }\n}\n",
        )
        .unwrap();
        let p = project.to_string_lossy().to_string();
        assert!(util::run("git", &["-C", &p, "init", "-q"]).success);
        util::run("git", &["-C", &p, "add", "."]);
        assert!(util::run(
            "git",
            &["-C", &p, "-c", "user.email=e2e@test.local", "-c", "user.name=e2e", "commit", "-q", "-m", "init"]
        )
        .success);
        project
    }

    pub(super) fn e2e_workspace(project: &Path) -> Workspace {
        Workspace {
            id: "e2e-ws".into(),
            name: "E2E".into(),
            project_path: project.to_string_lossy().to_string(),
            tool: "both".into(),
            ..Default::default()
        }
    }

    pub(super) fn e2e_input(providers: &[Provider], verification: &str, max_cost: f64, attempts: u32) -> NewDeliveryRun {
        // 优先按角色选择对应 CLI 的供应商;缺少时回退到第一个可用供应商(角色 CLI 随之改变)。
        let agent = |tool: &str| {
            let p = providers
                .iter()
                .find(|p| p.tool == tool)
                .unwrap_or(&providers[0]);
            AgentSpec {
                tool: p.tool.clone(),
                provider_id: p.id.clone(),
                model: None,
                instructions: String::new(),
                input_price_per_million: 0.0,
                output_price_per_million: 0.0,
            }
        };
        NewDeliveryRun {
            title: "E2E: implement add".into(),
            objective: "实现 src/lib.rs 中的 add 函数,使 cargo test 通过。只修改 src/lib.rs 的函数体,不要修改测试、不要新增依赖、不要执行 git commit。".into(),
            workspace_id: "e2e-ws".into(),
            acceptance_criteria: vec!["cargo test 全部通过".into(), "add(2, 3) 返回 5".into()],
            verification_command: Some(verification.into()),
            leader: agent("claude"),
            worker: agent("codex"),
            reviewer: agent("kimi"),
            budget: DeliveryBudget {
                max_tokens: Some(300_000),
                max_cost_usd: Some(max_cost),
                max_attempts: attempts,
                stage_timeout_secs: 240,
            },
        }
    }

    #[test]
    #[ignore = "requires installed Claude Code and Kimi Code CLIs; uses a loopback provider"]
    fn installed_clis_dispatch_three_subprojects() {
        use std::process::Child;
        struct Fixture(Child);
        impl Drop for Fixture {
            fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); }
        }
        let root = std::env::temp_dir().join(format!("dispatch-local-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-fixtures/dispatch-provider.mjs");
        let _server = Fixture(Command::new("node").arg(fixture).arg(&root).spawn().unwrap());
        let port = (0..100).find_map(|_| {
            thread::sleep(Duration::from_millis(50));
            fs::read_to_string(root.join("port")).ok()?.parse::<u16>().ok()
        }).expect("local provider must start");
        let providers: Vec<_> = ["claude", "kimi"].iter().map(|tool| Provider {
            id: tool.to_string(), tool: tool.to_string(), name: tool.to_string(),
            base_url: format!("http://127.0.0.1:{port}{}", if *tool == "kimi" { "/v1" } else { "" }),
            key: "local-fixture-secret".into(), model: None, wire_api: None, active: false,
        }).collect();
        let cases = [
            ("frontend", "claude", "claude-sonnet-4-5"),
            ("backend", "claude", "claude-haiku-4-5"),
            ("docs", "kimi", "fixture-kimi"),
        ];
        let mut jobs = Vec::new();
        let mut workspaces = Vec::new();
        for (name, tool, model) in cases {
            let path = root.join(name);
            fs::create_dir(&path).unwrap();
            let mut ws = e2e_workspace(&path);
            ws.id = name.into();
            let mut job = e2e_input(&providers, "node verify.cjs", 0.50, 1);
            fs::write(path.join("verify.cjs"), format!(
                "require('node:assert').strictEqual(require('node:fs').readFileSync('delivery.txt','utf8').trim(), '{model}');"
            )).unwrap();
            job.workspace_id = ws.id.clone();
            job.objective = format!("JOB_{name} Write delivery.txt containing {model}.");
            job.acceptance_criteria = vec!["node verify.cjs exits 0".into()];
            job.budget.stage_timeout_secs = 40;
            for role in [&mut job.leader, &mut job.worker, &mut job.reviewer] {
                role.tool = tool.into();
                role.provider_id = tool.into();
                role.model = Some(model.into());
            }
            jobs.push(job);
            workspaces.push(ws);
        }
        let data = root.join("data");
        let runs = Dispatcher::default().start(&data, jobs, &workspaces, &providers).unwrap();
        let deadline = Instant::now() + Duration::from_secs(145);
        for (r, (name, _, model)) in runs.iter().zip(cases) {
            let result = loop {
                let r = load(&data, &r.id).unwrap();
                if r.status.is_terminal() { break r; }
                assert!(Instant::now() < deadline, "timed out: {name} ({})", root.display());
                thread::sleep(Duration::from_millis(150));
            };
            assert_eq!(result.status, DeliveryStatus::Passed, "{name}: {:?}, see {}", result.error, root.display());
            let attempt = &result.attempts[0];
            assert!(attempt.verification.as_ref().unwrap().success);
            assert_eq!(attempt.worker.as_ref().unwrap().model.as_deref(), Some(model));
            assert_eq!(result.batch_id, runs[0].batch_id);
            assert!(result.batch_id.is_some());
            assert_eq!(fs::read_to_string(root.join(name).join("delivery.txt")).unwrap().trim(), model);
            let markdown = export(&data, &r.id, &root.to_string_lossy()).unwrap();
            assert!(!fs::read_to_string(markdown).unwrap().contains(&providers[0].key));
            assert!(!fs::read_to_string(run_path(&data, &r.id)).unwrap().contains(&providers[0].key));
        }
        drop(_server);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore]
    fn real_cli_success_path() {
        let providers = match e2e_providers() {
            Some(p) => p,
            None => {
                eprintln!("[E2E] 跳过:应用 config.json 缺少三个 CLI 的可用供应商(先在供应商页配置)");
                return;
            }
        };
        let root = std::env::temp_dir().join(format!("delivery-e2e-{}", uuid::Uuid::new_v4()));
        let data_dir = root.join("data");
        let project = e2e_project(&root);
        let input = e2e_input(&providers, "cargo test", 2.0, 2);
        let run = create(&data_dir, input, &[e2e_workspace(&project)], &providers).unwrap();
        let global_files = [
            crate::paths::claude_settings(),
            crate::paths::codex_config(),
            crate::paths::codex_auth(),
            crate::paths::kimi_config_toml(),
        ];
        let before: Vec<_> = global_files.iter().map(|f| fs::read(f).ok()).collect();
        execute(&data_dir, run.clone(), providers.clone());
        let after: Vec<_> = global_files.iter().map(|f| fs::read(f).ok()).collect();
        assert_eq!(before, after, "交付运行不得修改全局供应商配置");
        let run = load(&data_dir, &run.id).unwrap();
        eprintln!("[E2E] status={:?} error={:?}", run.status, run.error);
        eprintln!(
            "[E2E] usage_complete={} tokens={} cost={:?}",
            run.usage_complete, run.usage.total_tokens, run.estimated_cost_usd
        );
        if let Some(p) = &run.plan {
            eprintln!(
                "[E2E] leader({}): success={} reported={} tokens={}",
                p.tool, p.success, p.usage.reported, p.usage.total_tokens
            );
        }
        for a in &run.attempts {
            if let Some(w) = &a.worker {
                eprintln!(
                    "[E2E] worker({}): success={} reported={} tokens={} exit={:?}",
                    w.tool, w.success, w.usage.reported, w.usage.total_tokens, w.exit_code
                );
                if !w.usage.reported {
                    // 用量未上报时输出候选 JSONL 行,用于核对真实输出格式。
                    for line in w.stdout.lines().filter(|l| l.contains("usage") || l.contains("token")).take(5) {
                        eprintln!("[E2E] codex usage candidate: {}", line);
                    }
                }
            }
            if let Some(v) = &a.verification {
                eprintln!("[E2E] verification: success={} exit={:?}", v.success, v.exit_code);
            }
            if let Some(r) = &a.review {
                eprintln!(
                    "[E2E] reviewer({}): success={} verdict={:?}",
                    r.tool,
                    r.success,
                    parse_verdict(&r.final_text)
                );
                if !r.success {
                    let snippet: String = r.stderr.chars().take(500).collect();
                    eprintln!("[E2E] reviewer stderr: {}", snippet);
                }
            }
        }
        assert_eq!(run.status, DeliveryStatus::Passed, "详见上方 [E2E] 输出");
        let lib = fs::read_to_string(project.join("src/lib.rs")).unwrap();
        assert!(!lib.contains("todo!"), "Worker 必须实际修改文件");
        let out = root.join("out");
        fs::create_dir_all(&out).unwrap();
        let md = export(&data_dir, &run.id, &out.to_string_lossy()).unwrap();
        let report = fs::read_to_string(&md).unwrap();
        let json = fs::read_to_string(out.join(format!("delivery-{}-evidence.json", run.id))).unwrap();
        for p in &providers {
            assert!(!report.contains(&p.key), "Markdown 不得包含密钥");
            assert!(!json.contains(&p.key), "JSON 不得包含密钥");
        }
        eprintln!("[E2E] 成功路径通过;证据: {}", md);
        eprintln!("[E2E] 临时目录(含完整证据,手动清理): {}", root.display());
    }

    #[test]
    #[ignore]
    fn real_cli_failing_verification_never_passes() {
        let providers = match e2e_providers() {
            Some(p) => p,
            None => {
                eprintln!("[E2E-fail] 跳过:无可用供应商");
                return;
            }
        };
        let root = std::env::temp_dir().join(format!("delivery-e2e-fail-{}", uuid::Uuid::new_v4()));
        let data_dir = root.join("data");
        let project = e2e_project(&root);
        let input = e2e_input(&providers, "exit 1", 2.0, 1);
        let run = create(&data_dir, input, &[e2e_workspace(&project)], &providers).unwrap();
        execute(&data_dir, run.clone(), providers.clone());
        let run = load(&data_dir, &run.id).unwrap();
        eprintln!("[E2E-fail] status={:?} error={:?}", run.status, run.error);
        assert_eq!(run.status, DeliveryStatus::Failed);
        let a = &run.attempts[0];
        assert!(a.worker.as_ref().unwrap().success, "Worker 应成功(验证失败分支前提)");
        assert!(!a.verification.as_ref().unwrap().success);
        assert!(a.review.is_none(), "验证失败不得调用 Reviewer");
        assert!(!a.passed);
        eprintln!("[E2E-fail] 验证失败路径通过;临时目录: {}", root.display());
    }

    #[test]
    #[ignore]
    fn real_cli_budget_checkpoint_stops_run() {
        let providers = match e2e_providers() {
            Some(p) => p,
            None => {
                eprintln!("[E2E-budget] 跳过:无可用供应商");
                return;
            }
        };
        let root = std::env::temp_dir().join(format!("delivery-e2e-budget-{}", uuid::Uuid::new_v4()));
        let data_dir = root.join("data");
        let project = e2e_project(&root);
        let mut input = e2e_input(&providers, "cargo test", 0.15, 1);
        input.budget.stage_timeout_secs = 60;
        // 极小 Token 预算:Leader 真实上报用量后必然在检查点停止。
        input.budget.max_tokens = Some(1);
        let run = create(&data_dir, input, &[e2e_workspace(&project)], &providers).unwrap();
        execute(&data_dir, run.clone(), providers.clone());
        let run = load(&data_dir, &run.id).unwrap();
        eprintln!(
            "[E2E-budget] status={:?} tokens={} error={:?}",
            run.status, run.usage.total_tokens, run.error
        );
        assert_eq!(run.status, DeliveryStatus::BudgetExceeded);
        assert!(run.plan.is_some(), "Leader 证据必须保留");
        assert!(run.attempts.is_empty(), "超预算后不得启动 Worker");
        eprintln!("[E2E-budget] 预算止损路径通过，已知费用：{}", display_cost(run.estimated_cost_usd));
        fs::remove_dir_all(root).unwrap();
    }

    /// 零成本参数冒烟:用假供应商驱动真实 codex/kimi 进程,
    /// 只验证修复后的参数组合不再被启动拒绝;认证/网络立即失败,不消耗模型额度。
    #[test]
    #[ignore]
    fn real_cli_args_accepted_zero_cost() {
        let root = std::env::temp_dir().join(format!("delivery-smoke-{}", uuid::Uuid::new_v4()));
        let data_dir = root.join("data");
        let project = root.join("project");
        fs::create_dir_all(&project).unwrap();
        let workspace = Workspace {
            id: "smoke-ws".into(),
            name: "Smoke".into(),
            project_path: project.to_string_lossy().to_string(),
            tool: "both".into(),
            ..Default::default()
        };
        let fake = |tool: &str| Provider {
            id: format!("fake-{tool}"),
            tool: tool.into(),
            name: "fake".into(),
            base_url: "https://example.invalid/v1".into(),
            key: "sk-invalid-zero-cost".into(),
            model: Some("test-model".into()),
            wire_api: if tool == "codex" { Some("responses".into()) } else { None },
            active: false,
        };
        let providers = vec![fake("claude"), fake("codex"), fake("kimi")];
        let agent = |tool: &str| AgentSpec {
            tool: tool.into(),
            provider_id: format!("fake-{tool}"),
            model: None,
            instructions: String::new(),
            input_price_per_million: 0.0,
            output_price_per_million: 0.0,
        };
        let input = NewDeliveryRun {
            title: "smoke".into(),
            objective: "smoke".into(),
            workspace_id: workspace.id.clone(),
            acceptance_criteria: vec!["smoke".into()],
            verification_command: None,
            leader: agent("claude"),
            worker: agent("codex"),
            reviewer: agent("kimi"),
            budget: DeliveryBudget {
                max_tokens: None,
                max_cost_usd: None,
                max_attempts: 1,
                stage_timeout_secs: 30,
            },
        };
        let run = create(&data_dir, input, &[workspace], &providers).unwrap();
        let rejection = [
            "unexpected argument",
            "cannot be used with",
            "mutually exclusive",
            "unrecognized subcommand",
            "error: invalid value",
        ];
        for (tool, kind) in [("codex", "worker"), ("codex", "leader"), ("kimi", "worker"), ("kimi", "leader")] {
            let p = providers.iter().find(|p| p.tool == tool).unwrap();
            let stage = run_agent(&run, &data_dir, &agent(tool), p, kind, None, "ping".into());
            let snippet: String = stage.stderr.chars().take(400).collect();
            eprintln!("[smoke] {tool}/{kind}: exit={:?} stderr={}", stage.exit_code, snippet);
            let lower = stage.stderr.to_ascii_lowercase();
            for phrase in rejection {
                assert!(
                    !lower.contains(phrase),
                    "{tool}/{kind} 仍被启动拒绝: {phrase}"
                );
            }
        }
        eprintln!("[smoke] 参数组合均被真实 CLI 接受(认证/网络失败为预期)");
        fs::remove_dir_all(&root).ok();
    }
}

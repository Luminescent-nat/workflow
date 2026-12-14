// MVP 阶段:基座模块的部分 API 暂未被全部调用,先放开 dead_code 警告。
#![allow(dead_code)]

mod conversations;
mod delivery;
mod env_detect;
mod graph;
mod installer;
mod logs;
mod paths;
mod providers;
mod snapshots;
mod state;
mod store;
mod util;
mod workspaces;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tauri::Manager;

use conversations::{ConversationSourceInfo, SessionInfo};
use delivery::DeliveryRun;
use logs::LogEntry;
use providers::Provider;
use state::AppState;
use util::CmdOutput;
use workspaces::Workspace;

#[derive(serde::Serialize)]
pub struct AppInfo {
    name: String,
    version: String,
    update_version: String,
    data_dir: String,
}

#[tauri::command]
fn app_info(state: tauri::State<AppState>) -> AppInfo {
    AppInfo {
        name: "Auto flows".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        update_version: option_env!("AI_DEV_CONSOLE_UPDATE_VERSION")
            .unwrap_or(env!("CARGO_PKG_VERSION"))
            .to_string(),
        data_dir: state.data_dir.to_string_lossy().to_string(),
    }
}

#[tauri::command]
fn read_logs(state: tauri::State<AppState>, limit: Option<usize>) -> Vec<LogEntry> {
    match state.logs.lock() {
        Ok(buf) => buf.recent(limit.unwrap_or(500)),
        Err(_) => Vec::new(),
    }
}

// ---- 路径安全校验 ----

fn workspaces_of(state: &AppState) -> Vec<Workspace> {
    state
        .config
        .lock()
        .map(|c| c.workspaces.clone())
        .unwrap_or_default()
}

#[cfg(test)]
fn validate_ws_scope(scope: &str, workspaces: &[Workspace]) -> Result<(), String> {
    if scope == "global" || scope == "codex-global" || scope == "kimi-global" {
        return Ok(());
    }
    let raw = scope.strip_prefix("ws:").ok_or_else(|| "未知范围".to_string())?;
    let target = std::fs::canonicalize(raw).map_err(|e| e.to_string())?;
    let allowed = workspaces.iter().any(|ws| {
        std::fs::canonicalize(PathBuf::from(&ws.project_path).join(".aiconsole"))
            .is_ok_and(|root| target.starts_with(root))
    });
    allowed.then_some(()).ok_or_else(|| "范围路径不在已注册工作区内".into())
}

/// 会话文件路径白名单:各来源的 session_scope(新增来源自动纳入)、
/// 已注册工作区的 <project>/.aiconsole/、<data_dir>/imports。
fn validate_session_path(path: &str, data_dir: &Path, workspaces: &[Workspace]) -> Result<(), String> {
    let target = std::fs::canonicalize(path)
        .map_err(|e| format!("会话文件不存在或无法访问 {}: {}", path, e))?;
    let mut roots: Vec<PathBuf> = conversations::sources()
        .iter()
        .map(|s| s.session_scope(data_dir))
        .collect();
    roots.push(data_dir.join("imports"));
    for ws in workspaces {
        roots.push(PathBuf::from(&ws.project_path).join(".aiconsole"));
    }
    for root in &roots {
        if let Ok(root) = std::fs::canonicalize(root) {
            if target.starts_with(&root) {
                return Ok(());
            }
        }
    }
    Err(format!("会话路径不在允许的目录内: {}", path))
}

// ---- 功能1/2/3 环境 ----

#[tauri::command]
async fn detect_environment(state: tauri::State<'_, AppState>) -> Result<Vec<env_detect::ToolStatus>, String> {
    let list = tauri::async_runtime::spawn_blocking(env_detect::detect_all)
        .await
        .map_err(|e| e.to_string())?;
    state.log("info", "env", format!("环境检测完成: {} 项", list.len()));
    Ok(list)
}

#[tauri::command]
async fn install_tool(state: tauri::State<'_, AppState>, target: String) -> Result<CmdOutput, String> {
    state.log("info", "installer", format!("开始安装: {}", target));
    let target_for_task = target.clone();
    let out = tauri::async_runtime::spawn_blocking(move || installer::install(&target_for_task))
        .await
        .map_err(|e| e.to_string())?;
    util::refresh_process_path();
    state.log(
        if out.success { "info" } else { "error" },
        "installer",
        format!("安装结束 {}: success={} code={:?}", target, out.success, out.code),
    );
    Ok(out)
}

#[tauri::command]
async fn uninstall_tool(state: tauri::State<'_, AppState>, target: String) -> Result<CmdOutput, String> {
    state.log("info", "installer", format!("开始卸载: {}", target));
    let target_for_task = target.clone();
    let out = tauri::async_runtime::spawn_blocking(move || installer::uninstall(&target_for_task))
        .await
        .map_err(|e| e.to_string())?;
    util::refresh_process_path();
    state.log(
        if out.success { "info" } else { "error" },
        "installer",
        format!("卸载结束 {}: success={}", target, out.success),
    );
    Ok(out)
}

#[tauri::command]
async fn update_tool(state: tauri::State<'_, AppState>, target: String) -> Result<CmdOutput, String> {
    state.log("info", "installer", format!("开始更新: {}", target));
    let target_for_task = target.clone();
    let out = tauri::async_runtime::spawn_blocking(move || installer::update(&target_for_task))
        .await
        .map_err(|e| e.to_string())?;
    util::refresh_process_path();
    state.log(
        if out.success { "info" } else { "error" },
        "installer",
        format!("更新结束 {}: success={}", target, out.success),
    );
    Ok(out)
}

// ---- 功能4 供应商 ----

#[tauri::command]
fn list_providers(state: tauri::State<AppState>, tool: String) -> Vec<Provider> {
    let cfg = state.config.lock().expect("config lock");
    providers::list(&cfg.providers, &tool)
}

#[tauri::command]
fn upsert_provider(state: tauri::State<AppState>, provider: Provider) -> Result<Provider, String> {
    let saved = {
        let mut cfg = state.config.lock().map_err(|_| "配置锁定失败".to_string())?;
        providers::upsert(&mut cfg.providers, provider)
    };
    state.save_config()?;
    state.log("info", "providers", format!("保存供应商: {} ({})", saved.name, saved.tool));
    Ok(saved)
}

#[tauri::command]
fn delete_provider(state: tauri::State<AppState>, id: String) -> Result<(), String> {
    {
        let mut cfg = state.config.lock().map_err(|_| "配置锁定失败".to_string())?;
        providers::delete(&mut cfg.providers, &id);
    }
    state.save_config()?;
    state.log("info", "providers", format!("删除供应商: {}", id));
    Ok(())
}

#[tauri::command]
fn switch_provider(state: tauri::State<AppState>, id: String) -> Result<(), String> {
    {
        let mut cfg = state.config.lock().map_err(|_| "配置锁定失败".to_string())?;
        providers::switch(&mut cfg.providers, &state.data_dir, &id)?;
    }
    state.save_config()?;
    state.log("info", "providers", format!("切换供应商: {}", id));
    Ok(())
}

#[tauri::command]
fn import_current_provider(tool: String) -> Result<Provider, String> {
    providers::import_current(&tool)
}

// ---- 多 CLI 交付运行 ----

#[tauri::command]
async fn model_catalog(state: tauri::State<'_, AppState>, tool: String, provider_id: String) -> Result<delivery::catalog::ModelCatalog,String> {
    if provider_id == "@local" {
        return tauri::async_runtime::spawn_blocking(move || delivery::catalog::local(&tool)).await.map_err(|_| "模型目录查询失败")?;
    }
    let provider = state.config.lock().map_err(|_| "配置锁定失败")?.providers.iter()
        .find(|p| p.tool == tool && p.id == provider_id).cloned().ok_or("供应商不存在")?;
    delivery::catalog::provider(&provider).await
}

#[tauri::command]
fn list_model_profiles(state: tauri::State<AppState>) -> Result<Vec<delivery::catalog::ModelProfile>, String> {
    Ok(state.config.lock().map_err(|_| "配置锁定失败")?.model_profiles.clone())
}

#[tauri::command]
fn save_model_profile(state: tauri::State<AppState>, profile: delivery::catalog::ModelProfile) -> Result<(),String> {
    profile.validate()?;
    let mut cfg = state.config.lock().map_err(|_| "配置锁定失败")?;
    if profile.tool != "external" && profile.provider_id!="@local" && !cfg.providers.iter().any(|p| p.id==profile.provider_id && p.tool==profile.tool){
        return Err("供应商不存在".into());
    }
    let fields = [&profile.provider_id,&profile.model,&profile.display_name,&profile.skills];
    if cfg.providers.iter().any(|p|!p.key.is_empty() && fields.iter().any(|s|s.contains(&p.key))) {return Err("模型资料包含供应商密钥".into());}
    let old = cfg.model_profiles.clone();
    cfg.model_profiles.retain(|p|!p.same_model(&profile));
    cfg.model_profiles.push(profile);
    if let Err(e)=store::save(&state.config_path,&cfg){cfg.model_profiles=old;return Err(e);}
    Ok(())
}

#[tauri::command]
fn list_delivery_runs(state: tauri::State<AppState>) -> Vec<DeliveryRun> {
    delivery::list(&state.data_dir)
}

#[tauri::command]
fn team_design(state: tauri::State<AppState>, workspace_id: String) -> Result<Option<delivery::team::TeamDesign>, String> {
    let cfg = state.config.lock().map_err(|_| "配置锁定失败")?;
    Ok(cfg.team_designs.get(&workspace_id).cloned())
}

#[tauri::command]
fn team_directories(state: tauri::State<AppState>, workspace_id: String) -> Result<Vec<String>, String> {
    let cfg = state.config.lock().map_err(|_| "配置锁定失败")?;
    let ws = cfg.workspaces.iter().find(|w| w.id == workspace_id).ok_or("工作区不存在")?;
    let root = Path::new(&ws.project_path);
    Ok(["frontend","web","client","src","backend","server","api","src-tauri","docs","documentation"]
        .into_iter().filter(|name| root.join(name).is_dir()).map(str::to_string).collect())
}

#[tauri::command]
fn save_team_design(state: tauri::State<AppState>, workspace_id: String, design: delivery::team::TeamDesign) -> Result<(), String> {
    let mut cfg = state.config.lock().map_err(|_| "配置锁定失败")?;
    if !cfg.workspaces.iter().any(|ws| ws.id == workspace_id) { return Err("请选择已注册的工作区".into()); }
    delivery::team::design_secrets(&design,&cfg.providers)?;
    let previous = cfg.team_designs.insert(workspace_id.clone(), design);
    if let Err(e) = store::save(&state.config_path, &cfg) {
        cfg.team_designs.remove(&workspace_id);
        if let Some(old) = previous { cfg.team_designs.insert(workspace_id,old); }
        return Err(e);
    }
    Ok(())
}

#[tauri::command]
async fn team_preflight(state: tauri::State<'_, AppState>, workspace_id: String, design: delivery::team::TeamDesign) -> Result<delivery::team::preflight::Preflight, String> {
    let (workspace, providers) = {
        let cfg = state.config.lock().map_err(|_| "配置锁定失败")?;
        let workspace = cfg.workspaces.iter().find(|w| w.id == workspace_id).cloned().ok_or("工作区不存在")?;
        (workspace, cfg.providers.clone())
    };
    tauri::async_runtime::spawn_blocking(move || delivery::team::preflight::inspect(&workspace, &design, &providers))
        .await.map_err(|_| "工作区检查失败".to_string())?
}

#[tauri::command]
fn publish_team_task(state: tauri::State<AppState>, workspace_id: String, objective: String, design: delivery::team::TeamDesign, interaction: Option<String>) -> Result<DeliveryRun, String> {
    let interaction = match interaction.as_deref() {
        None | Some("automatic") => delivery::Interaction::Automatic,
        Some("decisions") => delivery::Interaction::Decisions,
        Some("guided") => delivery::Interaction::Guided,
        Some(_) => return Err("interaction 仅支持 automatic、decisions 或 guided".into()),
    };
    let cfg = state.config.lock().map_err(|_| "配置锁定失败")?;
    delivery::team::start_with_interaction(&state.dispatcher,&state.data_dir,workspace_id,objective,design,&cfg.workspaces,&cfg.providers,interaction)
}

/// 任务室快照：事件、发送能力与等待节点全部由后端持久化状态生成。
#[tauri::command]
fn task_room(state: tauri::State<AppState>, run_id: String) -> Result<delivery::room::Room, String> {
    delivery::room::snapshot(&state.data_dir, &run_id)
}

#[tauri::command]
fn stop_team_task(state: tauri::State<AppState>, run_id: String) -> Result<delivery::room::Room, String> {
    state.dispatcher.stop_team(&state.data_dir, &run_id)
}

/// 持久化用户消息（clientId 有界幂等去重）并返回任务室快照。
#[tauri::command]
fn send_task_message(state: tauri::State<AppState>, run_id: String, node_id: String, text: String, client_id: String) -> Result<delivery::room::Room, String> {
    delivery::room::send_message(&state.data_dir, &run_id, &node_id, &text, &client_id)
}

/// 明确继续/跳过当前引导门，只唤醒对应工人，并返回任务室快照。
#[tauri::command]
fn continue_task(state: tauri::State<AppState>, run_id: String, node_id: String) -> Result<delivery::room::Room, String> {
    delivery::room::continue_gate(&state.data_dir, &run_id, &node_id)
}

#[tauri::command]
fn start_delivery(
    state: tauri::State<AppState>,
    input: delivery::NewDeliveryRun,
) -> Result<DeliveryRun, String> {
    start_delivery_batch(state, vec![input])?.pop().ok_or_else(|| "未创建交付".into())
}

#[tauri::command]
fn start_delivery_batch(state: tauri::State<AppState>, inputs: Vec<delivery::NewDeliveryRun>) -> Result<Vec<DeliveryRun>, String> {
    let cfg = state.config.lock().map_err(|_| "配置锁定失败")?;
    state.dispatcher.start(&state.data_dir, inputs, &cfg.workspaces, &cfg.providers)
}

#[tauri::command]
fn delete_delivery(state: tauri::State<AppState>, id: String) -> Result<(), String> {
    let result = delivery::delete(&state.data_dir, &id);
    state.log(
        if result.is_ok() { "info" } else { "error" },
        "delivery",
        format!("删除交付运行 {}: {:?}", id, result),
    );
    result
}

#[tauri::command]
fn export_delivery(
    state: tauri::State<AppState>,
    id: String,
    out_dir: String,
) -> Result<String, String> {
    delivery::export(&state.data_dir, &id, &out_dir)
}

/// 返回发布时锁定的团队图，兼容旧交付运行。
#[tauri::command]
fn delivery_graph(
    state: tauri::State<AppState>,
    id: String,
) -> Result<crate::graph::DeliveryGraph, String> {
    let run = delivery::load(&state.data_dir, &id)?;
    if let Some(team)=&run.team { return crate::graph::team_graph(team); }
    Ok(crate::graph::default_graph(
        run.leader,
        run.worker,
        run.reviewer,
        run.verification_command,
    ))
}

// ---- 工作区 ----

#[tauri::command]
fn list_workspaces(state: tauri::State<AppState>) -> Vec<Workspace> {
    state.config.lock().map(|c| c.workspaces.clone()).unwrap_or_default()
}

#[tauri::command]
fn upsert_workspace(
    state: tauri::State<AppState>,
    workspace: Workspace,
) -> Result<Workspace, String> {
    let saved = {
        let mut cfg = state.config.lock().map_err(|_| "配置锁定失败".to_string())?;
        workspaces::upsert(&mut cfg.workspaces, workspace)
    };
    state.save_config()?;
    state.log("info", "workspaces", format!("保存工作区: {}", saved.name));
    Ok(saved)
}

#[tauri::command]
fn delete_workspace(state: tauri::State<AppState>, id: String) -> Result<(), String> {
    {
        let mut cfg = state.config.lock().map_err(|_| "配置锁定失败".to_string())?;
        workspaces::delete(&mut cfg.workspaces, &id);
        cfg.team_designs.remove(&id);
    }
    state.save_config()?;
    state.log("info", "workspaces", format!("删除工作区: {}", id));
    Ok(())
}

#[tauri::command]
async fn materialize_workspace(state: tauri::State<'_, AppState>, id: String) -> Result<(), String> {
    let (ws, provs) = {
        let cfg = state.config.lock().map_err(|_| "配置锁定失败".to_string())?;
        let ws = cfg
            .workspaces
            .iter()
            .find(|w| w.id == id)
            .cloned()
            .ok_or_else(|| "工作区不存在".to_string())?;
        (ws, cfg.providers.clone())
    };
    let ws_for_task = ws.clone();
    let r = tauri::async_runtime::spawn_blocking(move || {
        workspaces::materialize(&ws_for_task, &provs)
    })
    .await
    .map_err(|e| e.to_string())?;
    state.log(
        if r.is_ok() { "info" } else { "error" },
        "workspaces",
        format!("物化工作区 {}", ws.name),
    );
    r
}

#[tauri::command]
async fn launch_workspace(
    state: tauri::State<'_, AppState>,
    id: String,
    tool: String,
) -> Result<(), String> {
    let (ws, provs) = {
        let cfg = state.config.lock().map_err(|_| "配置锁定失败".to_string())?;
        let ws = cfg
            .workspaces
            .iter()
            .find(|w| w.id == id)
            .cloned()
            .ok_or_else(|| "工作区不存在".to_string())?;
        (ws, cfg.providers.clone())
    };
    let ws_for_task = ws.clone();
    let tool_for_task = tool.clone();
    let r = tauri::async_runtime::spawn_blocking(move || {
        workspaces::materialize(&ws_for_task, &provs)?;
        workspaces::launch(&ws_for_task, &tool_for_task)
    })
    .await
    .map_err(|e| e.to_string())?;
    state.log(
        if r.is_ok() { "info" } else { "error" },
        "workspaces",
        format!("启动工作区 {} ({})", ws.name, tool),
    );
    r
}

// ---- 功能9 会话 ----

#[tauri::command]
fn list_conversation_sources() -> Vec<ConversationSourceInfo> {
    conversations::source_infos()
}

#[tauri::command]
fn list_sessions(
    state: tauri::State<AppState>,
    tool: String,
    config_dir: Option<String>,
) -> Result<Vec<SessionInfo>, String> {
    conversations::list_sessions(&tool, config_dir.as_deref(), &state.data_dir)
}

#[tauri::command]
fn export_session(
    state: tauri::State<AppState>,
    tool: String,
    path: String,
    include_thinking: bool,
    out_dir: Option<String>,
) -> Result<String, String> {
    let r = validate_session_path(&path, &state.data_dir, &workspaces_of(&state)).and_then(|_| {
        conversations::export_to_file(
            &state.data_dir,
            &tool,
            &path,
            include_thinking,
            out_dir.as_deref(),
        )
    });
    state.log(
        "info",
        "conversations",
        format!("导出会话 {} (思考={})", path, include_thinking),
    );
    r
}

#[tauri::command]
fn preview_session(
    state: tauri::State<AppState>,
    tool: String,
    path: String,
    include_thinking: bool,
    offset: Option<usize>,
) -> Result<conversations::PreviewChunk, String> {
    validate_session_path(&path, &state.data_dir, &workspaces_of(&state))?;
    conversations::preview_session(&tool, &path, include_thinking, offset.unwrap_or(0))
}

/// 弹原生文件夹选择器,返回所选目录(取消返回 None)。default_dir 作为初始目录。
#[tauri::command]
fn pick_export_dir(app: tauri::AppHandle, default_dir: Option<String>) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let mut builder = app.dialog().file();
    if let Some(d) = default_dir.filter(|s| !s.trim().is_empty()) {
        builder = builder.set_directory(d);
    }
    builder.blocking_pick_folder().map(|p| p.to_string())
}

/// 通用文件夹选择器(工作区项目路径用)。
#[tauri::command]
fn pick_directory(app: tauri::AppHandle, default_dir: Option<String>) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let mut builder = app.dialog().file();
    if let Some(d) = default_dir.filter(|s| !s.trim().is_empty()) {
        builder = builder.set_directory(d);
    }
    builder.blocking_pick_folder().map(|p| p.to_string())
}

/// 模型列表端点:base 已含 /v1 时直接拼 /models,否则补 /v1。
fn models_endpoint(base: &str) -> String {
    let b = base.trim().trim_end_matches('/');
    if b.ends_with("/v1") {
        format!("{}/models", b)
    } else {
        format!("{}/v1/models", b)
    }
}

/// 对话探针端点(模型列表 404 时的兜底认证路径):claude 为 /messages,其余为 /chat/completions。
fn chat_probe_endpoint(base: &str, tool: &str) -> String {
    let b = base.trim().trim_end_matches('/');
    let v1 = if b.ends_with("/v1") {
        b.to_string()
    } else {
        format!("{}/v1", b)
    };
    if tool == "claude" {
        format!("{}/messages", v1)
    } else {
        format!("{}/chat/completions", v1)
    }
}

/// 404 兜底:用 max_tokens=1 的最小对话请求验证 Key 与模型(消耗极低)。
async fn chat_probe(
    client: &reqwest::Client,
    tool: &str,
    base_url: &str,
    key: &str,
    model: &str,
) -> Result<String, String> {
    let url = chat_probe_endpoint(base_url, tool);
    let body = serde_json::json!({
        "model": model,
        "max_tokens": 1,
        "messages": [{"role": "user", "content": "hi"}],
    });
    let req = client
        .post(&url)
        .header("content-type", "application/json")
        .body(body.to_string());
    let req = if tool == "claude" {
        req.header("x-api-key", key)
            .header("anthropic-version", "2023-06-01")
    } else {
        req.bearer_auth(key)
    };
    match req.send().await {
        Ok(resp) => {
            let status = resp.status().as_u16();
            if (200..300).contains(&status) {
                Ok(format!(
                    "认证成功:API Key 有效,模型 {} 可用(经对话探针验证)。",
                    model
                ))
            } else if status == 401 || status == 403 {
                Err(format!(
                    "认证失败(HTTP {}):API Key 无效、过期或权限不足。",
                    status
                ))
            } else if status == 404 {
                Ok(format!(
                    "网关可达,但模型 {} 不存在或未开通(HTTP 404),请检查模型名。",
                    model
                ))
            } else {
                Ok(format!(
                    "网关可达,对话探针返回 HTTP {};请检查网关与模型配置。",
                    status
                ))
            }
        }
        Err(e) => Err(format!("对话探针请求失败: {}", e)),
    }
}

/// 测试供应商连接:提供 API Key 时调用模型列表端点做真实认证(并核对指定模型是否在列表中);
/// 模型列表 404 且填写了模型时,退化为最小对话请求探针;未提供 Key 时只做纯网络连通性检查并明确说明。
/// 返回人类可读的诊断结论。
#[tauri::command]
async fn test_provider(
    tool: String,
    base_url: String,
    key: String,
    model: Option<String>,
) -> Result<String, String> {
    let url = base_url.trim().trim_end_matches('/').to_string();
    if url.is_empty() {
        return Err("Base URL 为空".to_string());
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;

    let key = key.trim().to_string();
    let models_ep = models_endpoint(&url);

    let result = if key.is_empty() {
        client.get(&url).send().await
    } else {
        let req = client.get(&models_ep);
        let req = match tool.as_str() {
            "claude" => req
                .header("x-api-key", &key)
                .header("anthropic-version", "2023-06-01"),
            _ => req.bearer_auth(&key),
        };
        req.send().await
    };

    match result {
        Ok(resp) => {
            let status = resp.status().as_u16();
            if key.is_empty() {
                Ok(format!(
                    "网络可达(HTTP {})。未提供 API Key,仅测试了连通性,未做认证。",
                    status
                ))
            } else if status == 401 || status == 403 {
                Err(format!(
                    "认证失败(HTTP {}):API Key 无效、过期或权限不足。",
                    status
                ))
            } else if !(200..300).contains(&status) {
                if status == 404 {
                    // 网关不支持模型列表:填写了模型则用最小对话请求做认证探针。
                    let want = model
                        .map(|m| m.trim().to_string())
                        .filter(|m| !m.is_empty());
                    match want {
                        Some(m) => chat_probe(&client, &tool, &url, &key, &m).await,
                        None => Ok("网关可达,但模型列表端点不存在(HTTP 404);请填写模型后重试,可用对话请求验证 Key。"
                            .to_string()),
                    }
                } else {
                    Ok(format!(
                        "网关可达,但返回 HTTP {};请检查网关配置。",
                        status
                    ))
                }
            } else {
                // 2xx:Key 有效;若指定了模型,尝试在模型列表中核对。
                let want = model
                    .map(|m| m.trim().to_string())
                    .filter(|m| !m.is_empty());
                match (
                    want,
                    resp.text()
                        .await
                        .ok()
                        .and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok()),
                ) {
                    (Some(w), Some(v)) => {
                        let found = v
                            .get("data")
                            .and_then(|d| d.as_array())
                            .map(|arr| {
                                arr.iter().any(|m| {
                                    m.get("id").and_then(|i| i.as_str()) == Some(w.as_str())
                                })
                            })
                            .unwrap_or(false);
                        if found {
                            Ok(format!("认证成功:API Key 有效,模型 {} 可用。", w))
                        } else {
                            Ok(format!(
                                "认证成功:API Key 有效;但模型列表中未找到 {},请检查模型名。",
                                w
                            ))
                        }
                    }
                    _ => Ok("认证成功:API Key 有效。".to_string()),
                }
            }
        }
        Err(e) => {
            let s = e.to_string();
            let hint = if s.contains("certificate") || s.contains("tls") || s.contains("ssl") {
                "TLS/证书验证失败:网关证书无效,或 DNS 被解析到证书不匹配的节点(常见于代理/加速工具)。建议检查代理或更换供应商节点。"
            } else if s.contains("dns") || s.contains("resolve") || s.contains("lookup") {
                "DNS 解析失败:无法解析该域名。检查网络或域名是否正确。"
            } else if s.contains("timed out") || s.contains("timeout") {
                "连接超时:网关无响应。检查网络或更换节点。"
            } else if s.contains("connect") {
                "无法建立连接:网关不可达。检查网络/防火墙/代理。"
            } else {
                "连接失败。"
            };
            Err(format!("{} (原始错误: {})", hint, s))
        }
    }
}

#[tauri::command]
fn delete_session(state: tauri::State<AppState>, path: String) -> Result<(), String> {
    let r = validate_session_path(&path, &state.data_dir, &workspaces_of(&state))
        .and_then(|_| conversations::delete_session(&state.data_dir, &path));
    state.log("info", "conversations", format!("删除会话 {}", path));
    r
}

/// 导入 ChatGPT 官方数据导出(conversations.json)为 Markdown 会话,返回导入条数。
#[tauri::command]
fn import_chatgpt(state: tauri::State<AppState>, path: String) -> Result<usize, String> {
    let r = conversations::import_chatgpt(&state.data_dir, &path);
    state.log(
        if r.is_ok() { "info" } else { "error" },
        "conversations",
        format!("导入 ChatGPT 会话 {} -> {:?}", path, r),
    );
    r
}

/// 通用文件选择器(filters 为扩展名列表,如 ["json"];取消返回 None)。
#[tauri::command]
fn pick_file(app: tauri::AppHandle, filters: Option<Vec<String>>) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let mut builder = app.dialog().file();
    if let Some(exts) = filters.filter(|f| !f.is_empty()) {
        let name = format!("*.{}", exts.join(", *."));
        let ext_refs: Vec<&str> = exts.iter().map(|s| s.as_str()).collect();
        builder = builder.add_filter(name, &ext_refs);
    }
    builder.blocking_pick_file().map(|p| p.to_string())
}

/// 路径拼接(前端不再手拼路径分隔符)。
#[tauri::command]
fn join_path(parts: Vec<String>) -> String {
    let mut p = PathBuf::new();
    for part in parts {
        p.push(part);
    }
    p.to_string_lossy().to_string()
}

// ---- 功能10 快照 / 还原 ----

#[tauri::command]
fn list_all_snapshots(state: tauri::State<AppState>) -> Vec<snapshots::SnapshotManifest> {
    snapshots::list_all(&state.data_dir)
        .into_iter()
        .filter(|s| s.scope.starts_with("provider:") || s.scope == "conversation")
        .collect()
}

#[tauri::command]
fn restore_snapshot(
    state: tauri::State<AppState>,
    scope: String,
    id: String,
) -> Result<(), String> {
    // 与 list_all_snapshots 的过滤一致:只允许还原供应商与会话快照,拒绝任意 scope。
    if !matches!(
        scope.as_str(),
        "provider:claude" | "provider:codex" | "provider:kimi" | "conversation"
    ) {
        return Err("该快照范围不支持还原".into());
    }
    let r = snapshots::restore(&state.data_dir, &scope, &id);
    state.log(
        if r.is_ok() { "info" } else { "error" },
        "snapshots",
        format!("还原快照 {} ({})", id, scope),
    );
    r
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // 数据根支持 AUTOFLOWS_DATA_DIR 临时 profile 隔离(见 paths::app_data_dir);
            // 覆盖值非法或创建失败时在此 fail closed,不会打开真实用户 profile。
            let data_dir = paths::app_data_dir()?;
            delivery::recover_interrupted(&data_dir);

            let log_file = data_dir.join("logs").join("app.log");
            if let Some(p) = log_file.parent() {
                let _ = std::fs::create_dir_all(p);
            }
            let mut log_buffer = logs::LogBuffer::new(log_file);
            log_buffer.push("info", "app", "应用启动");

            let config_path = data_dir.join("config.json");
            let (config, config_warn) = store::load(&config_path);
            if let Some(w) = config_warn {
                log_buffer.push("warn", "store", w);
            }

            app.manage(AppState {
                dispatcher: delivery::Dispatcher::default(),
                data_dir,
                config_path,
                config: Mutex::new(config),
                logs: Mutex::new(log_buffer),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            read_logs,
            detect_environment,
            install_tool,
            uninstall_tool,
            update_tool,
            list_providers,
            upsert_provider,
            delete_provider,
            switch_provider,
            import_current_provider,
            list_delivery_runs,
            team_design,
            model_catalog,
            list_model_profiles,
            save_model_profile,
            team_directories,
            save_team_design,
            team_preflight,
            publish_team_task,
            task_room,
            send_task_message,
            continue_task,
            stop_team_task,
            start_delivery,
            start_delivery_batch,
            delete_delivery,
            export_delivery,
            delivery_graph,
            list_workspaces,
            upsert_workspace,
            delete_workspace,
            materialize_workspace,
            launch_workspace,
            list_conversation_sources,
            list_sessions,
            export_session,
            preview_session,
            delete_session,
            import_chatgpt,
            pick_export_dir,
            pick_directory,
            pick_file,
            join_path,
            test_provider,
            list_all_snapshots,
            restore_snapshot
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("adc-lib-{}-{}", tag, uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn ws_scope_must_stay_under_registered_aiconsole() {
        let root = temp_root("ws");
        let proj = root.join("proj");
        let home = proj.join(".aiconsole").join("claude-home");
        std::fs::create_dir_all(&home).unwrap();
        let ws = Workspace {
            project_path: proj.to_string_lossy().to_string(),
            ..Default::default()
        };

        // global / codex-global / kimi-global 直接放行
        assert!(validate_ws_scope("global", &[]).is_ok());
        assert!(validate_ws_scope("codex-global", &[]).is_ok());
        assert!(validate_ws_scope("kimi-global", &[]).is_ok());
        // 已注册工作区的 .aiconsole 之下放行
        let scope = format!("ws:{}", home.to_string_lossy());
        assert!(validate_ws_scope(&scope, std::slice::from_ref(&ws)).is_ok());
        // 越界目录拒绝
        let outside = root.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        let scope = format!("ws:{}", outside.to_string_lossy());
        assert!(validate_ws_scope(&scope, std::slice::from_ref(&ws)).is_err());
        // 未注册工作区的 .aiconsole 同样拒绝
        let other = root.join("other").join(".aiconsole").join("claude-home");
        std::fs::create_dir_all(&other).unwrap();
        let scope = format!("ws:{}", other.to_string_lossy());
        assert!(validate_ws_scope(&scope, &[ws]).is_err());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn session_path_must_stay_in_whitelist() {
        let root = temp_root("sess");
        let proj = root.join("proj");
        let sess_dir = proj.join(".aiconsole").join("claude-home").join("projects");
        std::fs::create_dir_all(&sess_dir).unwrap();
        let inside = sess_dir.join("s.jsonl");
        std::fs::write(&inside, "{}\n").unwrap();
        let outside = root.join("evil.jsonl");
        std::fs::write(&outside, "{}\n").unwrap();
        let data_dir = root.join("data");
        let imports = data_dir.join("imports");
        std::fs::create_dir_all(&imports).unwrap();
        let imported = imports.join("i.jsonl");
        std::fs::write(&imported, "{}\n").unwrap();
        let ws = Workspace {
            project_path: proj.to_string_lossy().to_string(),
            ..Default::default()
        };

        // 工作区 .aiconsole 与 <data_dir>/imports 内放行
        assert!(validate_session_path(&inside.to_string_lossy(), &data_dir, std::slice::from_ref(&ws)).is_ok());
        assert!(validate_session_path(&imported.to_string_lossy(), &data_dir, std::slice::from_ref(&ws)).is_ok());
        // 白名单之外拒绝
        assert!(validate_session_path(&outside.to_string_lossy(), &data_dir, &[ws]).is_err());
        // 不存在的文件报错
        let missing = root.join("nope.jsonl");
        assert!(validate_session_path(&missing.to_string_lossy(), &data_dir, &[]).is_err());
        std::fs::remove_dir_all(&root).ok();
    }
}

#[cfg(test)]
mod provider_endpoint_tests {
    use super::{chat_probe_endpoint, models_endpoint};

    #[test]
    fn models_endpoint_appends_v1_when_missing() {
        assert_eq!(
            models_endpoint("https://api.anthropic.com"),
            "https://api.anthropic.com/v1/models"
        );
        assert_eq!(
            models_endpoint("https://api.openai.com/v1"),
            "https://api.openai.com/v1/models"
        );
        // 尾斜杠与首尾空白都被规整
        assert_eq!(
            models_endpoint(" https://api.openai.com/v1/ "),
            "https://api.openai.com/v1/models"
        );
    }

    #[test]
    fn chat_probe_endpoint_routes_by_tool() {
        assert_eq!(
            chat_probe_endpoint("https://api.anthropic.com", "claude"),
            "https://api.anthropic.com/v1/messages"
        );
        assert_eq!(
            chat_probe_endpoint("https://api.openai.com/v1", "codex"),
            "https://api.openai.com/v1/chat/completions"
        );
        assert_eq!(
            chat_probe_endpoint("https://api.kimi.com/coding/v1", "kimi"),
            "https://api.kimi.com/coding/v1/chat/completions"
        );
        // 已含 /v1 时不重复拼
        assert_eq!(
            chat_probe_endpoint("https://x.dev/v1", "claude"),
            "https://x.dev/v1/messages"
        );
    }
}

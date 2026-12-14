//! 团队任务室：有界 sidecar 事件、用户消息排队/消费、引导门与运行中续问支持。
//!
//! 所有快照由 Rust 依据持久化状态与运行时门状态生成；前端不推断交付状态。
//! sidecar 写入全部在每运行一把锁内完成，并使用 util::write_json 原子落盘。
//! 只持久化协议允许的结构化字段与公开工具名/消息；配置密钥写入前脱敏。
//!
//! 容量上界：事件数 <= 500，单条活动/输出文本 <= 600 字符，用户消息 <= 2000 字符，
//! 文本总字符 <= 300_000（约 <= 0.9 MB UTF-8）。超限时优先裁剪最旧的活动/输出事件，
//! 用户消息与决定不被静默丢弃；无法腾出空间时发送方收到明确错误。

use super::*;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Instant;

#[cfg(test)]
mod tests;

/// 引导模式空闲等待上限（秒）。处于允许边界 120–900 内；等待期间不启动供应商进程。
pub const GUIDED_IDLE_TIMEOUT_SECS: u64 = 300;
const MAX_EVENTS: usize = 500;
const MAX_TEXT_CHARS: usize = 300_000;
const MAX_EVENT_TEXT: usize = 600;
pub const MAX_MESSAGE_CHARS: usize = 2_000;
const MAX_CLIENT_IDS: usize = 256;
const MAX_STREAM_EVENTS_PER_CALL: usize = 80;
const MAX_QUEUED_PER_CONSUME: usize = 10;
const MAX_QUEUED_CHARS: usize = 4_000;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RoomEventKind {
    Activity,
    Output,
    User,
    Decision,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RoomDelivery {
    Queued,
    Included,
    Unused,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomEvent {
    pub seq: u64,
    pub node_id: Option<String>,
    pub kind: RoomEventKind,
    pub text: String,
    pub at: String,
    pub delivery: Option<RoomDelivery>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WaitingGate {
    node_id: String,
    remaining_secs: u64,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Room {
    pub events: Vec<RoomEvent>,
    pub can_send: bool,
    pub stopping: bool,
    pub waiting_node: Option<String>,
    pub gates: Vec<WaitingGate>,
    pub assignments: HashMap<String, team::Assignment>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateResolution {
    Continue,
    Answered,
    Timeout,
}

#[derive(Clone)]
enum Gate {
    Waiting { deadline: Instant },
    Resolved(GateResolution),
}

#[derive(Default, Clone)]
struct RoomState {
    events: Vec<RoomEvent>,
    next_seq: u64,
    client_ids: VecDeque<String>,
    gates: HashMap<String, Gate>,
    gate_order: Vec<String>,
    text_chars: usize,
    active: bool,
    stopping: bool,
}

pub struct RoomHandle {
    state: Mutex<RoomState>,
    cv: Condvar,
    secrets: Vec<String>,
    data_dir: PathBuf,
    run_id: String,
}

fn registry() -> &'static Mutex<HashMap<String, Arc<RoomHandle>>> {
    static REGISTRY: OnceLock<Mutex<HashMap<String, Arc<RoomHandle>>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn sidecar_path(data_dir: &Path, run_id: &str) -> PathBuf {
    run_dir(data_dir, run_id).join("room.json")
}

fn lock(handle: &RoomHandle) -> std::sync::MutexGuard<'_, RoomState> {
    handle.state.lock().unwrap_or_else(|e| e.into_inner())
}

fn redact(secrets: &[String], mut text: String) -> String {
    for secret in secrets {
        if !secret.is_empty() && text.contains(secret.as_str()) {
            text = text.replace(secret.as_str(), "[REDACTED]");
        }
    }
    text
}

fn persist(handle: &RoomHandle, state: &RoomState) -> Result<(), String> {
    let value = serde_json::json!({
        "events": state.events,
        "next_seq": state.next_seq,
        "client_ids": state.client_ids,
    });
    util::write_json(&sidecar_path(&handle.data_dir, &handle.run_id), &value)
}

fn load_sidecar(data_dir: &Path, run_id: &str) -> Option<(Vec<RoomEvent>, u64, VecDeque<String>)> {
    let path = sidecar_path(data_dir, run_id);
    if !path.is_file() {
        return None;
    }
    let value = util::read_json(&path).ok()?;
    let events: Vec<RoomEvent> = serde_json::from_value(value.get("events")?.clone()).ok()?;
    let next_seq = value.get("next_seq").and_then(Value::as_u64).unwrap_or(
        events.last().map(|e| e.seq.saturating_add(1)).unwrap_or(0),
    );
    let client_ids = value
        .get("client_ids")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<VecDeque<_>>()
        })
        .unwrap_or_default();
    Some((events, next_seq, client_ids))
}

/// 发布团队任务时注册运行时句柄；执行器与 IPC 共享同一把锁，避免 sidecar 并发写。
pub fn register(data_dir: &Path, run_id: &str, secrets: Vec<String>) -> Arc<RoomHandle> {
    let (events, next_seq, client_ids) =
        load_sidecar(data_dir, run_id).unwrap_or_default();
    let text_chars = events.iter().map(|e| e.text.chars().count()).sum();
    let handle = Arc::new(RoomHandle {
        state: Mutex::new(RoomState {
            events,
            next_seq,
            client_ids,
            gates: HashMap::new(),
            gate_order: Vec::new(),
            text_chars,
            active: true,
            stopping: false,
        }),
        cv: Condvar::new(),
        secrets,
        data_dir: data_dir.to_owned(),
        run_id: run_id.to_owned(),
    });
    registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(run_id.to_owned(), handle.clone());
    handle
}

pub fn unregister(run_id: &str) {
    registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(run_id);
}

pub fn handle(run_id: &str) -> Option<Arc<RoomHandle>> {
    registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(run_id)
        .cloned()
}

/// 追加一条真实事件。活动/输出在容量满时丢弃；用户/决定优先裁剪最旧活动/输出。
/// 返回 false 表示无法容纳（调用方对 user 消息应报错）。
fn append(
    handle: &RoomHandle,
    state: &mut RoomState,
    node_id: Option<&str>,
    kind: RoomEventKind,
    text: &str,
    delivery: Option<RoomDelivery>,
) -> bool {
    let limit = if kind == RoomEventKind::User {
        MAX_MESSAGE_CHARS
    } else {
        MAX_EVENT_TEXT
    };
    // 先脱敏再截断：避免配置密钥跨越截断边界时残留前缀泄露。
    let text = truncate_chars(&redact(&handle.secrets, text.to_string()), limit);
    let chars = text.chars().count();
    // 容量控制：先按事件数，再按总字符数裁剪最旧的活动/输出事件。
    // 无可裁剪事件时拒绝追加（user 消息由调用方转为明确错误）。
    while state.events.len() >= MAX_EVENTS || state.text_chars + chars > MAX_TEXT_CHARS {
        let victim = state
            .events
            .iter()
            .position(|e| matches!(e.kind, RoomEventKind::Activity | RoomEventKind::Output));
        match victim {
            Some(i) => {
                let removed = state.events.remove(i);
                state.text_chars = state.text_chars.saturating_sub(removed.text.chars().count());
            }
            None => return false,
        }
    }
    let seq = state.next_seq;
    state.next_seq = state.next_seq.saturating_add(1);
    state.text_chars += chars;
    state.events.push(RoomEvent {
        seq,
        node_id: node_id.map(str::to_owned),
        kind,
        text,
        at: now(),
        delivery,
    });
    true
}

fn record(
    handle: &Option<Arc<RoomHandle>>,
    node_id: Option<&str>,
    kind: RoomEventKind,
    text: &str,
    delivery: Option<RoomDelivery>,
) {
    if let Some(h) = handle {
        let mut state = lock(h);
        if append(h, &mut state, node_id, kind, text, delivery) {
            let _ = persist(h, &state);
        }
    }
}

pub fn activity(handle: &Option<Arc<RoomHandle>>, node_id: Option<&str>, text: &str) {
    record(handle, node_id, RoomEventKind::Activity, text, None);
}

pub fn output(handle: &Option<Arc<RoomHandle>>, node_id: &str, text: &str) {
    record(handle, Some(node_id), RoomEventKind::Output, text, None);
}

/// 读取某节点已排队未消费的用户消息（不改变状态）。返回文本块与事件序号。
pub fn take_queued(handle: &Option<Arc<RoomHandle>>, node_id: &str) -> (String, Vec<u64>) {
    let Some(h) = handle else {
        return (String::new(), Vec::new());
    };
    let state = lock(h);
    let mut texts = Vec::new();
    let mut seqs = Vec::new();
    let mut chars = 0usize;
    for e in &state.events {
        if e.kind == RoomEventKind::User
            && e.delivery == Some(RoomDelivery::Queued)
            && e.node_id.as_deref() == Some(node_id)
        {
            if seqs.len() >= MAX_QUEUED_PER_CONSUME || chars + e.text.chars().count() > MAX_QUEUED_CHARS {
                break;
            }
            chars += e.text.chars().count();
            texts.push(e.text.clone());
            seqs.push(e.seq);
        }
    }
    (texts.join("\n"), seqs)
}

/// 只有文本实际进入 Prompt 且进程真正启动后才标记 included。
pub fn mark_included(handle: &Option<Arc<RoomHandle>>, seqs: &[u64]) {
    if seqs.is_empty() {
        return;
    }
    if let Some(h) = handle {
        let mut state = lock(h);
        for e in &mut state.events {
            if seqs.contains(&e.seq) && e.delivery == Some(RoomDelivery::Queued) {
                e.delivery = Some(RoomDelivery::Included);
            }
        }
        let _ = persist(h, &state);
    }
}

/// 进程是否真正启动（spawn 失败/配置失败时 exit_code 为 None 且未超时）。
pub fn process_ran(stage: &StageEvidence) -> bool {
    stage.exit_code.is_some() || stage.timed_out
}

// ---- 引导门 ----

/// 为当前波次的每个就绪工人独立开门；每个决定只唤醒对应工人。
pub fn open_gates(handle: &Option<Arc<RoomHandle>>, node_ids: &[String]) {
    let Some(h) = handle else { return };
    let mut state = lock(h);
    if state.stopping { return; }
    let deadline = Instant::now() + Duration::from_secs(GUIDED_IDLE_TIMEOUT_SECS);
    for id in node_ids {
        state.gates.insert(id.clone(), Gate::Waiting { deadline });
        if !state.gate_order.contains(id) {
            state.gate_order.push(id.clone());
        }
        append(
            h,
            &mut state,
            Some(id),
            RoomEventKind::Activity,
            &format!("等待人工确认后再首次调用（空闲上限 {GUIDED_IDLE_TIMEOUT_SECS} 秒，等待期间不调用供应商）"),
            None,
        );
    }
    let _ = persist(h, &state);
    h.cv.notify_all();
}

fn resolve(
    handle: &RoomHandle,
    node_id: &str,
    resolution: GateResolution,
    decision_text: &str,
) -> Result<(), String> {
    let mut state = lock(handle);
    if !matches!(state.gates.get(node_id), Some(Gate::Waiting { .. })) {
        return Err("该节点当前没有等待中的确认门".into());
    }
    // 先在副本上设门并落盘；持久化失败则原状态不变，不唤醒门、不伪造成功。
    let mut next = state.clone();
    next.gates
        .insert(node_id.to_owned(), Gate::Resolved(resolution));
    append(
        handle,
        &mut next,
        Some(node_id),
        RoomEventKind::Decision,
        decision_text,
        None,
    );
    persist(handle, &next)?;
    *state = next;
    handle.cv.notify_all();
    Ok(())
}

/// 执行器阻塞等待某个门：人工继续/回复唤醒，或空闲超时自动继续。
/// 等待期间不启动任何供应商进程，不产生模型费用。
pub fn wait_gate(handle: &Option<Arc<RoomHandle>>, node_id: &str) -> GateResolution {
    let Some(h) = handle else {
        return GateResolution::Continue;
    };
    let mut state = lock(h);
    loop {
        enum Step {
            Resolved(GateResolution),
            Wait(Instant),
            Gone,
        }
        let step = match state.gates.get(node_id) {
            Some(Gate::Resolved(r)) => Step::Resolved(*r),
            Some(Gate::Waiting { deadline }) => Step::Wait(*deadline),
            None => Step::Gone,
        };
        match step {
            Step::Resolved(r) => {
                state.gates.remove(node_id);
                state.gate_order.retain(|id| id != node_id);
                return r;
            }
            Step::Wait(deadline) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    state
                        .gates
                        .insert(node_id.to_owned(), Gate::Resolved(GateResolution::Timeout));
                    append(
                        h,
                        &mut state,
                        Some(node_id),
                        RoomEventKind::Decision,
                        &format!("空闲等待超时（{GUIDED_IDLE_TIMEOUT_SECS} 秒），自动继续执行"),
                        None,
                    );
                    let _ = persist(h, &state);
                    h.cv.notify_all();
                } else {
                    state = h
                        .cv
                        .wait_timeout(state, remaining)
                        .unwrap_or_else(|e| e.into_inner())
                        .0;
                }
            }
            Step::Gone => return GateResolution::Continue,
        }
    }
}

pub fn clear_gates(handle: &Option<Arc<RoomHandle>>, node_ids: &[String]) {
    let Some(h) = handle else { return };
    let mut state = lock(h);
    for id in node_ids {
        state.gates.remove(id);
        state.gate_order.retain(|g| g != id);
    }
}

/// A cooperative stop never kills an in-flight CLI or releases its workspace early.
pub(super) fn request_stop(run_id: &str) -> Result<(), String> {
    let h = handle(run_id).ok_or("任务没有活跃执行器")?;
    let mut state = lock(&h);
    if !state.active { return Err("任务已结束".into()); }
    if state.stopping { return Ok(()); }
    let mut next = state.clone();
    next.stopping = true;
    next.gates.clear();
    next.gate_order.clear();
    // Even a full event buffer must not prevent a stop.
    append(&h, &mut next, None, RoomEventKind::Decision,
        "已请求停止：不再派发新的阶段，等待已启动的工作结束", None);
    persist(&h, &next)?;
    *state = next;
    h.cv.notify_all();
    Ok(())
}

pub(super) fn stopping(run_id: &str) -> bool {
    handle(run_id).is_some_and(|h| lock(&h).stopping)
}

// Preserve waiting_node for older clients; show all gates to new ones in scheduling order.
fn snapshot_of(state: &RoomState, run: &DeliveryRun) -> Room {
    let can_send = state.active && !state.stopping && !run.status.is_terminal();
    let now = Instant::now();
    let gates: Vec<_> = state.gate_order.iter().filter_map(|id| {
        match state.gates.get(id) {
            Some(Gate::Waiting { deadline }) if can_send => Some(WaitingGate {
                node_id: id.clone(),
                remaining_secs: deadline.saturating_duration_since(now).as_secs(),
            }),
            _ => None,
        }
    }).collect();
    Room {
        events: state.events.clone(),
        can_send,
        stopping: state.stopping && !run.status.is_terminal(),
        waiting_node: gates.first().map(|gate| gate.node_id.clone()),
        gates,
        assignments: assignments(run),
    }
}

fn assignments(run: &DeliveryRun) -> HashMap<String, team::Assignment> {
    match (&run.plan, &run.team) {
        (Some(plan), Some(design)) if plan.success =>
            team::parse_plan(&plan.final_text, design).unwrap_or_default(),
        _ => HashMap::new(),
    }
}

/// 读取任务室快照。旧历史无 sidecar 时返回空、只读；无运行时句柄 likewise 只读。
pub fn snapshot(data_dir: &Path, run_id: &str) -> Result<Room, String> {
    let run = load(data_dir, run_id)?;
    if run.team.is_none() {
        return Ok(Room::default());
    }
    let mut room = if let Some(h) = handle(run_id) {
        snapshot_of(&lock(&h), &run)
    } else {
        let events = load_sidecar(data_dir, run_id).map(|(e, _, _)| e).unwrap_or_default();
        Room { events, assignments: assignments(&run), ..Room::default() }
    };
    // A terminal run.json can become visible before finish_run flushes room.json.
    // The final read must not leave the UI waiting for a call that cannot happen.
    if run.status.is_terminal() {
        mark_unused(&mut room.events);
    }
    Ok(room)
}

pub fn send_message(
    data_dir: &Path,
    run_id: &str,
    node_id: &str,
    text: &str,
    client_id: &str,
) -> Result<Room, String> {
    let run = load(data_dir, run_id)?;
    let design = run.team.as_ref().ok_or("该运行不是团队任务，没有任务室")?;
    if run.status.is_terminal() {
        return Err("运行已结束，任务室只读".into());
    }
    if !design.nodes.iter().any(|n| n.id == node_id) {
        return Err("节点不存在".into());
    }
    let text = text.trim();
    if text.is_empty() {
        return Err("消息不能为空".into());
    }
    if text.chars().count() > MAX_MESSAGE_CHARS {
        return Err(format!("消息不能超过 {MAX_MESSAGE_CHARS} 字"));
    }
    if client_id.is_empty() || client_id.len() > 128 {
        return Err("clientId 无效".into());
    }
    let Some(h) = handle(run_id) else {
        return Err("任务室不可用：运行没有活跃执行器".into());
    };
    {
        let mut state = lock(&h);
        if !state.active || state.stopping {
            return Err("运行已结束，任务室只读".into());
        }
        // 有界幂等去重：同一 clientId 不重复追加。
        if state.client_ids.iter().any(|c| c == client_id) {
            return Ok(snapshot_of(&state, &run));
        }
        // 先在副本上入队/去重/设门并落盘；持久化失败则原状态不变，
        // 不唤醒门、不留下 queued/dedup 变更，向调用方如实报错。
        let mut next = state.clone();
        if !append(
            &h,
            &mut next,
            Some(node_id),
            RoomEventKind::User,
            text,
            Some(RoomDelivery::Queued),
        ) {
            return Err("任务室事件已达容量上限".into());
        }
        next.client_ids.push_back(client_id.to_owned());
        while next.client_ids.len() > MAX_CLIENT_IDS {
            next.client_ids.pop_front();
        }
        // 对正在等待的工人回复：消息入队并唤醒该工人（消费发生在实际 Prompt）。
        let wake = matches!(next.gates.get(node_id), Some(Gate::Waiting { .. }));
        if wake {
            next.gates
                .insert(node_id.to_owned(), Gate::Resolved(GateResolution::Answered));
            append(
                &h,
                &mut next,
                Some(node_id),
                RoomEventKind::Decision,
                "收到回复，继续执行该工人",
                None,
            );
        }
        persist(&h, &next)?;
        *state = next;
        if wake {
            h.cv.notify_all();
        }
    }
    let snapshot = snapshot_of(&lock(&h), &run);
    Ok(snapshot)
}

pub fn continue_gate(data_dir: &Path, run_id: &str, node_id: &str) -> Result<Room, String> {
    let run = load(data_dir, run_id)?;
    if run.team.is_none() {
        return Err("该运行不是团队任务，没有任务室".into());
    }
    if run.status.is_terminal() {
        return Err("运行已结束，任务室只读".into());
    }
    let Some(h) = handle(run_id) else {
        return Err("任务室不可用：运行没有活跃执行器".into());
    };
    resolve(&h, node_id, GateResolution::Continue, "人工继续/跳过当前确认门")?;
    let snapshot = snapshot_of(&lock(&h), &run);
    Ok(snapshot)
}

// ---- 终态清理 ----

fn mark_unused(events: &mut [RoomEvent]) -> bool {
    let mut changed = false;
    for event in events {
        if event.delivery == Some(RoomDelivery::Queued) {
            event.delivery = Some(RoomDelivery::Unused);
            changed = true;
        }
    }
    changed
}

/// 运行终止：未消费消息标为 unused，记录真实终态事件，释放运行时句柄。
/// 无 sidecar 的旧历史不补造事件。
pub fn finish_run(data_dir: &Path, run_id: &str, status: DeliveryStatus) {
    let removed = registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(run_id);
    if let Some(h) = removed {
        let mut state = lock(&h);
        state.active = false;
        state.gates.clear();
        state.gate_order.clear();
        mark_unused(&mut state.events);
        append(
            &h,
            &mut state,
            None,
            RoomEventKind::Activity,
            &format!("运行结束：{}", super::status_label(status)),
            None,
        );
        let _ = persist(&h, &state);
        return;
    }
    // 重启恢复等场景：没有运行时句柄，直接在磁盘 sidecar 上同步收尾。
    let Some((mut events, mut next_seq, client_ids)) = load_sidecar(data_dir, run_id) else {
        return;
    };
    if mark_unused(&mut events) {
        events.push(RoomEvent {
            seq: next_seq,
            node_id: None,
            kind: RoomEventKind::Activity,
            text: format!("运行结束：{}", super::status_label(status)),
            at: now(),
            delivery: None,
        });
        next_seq = next_seq.saturating_add(1);
        let value = serde_json::json!({
            "events": events,
            "next_seq": next_seq,
            "client_ids": client_ids,
        });
        let _ = util::write_json(&sidecar_path(data_dir, run_id), &value);
    }
}

// ---- Claude 流式活动事件与原生会话支持 ----

/// 只允许公开工具名与助手公开文本进入 sidecar；thinking/工具结果等一律不落盘。
pub fn stream_observer(
    handle: Option<Arc<RoomHandle>>,
    node_id: String,
) -> Option<super::StreamObserver> {
    let h = handle?;
    let budget = Arc::new(AtomicUsize::new(MAX_STREAM_EVENTS_PER_CALL));
    Some(Arc::new(move |line: &str| {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            return;
        };
        if value.get("type").and_then(Value::as_str) != Some("assistant") {
            return;
        }
        let Some(content) = value
            .get("message")
            .and_then(|m| m.get("content"))
            .and_then(Value::as_array)
        else {
            return;
        };
        for block in content {
            if budget.load(Ordering::Relaxed) == 0 {
                return;
            }
            let emitted = match block.get("type").and_then(Value::as_str) {
                Some("tool_use") => {
                    let name = block
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown");
                    let name: String = name
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
                        .take(80)
                        .collect();
                    let mut state = lock(&h);
                    let ok = append(
                        &h,
                        &mut state,
                        Some(&node_id),
                        RoomEventKind::Activity,
                        &format!("工具调用：{name}"),
                        None,
                    );
                    if ok {
                        let _ = persist(&h, &state);
                    }
                    ok
                }
                Some("text") => {
                    let Some(text) = block.get("text").and_then(Value::as_str) else {
                        continue;
                    };
                    if text.trim().is_empty() {
                        continue;
                    }
                    let mut state = lock(&h);
                    let ok = append(
                        &h,
                        &mut state,
                        Some(&node_id),
                        RoomEventKind::Output,
                        text,
                        None,
                    );
                    if ok {
                        let _ = persist(&h, &state);
                    }
                    ok
                }
                // 允许列表之外（thinking、tool_result 等）不持久化。
                _ => false,
            };
            if emitted {
                budget.fetch_sub(1, Ordering::Relaxed);
            }
        }
    }))
}

/// 本机 Claude CLI 是否支持 --session-id 与 --resume（只读 --help，不调用模型）。
pub fn claude_native_session() -> bool {
    static SUPPORT: OnceLock<bool> = OnceLock::new();
    *SUPPORT.get_or_init(|| {
        let command = super::cli_command("claude", &["--help".into()]);
        let (out, _, _) = super::capture_process(command, 20, None);
        out.success && out.stdout.contains("--session-id") && out.stdout.contains("--resume")
    })
}

//! 任务室跨层契约回归（docs/architecture.md §2.1 / docs/task-room-architecture.md）。
//! 由 room.rs 中唯一一行 `#[cfg(test)] mod tests;` 接线。
//! 全部为零成本确定性测试：真实持久化 + 真实锁/门逻辑，不启动任何供应商进程。
//! 真实桌面 IPC / 回环 CLI 行为由 `src-tauri/tests/desktop_smoke.py` 覆盖。
use super::*;
use crate::delivery::tests::test_run;
use serde_json::{json, Value};
use std::thread;

fn wire<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap()
}

fn team_design() -> team::TeamDesign {
    let node = |id: &str, role: team::Role| team::TeamNode {
        id: id.into(),
        name: id.into(),
        role,
        directory: String::new(),
        x: 0.,
        y: 0.,
        external: None,
        agent: AgentSpec {
            tool: "claude".into(),
            provider_id: "claude-provider".into(),
            model: Some("fixture-model".into()),
            instructions: String::new(),
            input_price_per_million: 0.,
            output_price_per_million: 0.,
        },
    };
    team::TeamDesign {
        nodes: vec![
            node("chief", team::Role::Leader),
            node("alpha", team::Role::Worker),
            node("beta", team::Role::Worker),
            node("audit", team::Role::Reviewer),
        ],
        edges: vec![
            team::Link { from: "chief".into(), to: "alpha".into() },
            team::Link { from: "chief".into(), to: "beta".into() },
            team::Link { from: "alpha".into(), to: "audit".into() },
            team::Link { from: "beta".into(), to: "audit".into() },
        ],
        verification_command: None,
        budget: DeliveryBudget {
            max_tokens: Some(1000),
            max_cost_usd: Some(1.),
            max_attempts: 1,
            stage_timeout_secs: 30,
        },
    }
}

/// 已落盘的非终态团队运行（不启动执行器）。
fn team_run() -> (PathBuf, PathBuf, DeliveryRun) {
    let (root, mut run) = test_run();
    let data = root.join("data");
    run.team = Some(team_design());
    save(&run, &data).unwrap();
    (root, data, run)
}

fn cleanup(root: &Path, run_id: &str) {
    unregister(run_id);
    let _ = fs::remove_dir_all(root);
}

fn sidecar(data: &Path, run_id: &str) -> Value {
    util::read_json(&run_dir(data, run_id).join("room.json")).unwrap()
}

fn user_events(room: &Room) -> Vec<&RoomEvent> {
    room.events.iter().filter(|e| e.kind == RoomEventKind::User).collect()
}

// ---- serde / 持久化契约 ----

#[test]
fn old_run_without_interaction_defaults_to_automatic() {
    let (root, run) = test_run();
    let mut json = wire(&run);
    json.as_object_mut().unwrap().remove("interaction");
    let loaded: DeliveryRun = serde_json::from_value(json).unwrap();
    assert_eq!(loaded.interaction, Interaction::Automatic);
    assert_eq!(wire(&loaded)["interaction"], json!("automatic"));
    cleanup(&root, &run.id);
}

#[test]
fn interaction_guided_round_trips_and_unknown_values_are_rejected() {
    let (root, run) = test_run();
    let mut json = wire(&run);
    json["interaction"] = json!("guided");
    let loaded: DeliveryRun = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(loaded.interaction, Interaction::Guided);
    assert_eq!(wire(&loaded)["interaction"], json!("guided"));
    json["interaction"] = json!("manual");
    assert!(serde_json::from_value::<DeliveryRun>(json).is_err());
    cleanup(&root, &run.id);
}

#[test]
fn room_event_wire_fields_are_exact() {
    let raw = json!({
        "seq": 7, "node_id": "alpha", "kind": "user", "text": "补充要求",
        "at": "2026-12-12T00:00:00+08:00", "delivery": "queued",
    });
    let event: RoomEvent = serde_json::from_value(raw.clone()).unwrap();
    let out = wire(&event);
    let mut keys: Vec<_> = out.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["at", "delivery", "kind", "node_id", "seq", "text"]);
    assert_eq!(out, raw);
}

#[test]
fn room_event_contract_kinds_and_delivery_values() {
    let activity: RoomEvent = serde_json::from_value(json!({
        "seq": 1, "node_id": null, "kind": "activity", "text": "planning",
        "at": "2026-12-12T00:00:00+08:00", "delivery": null,
    }))
    .unwrap();
    assert_eq!(wire(&activity)["delivery"], Value::Null);
    assert_eq!(wire(&activity)["node_id"], Value::Null);
    for kind in ["activity", "output", "user", "decision"] {
        for delivery in [json!("queued"), json!("included"), json!("unused"), Value::Null] {
            let raw = json!({
                "seq": 2, "node_id": "alpha", "kind": kind, "text": "t",
                "at": "2026-12-12T00:00:00+08:00", "delivery": delivery,
            });
            assert!(serde_json::from_value::<RoomEvent>(raw).is_ok(), "{kind} {delivery}");
        }
    }
    for bad_kind in ["thinking", "tool_internal", "reasoning"] {
        let raw = json!({
            "seq": 3, "node_id": null, "kind": bad_kind, "text": "t",
            "at": "2026-12-12T00:00:00+08:00", "delivery": null,
        });
        assert!(serde_json::from_value::<RoomEvent>(raw).is_err(), "{bad_kind}");
    }
    for bad_delivery in ["delivered", "read", "sent"] {
        let raw = json!({
            "seq": 4, "node_id": "alpha", "kind": "user", "text": "t",
            "at": "2026-12-12T00:00:00+08:00", "delivery": bad_delivery,
        });
        assert!(serde_json::from_value::<RoomEvent>(raw).is_err(), "{bad_delivery}");
    }
}

#[test]
fn room_snapshot_wire_fields_are_exact() {
    let event: RoomEvent = serde_json::from_value(json!({
        "seq": 1, "node_id": "alpha", "kind": "decision", "text": "继续",
        "at": "2026-12-12T00:00:00+08:00", "delivery": "included",
    }))
    .unwrap();
    let room = Room { events: vec![event], can_send: true, waiting_node: Some("alpha".into()), ..Room::default() };
    let out = wire(&room);
    let mut keys: Vec<_> = out.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["assignments", "can_send", "events", "gates", "stopping", "waiting_node"]);
    assert_eq!(out["waiting_node"], json!("alpha"));
    let empty = Room::default();
    let out = wire(&empty);
    assert_eq!(out, json!({"events": [], "can_send": false, "waiting_node": null, "gates": [], "assignments": {}, "stopping": false}));
}

// ---- 旧历史 / 只读 ----

#[test]
fn legacy_non_team_history_is_empty_and_readonly() {
    let (root, run) = test_run(); // 无 team、无 sidecar 的旧记录
    let data = root.join("data");
    let room = snapshot(&data, &run.id).unwrap();
    assert!(room.events.is_empty() && !room.can_send && room.waiting_node.is_none());
    assert!(send_message(&data, &run.id, "alpha", "x", "c1").is_err());
    assert!(continue_gate(&data, &run.id, "alpha").is_err());
    assert!(!run_dir(&data, &run.id).join("room.json").exists(), "不得为旧历史补造 sidecar");
    cleanup(&root, &run.id);
}

#[test]
fn team_history_without_sidecar_or_handle_is_readonly() {
    let (root, data, run) = team_run();
    let room = snapshot(&data, &run.id).unwrap();
    assert!(room.events.is_empty() && !room.can_send && room.waiting_node.is_none());
    // 无活跃执行器时发送必须被拒绝，不能伪装已排队。
    let err = send_message(&data, &run.id, "alpha", "x", "c1").unwrap_err();
    assert!(!err.is_empty());
    cleanup(&root, &run.id);
}

// ---- 消息排队 / 消费 / 幂等 ----

#[test]
fn client_id_dedup_is_idempotent() {
    let (root, data, run) = team_run();
    let h = register(&data, &run.id, Vec::new());
    let r1 = send_message(&data, &run.id, "alpha", "同一条", "dup-1").unwrap();
    let r2 = send_message(&data, &run.id, "alpha", "同一条", "dup-1").unwrap();
    assert_eq!(user_events(&r1).len(), 1);
    assert_eq!(user_events(&r2).len(), 1, "重复 clientId 不得追加第二条");
    let r3 = send_message(&data, &run.id, "alpha", "另一条", "dup-2").unwrap();
    assert_eq!(user_events(&r3).len(), 2);
    assert_eq!(user_events(&r3)[0].delivery, Some(RoomDelivery::Queued));
    drop(h);
    cleanup(&root, &run.id);
}

#[test]
fn queued_consumed_only_via_mark_included() {
    let (root, data, run) = team_run();
    let h = register(&data, &run.id, Vec::new());
    send_message(&data, &run.id, "alpha", "MSG_A", "c1").unwrap();
    send_message(&data, &run.id, "beta", "MSG_B", "c2").unwrap();
    let (text, seqs) = take_queued(&Some(h.clone()), "alpha");
    assert_eq!(text, "MSG_A");
    assert_eq!(seqs.len(), 1);
    // take_queued 只读，不改变送达状态。
    assert_eq!(take_queued(&Some(h.clone()), "alpha").0, "MSG_A");
    assert_eq!(snapshot(&data, &run.id).unwrap().events[0].delivery, Some(RoomDelivery::Queued));
    mark_included(&Some(h.clone()), &seqs);
    assert_eq!(snapshot(&data, &run.id).unwrap().events[0].delivery, Some(RoomDelivery::Included));
    assert!(take_queued(&Some(h.clone()), "alpha").0.is_empty());
    // 节点隔离：beta 的消息不受 alpha 消费影响。
    assert_eq!(take_queued(&Some(h.clone()), "beta").0, "MSG_B");
    // 空 seqs 不得误标。
    mark_included(&Some(h.clone()), &[]);
    assert_eq!(snapshot(&data, &run.id).unwrap().events[1].delivery, Some(RoomDelivery::Queued));
    cleanup(&root, &run.id);
}

#[test]
fn terminal_marks_unconsumed_unused_and_readonly() {
    let (root, data, run) = team_run();
    let h = register(&data, &run.id, Vec::new());
    send_message(&data, &run.id, "alpha", "未消费", "c1").unwrap();
    let (text, seqs) = take_queued(&Some(h.clone()), "alpha");
    mark_included(&Some(h.clone()), &seqs);
    send_message(&data, &run.id, "beta", "遗留", "c2").unwrap();
    finish_run(&data, &run.id, DeliveryStatus::Passed);
    let room = snapshot(&data, &run.id).unwrap();
    assert!(!room.can_send && room.waiting_node.is_none());
    let by_text = |t: &str| room.events.iter().find(|e| e.text.contains(t)).unwrap().delivery;
    assert_eq!(by_text("未消费"), Some(RoomDelivery::Included), "已纳入的不得回退");
    assert_eq!(by_text("遗留"), Some(RoomDelivery::Unused));
    assert!(send_message(&data, &run.id, "alpha", "x", "c3").is_err());
    assert!(continue_gate(&data, &run.id, "alpha").is_err());
    assert!(text.contains("未消费"));
    cleanup(&root, &run.id);
}

#[test]
fn finish_run_without_handle_syncs_disk_sidecar() {
    let (root, data, run) = team_run();
    register(&data, &run.id, Vec::new());
    send_message(&data, &run.id, "alpha", "重启遗留", "c1").unwrap();
    unregister(&run.id); // 模拟应用重启后句柄丢失
    finish_run(&data, &run.id, DeliveryStatus::Interrupted);
    let room = snapshot(&data, &run.id).unwrap();
    assert!(!room.can_send);
    let ev = room.events.iter().find(|e| e.text.contains("重启遗留")).unwrap();
    assert_eq!(ev.delivery, Some(RoomDelivery::Unused));
    assert!(room.events.iter().any(|e| e.kind == RoomEventKind::Activity && e.text.contains("运行结束")));
    cleanup(&root, &run.id);
}

// ---- 脱敏 / 校验 / 容量 ----

#[test]
fn secrets_redacted_before_persistence() {
    let (root, data, run) = team_run();
    let secret = "sk-room-secret-123".to_string();
    let h = register(&data, &run.id, vec![secret.clone()]);
    send_message(&data, &run.id, "alpha", &format!("前缀 {secret} 后缀"), "c1").unwrap();
    activity(&Some(h.clone()), Some("alpha"), &format!("活动 {secret}"));
    let room = snapshot(&data, &run.id).unwrap();
    for e in &room.events {
        assert!(!e.text.contains(&secret), "事件不得含密钥: {}", e.text);
    }
    let raw = fs::read_to_string(run_dir(&data, &run.id).join("room.json")).unwrap();
    assert!(!raw.contains(&secret), "sidecar 落盘前必须脱敏");
    assert!(raw.contains("[REDACTED]"));
    cleanup(&root, &run.id);
}

#[test]
fn message_validation_uses_standard_errors() {
    let (root, data, run) = team_run();
    register(&data, &run.id, Vec::new());
    assert!(send_message(&data, &run.id, "ghost", "x", "c").is_err(), "未知节点");
    assert!(send_message(&data, &run.id, "alpha", "   ", "c").is_err(), "空消息");
    assert!(send_message(&data, &run.id, "alpha", &"x".repeat(MAX_MESSAGE_CHARS + 1), "c").is_err(), "超长消息");
    assert!(send_message(&data, &run.id, "alpha", "x", "").is_err(), "空 clientId");
    assert!(send_message(&data, &run.id, "alpha", "x", &"c".repeat(129)).is_err(), "超长 clientId");
    assert!(send_message(&data, "no-such-run", "alpha", "x", "c").is_err(), "未知运行");
    assert!(continue_gate(&data, &run.id, "alpha").is_err(), "无等待门不得继续");
    cleanup(&root, &run.id);
}

#[test]
fn capacity_bounds_trim_activity_but_keep_user_messages() {
    let (root, data, run) = team_run();
    let h = register(&data, &run.id, Vec::new());
    // 活动文本超 600 字符必须可见截断。
    activity(&Some(h.clone()), None, &"a".repeat(700));
    let room = snapshot(&data, &run.id).unwrap();
    let t = &room.events[0].text;
    assert!(t.chars().count() <= 620 && t.contains("截断"), "len={}", t.chars().count());
    // 填满事件数上限后，用户消息仍可进入（裁剪最旧活动/输出）。
    for i in 0..MAX_EVENTS {
        activity(&Some(h.clone()), None, &format!("act-{i}"));
    }
    send_message(&data, &run.id, "alpha", "容量内的用户消息", "cap-1").unwrap();
    let room = snapshot(&data, &run.id).unwrap();
    assert!(room.events.len() <= MAX_EVENTS);
    assert!(room.events.iter().any(|e| e.text == "容量内的用户消息"));
    // 全部为用户消息时无法腾出空间 → 明确错误，不静默丢弃。
    let mut rejected = false;
    for i in 0..MAX_EVENTS {
        if send_message(&data, &run.id, "alpha", &format!("u-{i}"), &format!("cap-fill-{i}")).is_err() {
            rejected = true;
            break;
        }
    }
    assert!(rejected, "容量满时必须返回明确错误");
    let raw = fs::metadata(run_dir(&data, &run.id).join("room.json")).unwrap().len();
    assert!(raw < 2_000_000, "sidecar 文件大小必须有界: {raw}");
    cleanup(&root, &run.id);
}

// ---- 引导门 ----

#[test]
fn guided_gates_are_independent_per_worker() {
    let (root, data, run) = team_run();
    let h = register(&data, &run.id, Vec::new());
    open_gates(&Some(h.clone()), &["alpha".into(), "beta".into()]);
    let room = snapshot(&data, &run.id).unwrap();
    assert!(room.can_send);
    assert_eq!(room.waiting_node.as_deref(), Some("alpha"));
    assert_eq!(room.gates.len(), 2);
    assert_eq!(room.gates[1].node_id, "beta");
    assert!(room.gates[0].remaining_secs <= GUIDED_IDLE_TIMEOUT_SECS);
    // 显式继续只唤醒 alpha。
    continue_gate(&data, &run.id, "alpha").unwrap();
    assert_eq!(wait_gate(&Some(h.clone()), "alpha"), GateResolution::Continue);
    let room = snapshot(&data, &run.id).unwrap();
    assert_eq!(room.waiting_node.as_deref(), Some("beta"), "兄弟工人仍独立设门");
    // 对等待工人回复：消息入队并唤醒该工人。
    send_message(&data, &run.id, "beta", "DECISION_B", "c1").unwrap();
    assert_eq!(wait_gate(&Some(h.clone()), "beta"), GateResolution::Answered);
    assert_eq!(take_queued(&Some(h.clone()), "beta").0, "DECISION_B");
    let room = snapshot(&data, &run.id).unwrap();
    assert!(room.waiting_node.is_none());
    assert!(room.events.iter().any(|e| e.kind == RoomEventKind::Decision));
    assert!(room.events.iter().any(|e| e.kind == RoomEventKind::User && e.text == "DECISION_B"));
    // 已解决/不存在的门不得重复继续。
    assert!(continue_gate(&data, &run.id, "alpha").is_err());
    assert_eq!(wait_gate(&Some(h.clone()), "ghost"), GateResolution::Continue);
    cleanup(&root, &run.id);
}

#[test]
fn guided_idle_timeout_is_documented_300_within_allowed_bounds() {
    assert_eq!(GUIDED_IDLE_TIMEOUT_SECS, 300);
    assert!((120..=900).contains(&GUIDED_IDLE_TIMEOUT_SECS));
}

#[test]
fn terminal_read_does_not_depend_on_sidecar_flush_timing() {
    let (root, data, mut run) = team_run();
    let _h = register(&data, &run.id, Vec::new());
    send_message(&data, &run.id, "alpha", "late request", "late-id").unwrap();
    run.status = DeliveryStatus::Interrupted;
    save(&run, &data).unwrap();
    for _ in 0..2 {
        let room = snapshot(&data, &run.id).unwrap();
        assert!(!room.can_send);
        assert_eq!(user_events(&room)[0].delivery, Some(RoomDelivery::Unused));
        unregister(&run.id);
    }
    cleanup(&root, &run.id);
}

#[test]
fn terminal_run_overrides_active_handle_snapshot() {
    let (root, data, mut run) = team_run();
    let h = register(&data, &run.id, Vec::new());
    open_gates(&Some(h.clone()), &["alpha".into()]);
    run.status = DeliveryStatus::Passed;
    save(&run, &data).unwrap();
    let room = snapshot(&data, &run.id).unwrap();
    assert!(!room.can_send, "终态以持久化 run.json 为准");
    assert!(room.waiting_node.is_none());
    cleanup(&root, &run.id);
}

// ---- 流式事件允许列表 / 进程真实性 ----

#[test]
fn stream_observer_persists_only_allowlisted_public_fields() {
    let (root, data, run) = team_run();
    let h = register(&data, &run.id, Vec::new());
    let observer = stream_observer(Some(h.clone()), "alpha".into()).unwrap();
    observer(r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Write","input":{"file_path":"PRIVATE_PATH"}}]}}"#);
    observer(r#"{"type":"assistant","message":{"content":[{"type":"text","text":"PUBLIC_TEXT"}]}}"#);
    observer(r#"{"type":"assistant","message":{"content":[{"type":"thinking","thinking":"PRIVATE_REASONING"}]}}"#);
    observer(r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"PRIVATE_RESULT"}]}}"#);
    observer("not json at all");
    let room = snapshot(&data, &run.id).unwrap();
    let all: String = room.events.iter().map(|e| e.text.clone()).collect::<Vec<_>>().join("\n");
    assert!(all.contains("Write") && all.contains("PUBLIC_TEXT"));
    for private in ["PRIVATE_REASONING", "PRIVATE_RESULT", "PRIVATE_PATH", "thinking"] {
        assert!(!all.contains(private), "允许列表之外不得落盘: {private}");
    }
    // 每次调用事件预算有界。
    let blocks: Vec<_> = (0..100).map(|i| json!({"type":"text","text":format!("T{i}")})).collect();
    observer(&serde_json::to_string(&json!({"type":"assistant","message":{"content":blocks}})).unwrap());
    let room = snapshot(&data, &run.id).unwrap();
    let outputs = room.events.iter().filter(|e| e.kind == RoomEventKind::Output).count();
    assert!(outputs <= MAX_STREAM_EVENTS_PER_CALL, "outputs={outputs}");
    cleanup(&root, &run.id);
}

#[test]
fn process_ran_distinguishes_spawn_failure_from_real_exit() {
    let mut stage = failed_stage("worker", "配置失败".into());
    assert!(!process_ran(&stage), "spawn 失败不得标记 included");
    stage.exit_code = Some(1);
    assert!(process_ran(&stage));
    stage.exit_code = None;
    stage.timed_out = true;
    assert!(process_ran(&stage));
}

// ---- 并发同步 ----

#[test]
fn concurrent_sends_are_synchronized_and_monotonic() {
    let (root, data, run) = team_run();
    let h = register(&data, &run.id, Vec::new());
    let mut handles = Vec::new();
    for t in 0..8 {
        let data = data.clone();
        let id = run.id.clone();
        handles.push(thread::spawn(move || {
            for i in 0..10 {
                send_message(&data, &id, "alpha", &format!("m-{t}-{i}"), &format!("c-{t}-{i}")).unwrap();
            }
        }));
    }
    for j in handles {
        j.join().unwrap();
    }
    let room = snapshot(&data, &run.id).unwrap();
    let users = user_events(&room);
    assert_eq!(users.len(), 80);
    assert!(room.events.windows(2).all(|w| w[0].seq < w[1].seq), "seq 必须单调");
    let disk = sidecar(&data, &run.id);
    assert_eq!(disk["events"].as_array().unwrap().len(), room.events.len(), "磁盘与内存一致");
    drop(h);
    cleanup(&root, &run.id);
}

#[test]
fn cooperative_stop_releases_waiters_and_blocks_new_messages() {
    let (root, data, run) = team_run();
    let h = register(&data, &run.id, Vec::new());
    open_gates(&Some(h.clone()), &["alpha".into(), "beta".into()]);
    request_stop(&run.id).unwrap();
    request_stop(&run.id).unwrap();
    assert!(stopping(&run.id));
    let room = snapshot(&data, &run.id).unwrap();
    assert!(room.stopping && !room.can_send && room.gates.is_empty());
    assert!(send_message(&data, &run.id, "alpha", "too late", "late").is_err());
    open_gates(&Some(h.clone()), &["alpha".into()]);
    assert!(snapshot(&data, &run.id).unwrap().gates.is_empty());
    wait_gate(&Some(h), "alpha");
    cleanup(&root, &run.id);
}

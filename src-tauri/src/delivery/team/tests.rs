use super::*;

fn design() -> TeamDesign {
    let nodes = [
        ("chief", Role::Leader, "claude", "claude-sonnet-4-5"),
        ("frontend", Role::Worker, "claude", "claude-sonnet-4-5"),
        ("backend", Role::Worker, "codex", "gpt-5"),
        ("docs", Role::Worker, "kimi", "fixture-kimi"),
        ("audit", Role::Reviewer, "claude", "claude-haiku-4-5"),
    ]
    .into_iter()
    .map(|(id, role, tool, model)| TeamNode {
        id: id.into(),
        name: id.into(),
        directory: if role == Role::Worker {
            id.into()
        } else {
            String::new()
        },
        role,
        x: 0.,
        y: 0.,
        external: None,
        agent: AgentSpec {
            tool: tool.into(),
            provider_id: tool.into(),
            model: Some(model.into()),
            instructions: String::new(),
            input_price_per_million: 1.,
            output_price_per_million: 1.,
        },
    })
    .collect();
    let edges = [
        ("chief", "frontend"),
        ("chief", "backend"),
        ("backend", "docs"),
        ("frontend", "audit"),
        ("docs", "audit"),
    ]
    .into_iter()
    .map(|(from, to)| Link {
        from: from.into(),
        to: to.into(),
    })
    .collect();
    TeamDesign {
        nodes,
        edges,
        verification_command: Some("node verify.cjs".into()),
        budget: DeliveryBudget {
            max_attempts: 1,
            max_tokens: Some(200_000),
            max_cost_usd: Some(2.),
            stage_timeout_secs: 45,
        },
    }
}

#[test]
fn all_members_must_reach_review_without_cycles() {
    let d = design();
    assert!(d.validate().is_ok());
    let mut cycle = d.clone();
    cycle.edges.push(Link {
        from: "docs".into(),
        to: "backend".into(),
    });
    assert!(cycle.validate().is_err());
    let mut missing = d.clone();
    missing.edges.retain(|e| e.from != "frontend");
    assert!(missing.validate().is_err());
    let mut duplicate = d.clone();
    duplicate.nodes[1].id = "chief".into();
    assert!(duplicate.validate().is_err());
    let mut orphan = d.clone();
    orphan.edges.retain(|e| e.to != "docs");
    assert!(orphan.validate().is_err());
}

#[test]
fn plans_must_assign_each_existing_worker_once() {
    let d = design();
    assert!(parse_plan("[]", &d).is_err());
    assert!(parse_plan("invalid", &d).is_err());
    let mut rows: Vec<_> = d
        .workers()
        .map(|n| serde_json::json!({"node_id":n.id,"task":"implement","acceptance":"tests pass"}))
        .collect();
    assert!(parse_plan(&serde_json::to_string(&rows).unwrap(), &d).is_ok());
    rows[0]["node_id"] = "audit".into();
    assert!(parse_plan(&serde_json::to_string(&rows).unwrap(), &d).is_err());
    rows[0]["node_id"] = "backend".into();
    assert!(parse_plan(&serde_json::to_string(&rows).unwrap(), &d).is_err());
}

#[test]
fn scopes_and_external_nodes_are_validated() {
    let root = std::env::temp_dir();
    assert!(workspace_scope(&root, "").is_ok());
    assert!(workspace_scope(&root, "../").is_err());
    assert!(workspace_scope(&root, &root.to_string_lossy()).is_err());
    let mut n = design().nodes.remove(1);
    n.agent.tool = "external".into();
    let mut e = ExternalCli {
        program: std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        args: vec!["{model}".into()],
        key_env: String::new(),
        key_target: String::new(),
        home_env: "CLI_HOME".into(),
    };
    assert!(check_external(&n, &e).is_ok());
    n.role = Role::Reviewer;
    assert!(check_external(&n, &e).is_err());
    n.role = Role::Worker;
    e.home_env = "A=B".into();
    assert!(check_external(&n, &e).is_err());
}

#[test]
fn external_worker_receives_stdin_argv_home_and_cwd() {
    let (root, run) = super::super::tests::test_run();
    let cwd = Path::new(&run.workspace_path);
    fs::write(cwd.join("worker.cjs"), "const fs=require('fs');fs.writeFileSync('result.txt',fs.readFileSync(0,'utf8')+'|'+process.argv[2]+'|'+process.env.WORK_HOME);console.log('HANDOFF');").unwrap();
    let mut node = design().nodes.remove(1);
    node.agent.tool = "external".into();
    node.external = Some(ExternalCli {
        program: installed("node").unwrap().to_string_lossy().into_owned(),
        args: vec!["worker.cjs".into(), "{model}".into()],
        home_env: "WORK_HOME".into(),
        key_env: String::new(),
        key_target: String::new(),
    });
    let ev = call(
        &run,
        &root.join("data"),
        &node,
        &[],
        Some(1),
        "task with & symbols".into(),
    );
    assert!(ev.success, "{}", ev.stderr);
    let file = fs::read_to_string(cwd.join("result.txt")).unwrap();
    assert!(file.starts_with("task with & symbols|claude-sonnet-4-5|"));
    assert!(file.ends_with(
        &Path::new("homes")
            .join(&node.id)
            .to_string_lossy()
            .to_string()
    ));
    assert_eq!(ev.final_text.trim(), "HANDOFF");
    assert!(!ev.usage.reported);
    assert!(ev.estimated_cost_usd.is_none());
    fs::remove_dir_all(root).unwrap();
}

#[test]
#[ignore = "paid end-to-end test; explicit opt-in and temporary project required"]
fn live_local_team_delivery() {
    run_live_team(false);
}

#[test]
#[ignore = "paid five-node collaboration with a read-only backend design task"]
fn live_five_node_interface_design() {
    run_live_team(true);
}

fn run_live_team(contract_only: bool) {
    assert_eq!(std::env::var("AUTOFLOWS_LIVE_TEAM").as_deref(), Ok("1"));
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let temp =
        Temp(std::env::temp_dir().join(format!("auto-flows-live-team-{}", uuid::Uuid::new_v4())));
    let root = temp.0.join("project");
    for name in ["frontend", "backend", "docs"] {
        fs::create_dir_all(root.join(name)).unwrap();
    }
    fs::write(root.join("verify.cjs"),"const fs=require('node:fs'),a=require('node:assert/strict');for(const d of ['frontend','backend'])a.equal(JSON.parse(fs.readFileSync(d+'/status.json')).status,'ready');a.match(fs.readFileSync('docs/status.md','utf8'),/ready/);").unwrap();
    let ws = super::super::tests::e2e_workspace(&root);
    let mut team = design();
    for n in &mut team.nodes {
        n.agent.provider_id = local::ID.into();
        n.agent.model = None;
        n.agent.input_price_per_million = 0.;
        n.agent.output_price_per_million = 0.;
    }
    if std::env::var("AUTOFLOWS_TEST_DOCS_CLI").as_deref() == Ok("claude") {
        team.nodes
            .iter_mut()
            .find(|n| n.id == "docs")
            .unwrap()
            .agent
            .tool = "claude".into();
    }
    team.budget = DeliveryBudget {
        max_cost_usd: Some(1.),
        max_tokens: Some(280000),
        max_attempts: 1,
        stage_timeout_secs: 120,
    };
    team.verification_command = Some("node verify.cjs".into());
    let data = temp.0.join("data");
    let objective = if contract_only {
        team.edges.retain(|e| e.to != "frontend");
        team.edges.push(Link {
            from: "backend".into(),
            to: "frontend".into(),
        });
        team.budget.max_cost_usd = Some(0.45);
        team.budget.max_tokens = Some(160000);
        fs::write(root.join("verify.cjs"),"const fs=require('fs'),a=require('assert/strict');a.equal(JSON.parse(fs.readFileSync('frontend/status.json','utf8')).status,'ready');a.match(fs.readFileSync('docs/status.md','utf8'),/READY_CONTRACT_V1/);").unwrap();
        "交付接口设计和前端示例。backend 负责只读设计：仅用文本输出契约标识 READY_CONTRACT_V1、字段 status 及字符串值 ready，不需要修改文件或调用命令。frontend 从交接读取契约，在自己的目录写 status.json，字段 status 为 ready；docs 根据 backend 的交接在自己的目录写 status.md，须包含 READY_CONTRACT_V1。严格按当前目录相对路径写文件，不修改验证命令。"
    } else {
        "发布最小状态契约。frontend 和 backend 节点分别在分配的工作目录中写一个 status.json，唯一字段 status 的值为字符串 ready。backend 在总结中交接这个字段。docs 节点根据交接在自己的目录写 status.md，须包含 ready。不要修改 verify.cjs，不要创建其他文件。目录已存在，直接写文件，无需自行运行测试。"
    };
    let queued = start_with_interaction(
        &Dispatcher::default(),
        &data,
        ws.id.clone(),
        objective.into(),
        team,
        &[ws],
        &[],
        if contract_only { Interaction::Decisions } else { Interaction::Automatic },
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(520);
    loop {
        let run = load(&data, &queued.id).unwrap();
        if run.status.is_terminal() {
            eprintln!(
                "Live team: {:?}; reported tokens: {}; known USD: {:?}; cost complete: {}",
                run.status, run.usage.total_tokens, run.estimated_cost_usd, run.cost_complete
            );
            // Live diagnostics deliberately omit prompts, responses, endpoints and raw stderr.
            for stage in run.plan.iter().chain(run.attempts.iter().flat_map(|a| {
                a.members.iter().map(|m| &m.evidence).chain(a.verification.iter()).chain(a.review.iter())
            })) {
                eprintln!("{} {} ok={} exit={:?} timeout={}", stage.kind, stage.tool, stage.success, stage.exit_code, stage.timed_out);
            }
            assert_eq!(run.status, DeliveryStatus::Passed);
            assert_eq!(run.assurance, Some(Assurance::Verified));
            assert!(run.attempts[0].members.len() >= 3);
            assert!(run.attempts[0].verification.as_ref().unwrap().success);
            break;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(200));
    }
}

#[test]
#[ignore = "paid Kimi login smoke test, explicit opt-in required"]
fn live_kimi_worker_with_local_login() {
    assert_eq!(std::env::var("AUTOFLOWS_LIVE_KIMI").as_deref(), Ok("1"));
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let tmp = Temp(std::env::temp_dir().join(format!("kimi-live-worker-{}", uuid::Uuid::new_v4())));
    let project = tmp.0.join("project");
    fs::create_dir_all(&project).unwrap();
    let ws = super::super::tests::e2e_workspace(&project);
    let profile = local::LocalProfile::load("kimi", None).unwrap();
    let p = Provider {
        id: local::ID.into(),
        name: "local".into(),
        tool: "kimi".into(),
        base_url: String::new(),
        key: String::new(),
        model: profile.model.clone(),
        wire_api: None,
        active: false,
    };
    let mut input =
        super::super::tests::e2e_input(std::slice::from_ref(&p), "node verify.cjs", 0.15, 1);
    input.workspace_id = ws.id.clone();
    input.budget.max_tokens = Some(50_000);
    input.budget.stage_timeout_secs = 90;
    let data = tmp.0.join("data");
    let mut run = prepare_run(input, &[ws], std::slice::from_ref(&p)).unwrap();
    run.provider_keys = profile.secrets.clone();
    let mut n = design().nodes.remove(3);
    n.agent = run.worker.clone();
    profile
        .install(&run_dir(&data, &run.id).join("homes/docs"))
        .unwrap();
    fs::write(project.join("verify.cjs"),"require('node:assert/strict').equal(require('node:fs').readFileSync('status.md','utf8').trim(),'ready');").unwrap();
    let ev=call(&run,&data,&n,&[p],Some(1),"请用文件编辑工具在当前目录写 status.md，文件的唯一一行是 ready。不要运行其他命令，写完后报告文件名。".into());
    assert!(ev.success, "Kimi: {} {}", ev.stderr, ev.final_text);
    assert!(run_verification(&run, 1, "node verify.cjs").success);
    eprintln!(
        "Kimi local login: {} wrote status.md, verification passed, usage reported: {}",
        ev.model.unwrap_or_default(),
        ev.usage.reported
    );
}

#[test]
#[ignore = "installed Codex CLI and Windows workspace-write runtime; loopback only"]
fn installed_codex_write_probe() {
    struct Server(std::process::Child);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let (root, mut run) = super::super::tests::test_run();
    let root = dunce::canonicalize(&root).unwrap();
    run.workspace_path = dunce::canonicalize(&run.workspace_path)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-fixtures/dispatch-provider.mjs");
    let server = Server(Command::new("node").arg(script).arg(&root).spawn().unwrap());
    let port = (0..120)
        .find_map(|_| {
            thread::sleep(Duration::from_millis(40));
            fs::read_to_string(root.join("port"))
                .ok()?
                .parse::<u16>()
                .ok()
        })
        .unwrap();
    let node = design().nodes.remove(2);
    let p = Provider {
        id: "codex".into(),
        name: "codex".into(),
        tool: "codex".into(),
        model: node.agent.model.clone(),
        base_url: format!("http://127.0.0.1:{port}/v1"),
        key: "fixture-no-credentials".into(),
        wire_api: None,
        active: false,
    };
    fs::write(
        Path::new(&run.workspace_path).join("fixture-write.cjs"),
        r#"require('fs').writeFileSync('status.json',JSON.stringify({status:'ready'}))"#,
    )
    .unwrap();
    let stage = call(
        &run,
        &root.join("data"),
        &node,
        &[p],
        Some(1),
        "LOCAL_WRITE_PROBE Create status.json in the assigned directory.".into(),
    );
    let file = fs::read_to_string(Path::new(&run.workspace_path).join("status.json"));
    drop(server);
    fs::remove_dir_all(root).unwrap();
    assert!(
        stage.success
            && file
                .as_deref()
                .is_ok_and(|s| s.trim() == r#"{"status":"ready"}"#),
        "result was {:?} / {} / {}",
        stage.exit_code,
        truncate_chars(&stage.stderr, 1000),
        truncate_chars(&stage.stdout, 2600)
    );
}

#[test]
#[ignore = "installed Claude Code, Codex, Kimi Code; loopback responses"]
fn installed_team_handoff() {
    struct Server(std::process::Child);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let root = std::env::temp_dir().join(format!("team-local-{}", uuid::Uuid::new_v4()));
    for n in ["frontend", "backend", "docs"] {
        fs::create_dir_all(root.join(n)).unwrap();
    }
    let data = root.with_extension("data");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-fixtures/dispatch-provider.mjs");
    let server = Server(Command::new("node").arg(script).arg(&root).spawn().unwrap());
    let port = (0..120)
        .find_map(|_| {
            thread::sleep(Duration::from_millis(40));
            fs::read_to_string(root.join("port"))
                .ok()?
                .parse::<u16>()
                .ok()
        })
        .unwrap();
    let providers: Vec<_> = ["claude", "kimi", "codex"]
        .iter()
        .map(|&tool| Provider {
            id: tool.into(),
            name: tool.into(),
            tool: tool.into(),
            base_url: format!(
                "http://127.0.0.1:{port}{}",
                if tool == "claude" { "" } else { "/v1" }
            ),
            key: "test-fixture-only".into(),
            model: None,
            wire_api: None,
            active: false,
        })
        .collect();
    fs::write(root.join("verify.cjs"),"const fs=require('fs'),a=require('assert/strict');a.equal(fs.readFileSync('docs/delivery.txt','utf8').trim(),'documented-v2');a.equal(fs.readFileSync('frontend/delivery.txt','utf8').trim(),'claude-sonnet-4-5');").unwrap();
    let ws = super::super::tests::e2e_workspace(&root);
    let dispatcher = Dispatcher::default();
    let mut team = design();
    team.budget.max_attempts = 2;
    fs::write(root.join("verify-once.cjs"), "const fs=require('fs');if(!fs.existsSync('checked')){fs.writeFileSync('checked','1');console.error('REWORK_REQUIRED');process.exit(1)}require('./verify.cjs')").unwrap();
    team.verification_command = Some("node verify-once.cjs".into());
    let run = start(
        &dispatcher,
        &data,
        ws.id.clone(),
        "STUDIO_FIXTURE".into(),
        team,
        std::slice::from_ref(&ws),
        &providers,
    )
    .unwrap();
    let mut limited = design();
    limited.budget.max_tokens = Some(1);
    let queued = start(
        &dispatcher,
        &data,
        ws.id.clone(),
        "STUDIO_FIXTURE queued".into(),
        limited,
        &[ws],
        &providers,
    )
    .unwrap();
    assert_eq!(
        load(&data, &queued.id).unwrap().status,
        DeliveryStatus::Queued
    );
    let deadline = Instant::now() + Duration::from_secs(180);
    let result = loop {
        let current = load(&data, &run.id).unwrap();
        if current.status.is_terminal() {
            break current;
        }
        assert!(Instant::now() < deadline, "{}", data.display());
        thread::sleep(Duration::from_millis(150));
    };
    assert_eq!(
        result.status,
        DeliveryStatus::Passed,
        "{:?} {}",
        result.error,
        data.display()
    );
    assert_eq!(result.attempts.len(), 2);
    assert!(result.attempts[0].review.is_none());
    assert!(!result.attempts[0].verification.as_ref().unwrap().success);
    let round = &result.attempts[1];
    assert!(round
        .members
        .iter()
        .all(|m| m.evidence.prompt.contains("REWORK_REQUIRED")));
    assert_eq!(round.members.len(), 3);
    assert!(round.verification.as_ref().unwrap().success);
    assert!(round
        .members
        .iter()
        .find(|m| m.node_id == "docs")
        .unwrap()
        .evidence
        .prompt
        .contains("HANDOFF_API_V2"));
    assert_eq!(
        round.review.as_ref().unwrap().model.as_deref(),
        Some("claude-haiku-4-5")
    );
    for n in design().nodes {
        assert!(run_dir(&data, &run.id).join("homes").join(n.id).is_dir());
    }
    let md = evidence_markdown(&result);
    assert!(md.contains("HANDOFF_API_V2"));
    assert!(!md.contains(&providers[0].key));
    loop {
        let capped = load(&data, &queued.id).unwrap();
        if capped.status.is_terminal() {
            assert_eq!(capped.status, DeliveryStatus::BudgetExceeded);
            assert!(capped.attempts.is_empty() && capped.plan.is_some());
            assert!(capped.started_at >= result.finished_at);
            break;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(100));
    }
    drop(server);
    fs::remove_dir_all(root).unwrap();
    fs::remove_dir_all(data).unwrap();
}

#[test]
fn handoffs_require_complete_prompt_and_actual_invocation() {
    let inputs = vec![Handoff { from: "api".into(), summary: "GET /orders".into() }];
    let block = "api: GET /orders";
    let mut evidence = failed_stage("worker", "spawn failure".into());
    evidence.prompt = format!("前置节点交接：{block}\n整体目标：订单导出");
    assert!(received_handoffs(&evidence, inputs.clone(), block).is_empty());
    evidence.exit_code = Some(0);
    assert_eq!(received_handoffs(&evidence, inputs.clone(), block)[0].summary, "GET /orders");
    evidence.prompt.truncate("前置节点交接：api: GET".len());
    assert!(received_handoffs(&evidence, inputs, block).is_empty());
    let old = serde_json::json!({"node_id":"worker", "name":"worker", "evidence":evidence});
    assert!(serde_json::from_value::<MemberResult>(old).unwrap().handoffs.is_empty());
}

#[test]
fn optional_product_choices_are_bounded() {
    let d = design();
    let mut rows: Vec<_> = d.workers().map(|n| serde_json::json!({
        "node_id":n.id,"task":"implement","acceptance":"tests pass"
    })).collect();
    for (choices, valid) in [(vec!["page", "all"], true), (vec!["page"], false),
        (vec!["a", "b", "c", "d"], false), (vec!["a", " "], false)] {
        rows[0]["clarification"] = serde_json::json!({"question":"scope?", "choices":choices});
        assert_eq!(parse_plan(&serde_json::to_string(&rows).unwrap(), &d).is_ok(), valid);
    }
}

#[test]
#[ignore = "explicit opt-in; read-only local CLI metadata, no model call"]
fn installed_profile_preflight() {
    let mut ok = true;
    for tool in ["claude", "codex", "kimi"] {
        match local::LocalProfile::load(tool, None) {
            Ok(_) => eprintln!("{tool}: local profile ready"),
            Err(e) => {
                let reason = if e.contains("登录") { "needs login" } else if e.contains("模型") {
                    "model unavailable"
                } else if e.contains("无法读取") { "configuration unavailable" } else { "configuration invalid" };
                eprintln!("{tool}: {reason}");
                ok = false;
            }
        }
    }
    assert!(ok, "one or more local profiles unavailable");
}

#[test]
fn only_explicit_failed_review_can_narrow_rework() {
    let team = design();
    let scope = |ids: &str| collaboration::review_scope(
        &format!("修正接口\nREWORK_NODES: {ids}\nDELIVERY_VERDICT: FAIL"), &team);
    assert_eq!(scope(r#"["backend"]"#).unwrap(), HashSet::from(["backend".into()]));
    for malformed in ["[]", r#"["chief"]"#, r#"["audit"]"#, r#"["unknown"]"#,
        r#"["docs","docs"]"#, "frontend", "[1]"] {
        assert!(scope(malformed).is_none());
    }
    for suffix in ["PASS", "FAIL\nextra", ""] {
        assert!(collaboration::review_scope(&format!("REWORK_NODES: [\"docs\"]\nDELIVERY_VERDICT: {suffix}"), &team).is_none());
    }
}

#[test]
fn rework_propagates_through_dependencies_and_shared_paths() {
    let (base, run) = super::super::tests::test_run();
    let root = Path::new(&run.workspace_path);
    let mut team = design();
    for worker in team.workers() { fs::create_dir_all(root.join(&worker.directory)).unwrap(); }
    let mut dirty = HashSet::from(["backend".into()]);
    collaboration::invalidate(&team, root, &[], &mut dirty).unwrap();
    assert_eq!(dirty, HashSet::from(["backend".into(), "docs".into()]));
    team.nodes[1].directory.clear();
    collaboration::invalidate(&team, root, &[], &mut dirty).unwrap();
    assert!(dirty.contains("frontend"));
    fs::remove_dir_all(base).unwrap();
}

// Independent, offline test binary only. No network, CLI or provider dependencies.
use std::{env, fs, io::{self, Read}, thread, time::Duration};
fn main() {
    let args: Vec<_> = env::args().collect();
    if args.iter().any(|s| s == "--help") {
        println!("--session-id --resume"); return;
    }
    let cwd = env::current_dir().unwrap();
    assert!(cwd.ancestors().any(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("autoflows-qa-"))));
    let mut prompt = String::new();
    if let Some(i) = args.iter().position(|s| s == "--prompt") {
        prompt = args[i+1].clone();
    } else { io::stdin().read_to_string(&mut prompt).unwrap(); }
    let result = if prompt.starts_with("你是只读工程负责人") {
        r#"[{"node_id":"alpha","task":"为订单列表添加导出按钮，沿用已有筛选条件。","acceptance":"按钮可导出当前筛选结果","clarification":{"question":"点击导出时，导出哪些订单？","choices":["全部筛选结果","仅当前页"]}},{"node_id":"beta","task":"提供 CSV 接口，校验订单访问权限。","acceptance":"拒绝未授权访问"},{"node_id":"gamma","task":"根据前后端交接更新使用说明。","acceptance":"文档注明导出范围"}]"#
    } else if prompt.starts_with("成员协作·只读答疑") {
        assert!(args.windows(2).any(|a| a == ["--sandbox", "read-only"]));
        assert!(cwd.ends_with("beta") && prompt.contains("筛选参数如何传递"));
        "使用 GET /orders/export，复用列表参数 filter 和 sort，不传分页参数。"
    } else if prompt.starts_with("成员协作·收到答复") {
        assert!(cwd.ends_with("alpha") && prompt.contains("filter 和 sort") && prompt.contains("保留中文列名"));
        "已接入 filter 和 sort，保留中文列名。"
    } else if prompt.starts_with("你是只读 Reviewer") && prompt.contains("协作验收") && !cwd.join("review.flag").exists() {
        assert!(prompt.contains("filter 和 sort"));
        fs::write("review.flag", "1").unwrap();
        "仅文档缺少示例。\nREWORK_NODES: [\"gamma\"]\nDELIVERY_VERDICT: FAIL"
    } else if prompt.starts_with("你是只读 Reviewer") {
        assert!(prompt.contains("保留中文列名"));
        "已核对交接和验证输出。\nDELIVERY_VERDICT: PASS"
    } else {
        let name = cwd.file_name().unwrap().to_str().unwrap();
        thread::sleep(Duration::from_millis(300));
        fs::write("delivery.txt",format!("ready:{name}")).unwrap();
        if name == "alpha" && prompt.contains("协作验收") {
            assert!(prompt.contains("保留中文列名"));
            r#"TEAM_ASK: {"to":"beta","question":"筛选参数如何传递？"}"#
        } else if name == "beta" && prompt.contains("故障隔离") && !cwd.join("retry.flag").exists() {
            fs::write("retry.flag", "1").unwrap();
            std::process::exit(7);
        } else if prompt.contains("WAIT_FOR_STOP") {
            fs::write("started", "1").unwrap();
            thread::sleep(Duration::from_millis(2000));
            fs::write("ended", "1").unwrap();
            "stopped after worker"
        } else { match name {
            "alpha" => { assert!(prompt.contains("保留中文列名")); "已添加导出按钮，保留中文列名。" },
            "beta" => { assert!(!prompt.contains("保留中文列名")); "GET /orders/export 接受列表筛选参数，返回 CSV。" },
            "gamma" => { assert!(prompt.contains("GET /orders/export") && prompt.contains("保留中文列名")); "已更新文档及权限说明。" },
            _ => panic!("unexpected scope"),
        }}
    };
    match env::current_exe().unwrap().file_stem().unwrap().to_str().unwrap() {
        "codex" => println!(r#"{{"item":{{"type":"agent_message","text":{result:?}}}}}"#),
        "kimi" => println!(r#"{{"role":"assistant","content":{result:?}}}"#),
        _ => println!(r#"{{"type":"result","result":{result:?}}}"#),
    }
}

//! 交付图模型：节点、边、默认模板与静态校验。
//!
//! 这是"可视化多 CLI 交付编排"的核心抽象。本阶段只建立数据结构、默认模板
//! (与现有线性流水线行为等价)和静态校验，不改动现有执行路径；执行引擎后续接入。
//! 业务规则以后端校验为准，前端画布只负责编辑与展示。

use std::collections::{HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::delivery::{AgentSpec, DeliveryBudget, DeliveryStatus};

/// 节点种类。Agent 调用 CLI 角色；Verify 执行确定性验证命令；End 表示终态。
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Agent,
    Verify,
    End,
}

/// 边的流转条件。节点执行后按结果匹配出边，决定下一步走向。
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EdgeCondition {
    Always,
    Success,
    Fail,
    VerdictPass,
    VerdictFail,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct GraphNode {
    pub id: String,
    pub kind: NodeKind,
    /// Agent 节点的语义角色(leader/worker/reviewer 或自定义)，用于上下文与证据归类。
    #[serde(default)]
    pub role: Option<String>,
    /// Agent 节点的供应商与模型配置。
    #[serde(default)]
    pub agent: Option<AgentSpec>,
    /// Verify 节点的确定性验证命令。
    #[serde(default)]
    pub command: Option<String>,
    /// End 节点对应的交付终态。
    #[serde(default)]
    pub terminal: Option<DeliveryStatus>,
    /// 画布坐标，仅供前端展示。
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
    pub on: EdgeCondition,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct DeliveryGraph {
    pub entry: String,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

impl GraphNode {
    fn agent_node(id: &str, role: &str, agent: AgentSpec, x: f64, y: f64) -> Self {
        Self {
            id: id.into(),
            kind: NodeKind::Agent,
            role: Some(role.into()),
            agent: Some(agent),
            command: None,
            terminal: None,
            x,
            y,
        }
    }

    fn end_node(id: &str, terminal: DeliveryStatus, x: f64, y: f64) -> Self {
        Self {
            id: id.into(),
            kind: NodeKind::End,
            role: None,
            agent: None,
            command: None,
            terminal: Some(terminal),
            x,
            y,
        }
    }

    fn verify_node(id: &str, command: String, x: f64, y: f64) -> Self {
        Self {
            id: id.into(),
            kind: NodeKind::Verify,
            role: Some("verification".into()),
            agent: None,
            command: Some(command),
            terminal: None,
            x,
            y,
        }
    }
}

fn edge(from: &str, to: &str, on: EdgeCondition) -> GraphEdge {
    GraphEdge {
        from: from.into(),
        to: to.into(),
        on,
    }
}

/// Read-only IPC projection of the topology pinned at publication.
pub fn team_graph(design: &crate::delivery::team::TeamDesign) -> Result<DeliveryGraph,String> {
    use crate::delivery::team::Role;
    let leader=design.nodes.iter().find(|n| n.role==Role::Leader).ok_or("团队缺少主节点")?;
    let reviewer=design.nodes.iter().find(|n| n.role==Role::Reviewer).ok_or("团队缺少审核节点")?;
    let mut nodes=Vec::new();
    let mut edges=Vec::new();
    // The colon namespace cannot occur in a user node ID.
    let verify=":verification";
    let passed=":passed";
    let failed=":failed";
    for n in &design.nodes {
        let role=match n.role {Role::Leader=>"leader",Role::Reviewer=>"reviewer",Role::Worker=>"worker"};
        nodes.push(GraphNode::agent_node(&n.id,role,n.agent.clone(),n.x,n.y));
        edges.push(edge(&n.id,failed,EdgeCondition::Fail));
    }
    let command=design.verification_command.as_deref().map(str::trim).filter(|s|!s.is_empty());
    for e in &design.edges {
        let to=if command.is_some() && e.to==reviewer.id {verify} else {&e.to};
        edges.push(edge(&e.from,to,EdgeCondition::Success));
    }
    if let Some(command)=command{
        nodes.push(GraphNode::verify_node(verify,command.into(),reviewer.x-100.,reviewer.y-100.));
        edges.push(edge(verify,&reviewer.id,EdgeCondition::Success));
        edges.push(edge(verify,failed,EdgeCondition::Fail));
    }
    nodes.push(GraphNode::end_node(passed,DeliveryStatus::Passed,reviewer.x+230.,reviewer.y));
    nodes.push(GraphNode::end_node(failed,DeliveryStatus::Failed,reviewer.x+230.,reviewer.y+140.));
    edges.push(edge(&reviewer.id,passed,EdgeCondition::VerdictPass));
    edges.push(edge(&reviewer.id,failed,EdgeCondition::VerdictFail));
    Ok(DeliveryGraph{entry:leader.id.clone(),nodes,edges})
}

/// 生成与现有线性流水线行为等价的默认图。
///
/// 拓扑：Leader → Worker → (Verify) → Reviewer → 终态；
/// 失败经回边返工到 Worker，返工上限由预算 `max_attempts` 在运行时强制，
/// 预算检查点(token/费用)由执行引擎在每个 Agent 节点后内置检查，不画成显式边。
pub fn default_graph(
    leader: AgentSpec,
    worker: AgentSpec,
    reviewer: AgentSpec,
    verification_command: Option<String>,
) -> DeliveryGraph {
    let mut nodes = vec![
        GraphNode::agent_node("leader", "leader", leader, 0.0, 0.0),
        GraphNode::agent_node("worker", "worker", worker, 220.0, 0.0),
        GraphNode::end_node("end_passed", DeliveryStatus::Passed, 900.0, 0.0),
        GraphNode::end_node("end_failed", DeliveryStatus::Failed, 900.0, 160.0),
    ];
    let mut edges = vec![
        edge("leader", "worker", EdgeCondition::Success),
        edge("leader", "end_failed", EdgeCondition::Fail),
        edge("worker", "worker", EdgeCondition::Fail),
    ];

    // Worker 成功后的去向：有验证命令则先进 Verify，否则直接进 Reviewer。
    let after_worker = if verification_command.is_some() {
        "verify"
    } else {
        "reviewer"
    };
    edges.push(edge("worker", after_worker, EdgeCondition::Success));

    if let Some(command) = verification_command {
        nodes.push(GraphNode::verify_node("verify", command, 440.0, 0.0));
        edges.push(edge("verify", "reviewer", EdgeCondition::Success));
        edges.push(edge("verify", "worker", EdgeCondition::Fail));
    }

    nodes.push(GraphNode::agent_node("reviewer", "reviewer", reviewer, 660.0, 0.0));
    edges.push(edge("reviewer", "end_passed", EdgeCondition::VerdictPass));
    edges.push(edge("reviewer", "worker", EdgeCondition::VerdictFail));
    edges.push(edge("reviewer", "worker", EdgeCondition::Fail));

    DeliveryGraph {
        entry: "leader".into(),
        nodes,
        edges,
    }
}

/// 静态校验可运行图。任何非法结构都拒绝，错误信息面向用户、全中文。
///
/// 校验项：
/// 1. 入口存在；2. 节点 id 唯一；3. 边端点存在；4. 至少一个终态；
/// 5. 所有节点自入口可达(无孤立子图)；6. 所有节点都能到达某终态(无死路/无出口死循环)；
/// 7. 存在环时必须配置返工上限护栏(max_attempts >= 1)。
pub fn validate(graph: &DeliveryGraph, budget: &DeliveryBudget) -> Result<(), String> {
    let mut index: HashMap<&str, &GraphNode> = HashMap::new();
    for node in &graph.nodes {
        if index.insert(node.id.as_str(), node).is_some() {
            return Err(format!("节点 id 重复：{}", node.id));
        }
    }
    if !index.contains_key(graph.entry.as_str()) {
        return Err(format!("入口节点不存在：{}", graph.entry));
    }

    let mut forward: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut backward: HashMap<&str, Vec<&str>> = HashMap::new();
    for e in &graph.edges {
        if !index.contains_key(e.from.as_str()) {
            return Err(format!("边的起点不存在：{}", e.from));
        }
        if !index.contains_key(e.to.as_str()) {
            return Err(format!("边的终点不存在：{}", e.to));
        }
        forward.entry(e.from.as_str()).or_default().push(e.to.as_str());
        backward.entry(e.to.as_str()).or_default().push(e.from.as_str());
    }

    let terminals: Vec<&str> = graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::End)
        .map(|n| n.id.as_str())
        .collect();
    if terminals.is_empty() {
        return Err("图中缺少终态(End)节点".into());
    }

    // 入口可达性：所有节点都必须能从入口到达，避免存在永不执行的孤立子图。
    let reachable = bfs(&forward, &[graph.entry.as_str()]);
    for node in &graph.nodes {
        if !reachable.contains(node.id.as_str()) {
            return Err(format!("节点自入口不可达：{}", node.id));
        }
    }

    // 终态可达性：从所有终态反向遍历，任何无法到达终态的节点都是陷阱(死路或无出口死循环)。
    let can_finish = bfs(&backward, &terminals);
    for node in &graph.nodes {
        if !can_finish.contains(node.id.as_str()) {
            return Err(format!("节点无法到达任何终态(死路或无出口死循环)：{}", node.id));
        }
    }

    // 环护栏：存在环时必须配置有限返工上限，避免无限消耗额度。
    if has_cycle(graph, &forward) && budget.max_attempts < 1 {
        return Err("图存在回环，必须配置返工上限(max_attempts ≥ 1)作为预算护栏".into());
    }

    Ok(())
}

/// 从若干起点沿邻接表遍历，返回可达节点集合。
fn bfs<'a>(adj: &HashMap<&'a str, Vec<&'a str>>, starts: &[&'a str]) -> HashSet<&'a str> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut queue: VecDeque<&str> = VecDeque::new();
    for s in starts {
        if seen.insert(*s) {
            queue.push_back(*s);
        }
    }
    while let Some(cur) = queue.pop_front() {
        if let Some(nexts) = adj.get(cur) {
            for n in nexts {
                if seen.insert(*n) {
                    queue.push_back(*n);
                }
            }
        }
    }
    seen
}

/// 三色 DFS 检测有向环：发现指向"访问中"节点的回边即存在环。
fn has_cycle(graph: &DeliveryGraph, forward: &HashMap<&str, Vec<&str>>) -> bool {
    #[derive(Clone, Copy, PartialEq)]
    enum Color {
        White,
        Gray,
        Black,
    }
    let mut color: HashMap<&str, Color> = graph
        .nodes
        .iter()
        .map(|n| (n.id.as_str(), Color::White))
        .collect();

    fn dfs<'a>(
        node: &'a str,
        forward: &HashMap<&'a str, Vec<&'a str>>,
        color: &mut HashMap<&'a str, Color>,
    ) -> bool {
        color.insert(node, Color::Gray);
        if let Some(nexts) = forward.get(node) {
            for next in nexts {
                match color.get(next).copied().unwrap_or(Color::White) {
                    Color::Gray => return true,
                    Color::White => {
                        if dfs(next, forward, color) {
                            return true;
                        }
                    }
                    Color::Black => {}
                }
            }
        }
        color.insert(node, Color::Black);
        false
    }

    let entry = graph.entry.as_str();
    dfs(entry, forward, &mut color)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(tool: &str) -> AgentSpec {
        AgentSpec {
            tool: tool.into(),
            provider_id: format!("{tool}-1"),
            model: None,
            instructions: String::new(),
            input_price_per_million: 0.0,
            output_price_per_million: 0.0,
        }
    }

    fn budget(max_attempts: u32) -> DeliveryBudget {
        DeliveryBudget {
            max_tokens: Some(100_000),
            max_cost_usd: Some(1.0),
            max_attempts,
            stage_timeout_secs: 240,
        }
    }

    fn sample() -> DeliveryGraph {
        default_graph(
            spec("claude"),
            spec("claude"),
            spec("claude"),
            Some("cargo test".into()),
        )
    }

    #[test]
    fn default_graph_with_verification_is_valid() {
        let g = sample();
        assert!(validate(&g, &budget(2)).is_ok());
        assert_eq!(g.entry, "leader");
        assert!(g.nodes.iter().any(|n| n.id == "verify"));
    }

    #[test]
    fn default_graph_without_verification_skips_verify_node() {
        let g = default_graph(spec("claude"), spec("claude"), spec("claude"), None);
        assert!(validate(&g, &budget(2)).is_ok());
        assert!(!g.nodes.iter().any(|n| n.id == "verify"));
        // Worker 成功应直接进入 Reviewer。
        assert!(g
            .edges
            .iter()
            .any(|e| e.from == "worker" && e.to == "reviewer" && e.on == EdgeCondition::Success));
    }

    #[test]
    fn rejects_missing_entry() {
        let mut g = sample();
        g.entry = "ghost".into();
        assert!(validate(&g, &budget(2)).unwrap_err().contains("入口节点不存在"));
    }

    #[test]
    fn rejects_duplicate_node_id() {
        let mut g = sample();
        let dup = g.nodes[0].clone();
        g.nodes.push(dup);
        assert!(validate(&g, &budget(2)).unwrap_err().contains("节点 id 重复"));
    }

    #[test]
    fn rejects_edge_to_unknown_node() {
        let mut g = sample();
        g.edges.push(edge("worker", "ghost", EdgeCondition::Success));
        assert!(validate(&g, &budget(2)).unwrap_err().contains("边的终点不存在"));
    }

    #[test]
    fn rejects_graph_without_terminal() {
        let mut g = sample();
        g.nodes.retain(|n| n.kind != NodeKind::End);
        // 同步移除指向已删除终态的边，确保走到"缺少终态"这一校验项。
        let ids: HashSet<String> = g.nodes.iter().map(|n| n.id.clone()).collect();
        g.edges.retain(|e| ids.contains(&e.from) && ids.contains(&e.to));
        assert!(validate(&g, &budget(2)).unwrap_err().contains("缺少终态"));
    }

    #[test]
    fn rejects_unreachable_isolated_node() {
        let mut g = sample();
        g.nodes.push(GraphNode::end_node("orphan", DeliveryStatus::Failed, 0.0, 0.0));
        assert!(validate(&g, &budget(2)).unwrap_err().contains("自入口不可达"));
    }

    #[test]
    fn rejects_dead_end_trap() {
        // 构造一个能自入口到达、但无法到达任何终态的陷阱节点。
        let mut g = sample();
        g.nodes.push(GraphNode::agent_node("trap", "worker", spec("claude"), 0.0, 0.0));
        g.edges.push(edge("leader", "trap", EdgeCondition::Fail));
        assert!(validate(&g, &budget(2))
            .unwrap_err()
            .contains("无法到达任何终态"));
    }

    #[test]
    fn rejects_cycle_without_budget_guard() {
        let g = sample(); // 默认图含返工回环
        assert!(validate(&g, &budget(0)).unwrap_err().contains("预算护栏"));
    }

    #[test]
    fn acyclic_pipeline_needs_no_attempt_guard() {
        // 纯线性无环图：Leader → End，无返工环，不应要求 max_attempts。
        let g = DeliveryGraph {
            entry: "leader".into(),
            nodes: vec![
                GraphNode::agent_node("leader", "leader", spec("claude"), 0.0, 0.0),
                GraphNode::end_node("end_passed", DeliveryStatus::Passed, 100.0, 0.0),
            ],
            edges: vec![edge("leader", "end_passed", EdgeCondition::Success)],
        };
        assert!(validate(&g, &budget(0)).is_ok());
    }
}

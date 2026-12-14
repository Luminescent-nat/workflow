//! Read-only, offline checks. Never execute a project script or return credentials.
use super::*;

#[derive(Serialize)]
pub struct Preflight {
    pub checks: Vec<NodeCheck>,
    pub commands: Vec<String>,
    pub windows_codex_worker: bool,
}

#[derive(Serialize)]
pub struct NodeCheck {
    pub node_id: String,
    pub issue: Option<&'static str>,
}

pub(super) fn executable(tool: &str) -> bool {
    if !matches!(tool, "claude" | "codex" | "kimi") { return false; }
    let Some(paths) = std::env::var_os("PATH") else { return false };
    std::env::split_paths(&paths).filter(|dir| dir.is_absolute()).any(|dir| {
        if cfg!(windows) {
            ["exe", "cmd", "bat"].iter().any(|ext| dir.join(format!("{tool}.{ext}")).is_file())
        } else { dir.join(tool).is_file() }
    })
}

fn issue(node: &TeamNode, root: &Path, providers: &[Provider]) -> Option<&'static str> {
    if workspace_scope(root, &node.directory).is_err() || (node.role != Role::Worker && !node.directory.is_empty()) {
        return Some("directory");
    }
    if let Some(spec) = &node.external {
        return check_external(node, spec).err().map(|_| "external");
    }
    let agent = &node.agent;
    if !executable(&agent.tool) { return Some("missing"); }
    if agent.provider_id == local::ID {
        if local::LocalProfile::load(&agent.tool, agent.model.as_deref()).is_err() { return Some("profile"); }
    } else if validate_agent(agent, providers).is_err() { return Some("provider"); }
    None
}

fn suggested_commands(root: &Path) -> Vec<String> {
    let mut commands = Vec::new();
    let manifest = root.join("package.json");
    if fs::symlink_metadata(&manifest).is_ok_and(|m| m.is_file() && m.len() < 1_000_000) {
        if let Ok(pkg) = util::read_json(&manifest) {
            for (script, cmd) in [("test", "npm test"), ("build", "npm run build")] {
                if pkg["scripts"][script].as_str().is_some_and(|s| !s.trim().is_empty()) {
                    commands.push(cmd.into());
                }
            }
        }
    }
    if root.join("Cargo.toml").is_file() { commands.push("cargo test".into()); }
    if root.join("src-tauri/Cargo.toml").is_file() { commands.push("cargo test --manifest-path src-tauri/Cargo.toml".into()); }
    commands
}

pub fn inspect(workspace: &Workspace, design: &TeamDesign, providers: &[Provider]) -> Result<Preflight, String> {
    design.validate()?;
    let root = canonical_workspace(Path::new(&workspace.project_path))?;
    let checks = design.nodes.iter().map(|n| NodeCheck {
        node_id: n.id.clone(), issue: issue(n, &root, providers),
    }).collect();
    Ok(Preflight {
        checks, commands: suggested_commands(&root),
        windows_codex_worker: cfg!(windows) && design.workers().any(|n| n.agent.tool == "codex"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn command_suggestions_never_copy_or_run_scripts() {
        let (base, run) = super::super::super::tests::test_run();
        let root = Path::new(&run.workspace_path);
        fs::write(root.join("package.json"), r#"{"scripts":{"test":"touch injected","secret":"never surface"}}"#).unwrap();
        fs::write(root.join("Cargo.toml"), "").unwrap();
        assert_eq!(suggested_commands(root), vec!["npm test", "cargo test"]);
        assert!(!root.join("injected").exists());
        fs::remove_dir_all(base).unwrap();
    }
}

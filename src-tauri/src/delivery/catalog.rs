//! Read-only model discovery. CLI output and provider responses stay in the backend.
use super::{capture_process, cli_command};
use crate::{paths, providers::Provider};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Debug, Serialize)]
pub struct ModelOption {
    pub id: String,
    pub name: String,
}

#[derive(Serialize)]
pub struct ModelCatalog {
    pub models: Vec<ModelOption>,
    pub source: &'static str,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ModelProfile {
    pub tool: String,
    pub provider_id: String,
    pub model: String,
    #[serde(default)]
    pub display_name: String,
    pub skills: String,
    pub input_price_per_million: Option<f64>,
    pub output_price_per_million: Option<f64>,
}

impl ModelProfile {
    pub fn same_model(&self, other: &Self) -> bool {
        self.tool == other.tool
            && self.provider_id == other.provider_id
            && self.model == other.model
    }
    pub fn validate(&self) -> Result<(), String> {
        if !matches!(self.tool.as_str(), "claude" | "codex" | "kimi" | "external")
            || self.provider_id.trim().is_empty()
            || self.provider_id.len() > 4096
            || self.model.trim().is_empty()
            || self.model.len() > 512
            || self.display_name.len() > 512
            || self.skills.chars().count() > 500
            || [self.input_price_per_million, self.output_price_per_million]
                .into_iter()
                .flatten()
                .any(|v| !v.is_finite() || v <= 0.0)
        {
            return Err("模型资料无效，单价请填正数或留空".into());
        }
        Ok(())
    }
}

fn option(id: &str, name: Option<&str>) -> Option<ModelOption> {
    let id = id.trim();
    if id.is_empty() || id.len() > 512 || id.chars().any(char::is_control) {
        return None;
    }
    let label = name
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
        .unwrap_or(id);
    Some(ModelOption {
        id: id.into(),
        name: label.into(),
    })
}

fn catalog(mut models: Vec<ModelOption>, source: &'static str) -> ModelCatalog {
    let mut ids = HashSet::new();
    models.retain(|m| ids.insert(m.id.clone()));
    ModelCatalog { models, source }
}

fn codex_models(raw: &Value) -> Result<Vec<ModelOption>, String> {
    Ok(raw["models"]
        .as_array()
        .ok_or("Codex 模型目录格式无效")?
        .iter()
        .filter(|m| m["visibility"].as_str().unwrap_or("list") == "list")
        .filter_map(|m| option(m["slug"].as_str()?, m["display_name"].as_str()))
        .collect())
}

fn claude_models(stdout: &str) -> Result<Vec<ModelOption>, String> {
    let reply = stdout
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|v| {
            v["type"] == "control_response"
                && v["response"]["request_id"] == "model-menu"
                && v["response"]["subtype"] == "success"
        })
        .ok_or("Claude Code 未返回模型菜单")?;
    Ok(reply["response"]["response"]["models"]
        .as_array()
        .ok_or("Claude Code 模型菜单格式无效")?
        .iter()
        .filter(|m| m["value"] != "default")
        .filter_map(|m| option(m["value"].as_str()?, m["displayName"].as_str()))
        .collect())
}

fn kimi_models(raw: &str) -> Result<Vec<ModelOption>, String> {
    let doc = raw
        .parse::<toml_edit::DocumentMut>()
        .map_err(|_| "Kimi 配置格式无效")?;
    Ok(doc
        .get("models")
        .and_then(|v| v.as_table_like())
        .into_iter()
        .flat_map(|t| t.iter())
        .filter_map(|(alias, v)| option(alias, v.get("model").and_then(|m| m.as_str())))
        .collect())
}

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Result<Self, String> {
        let path = std::env::temp_dir().join(format!("auto-flows-menu-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).map_err(|_| "无法创建模型目录查询环境")?;
        Ok(Self(path))
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn local_claude(scratch: &Path) -> Result<Vec<ModelOption>, String> {
    let home = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(paths::claude_dir);
    let isolated = scratch.join("claude");
    fs::create_dir(&isolated).map_err(|_| "无法创建模型目录查询环境")?;
    let settings =
        crate::util::read_json(&home.join("settings.json")).map_err(|_| "Claude 本机配置不可读")?;
    let mut snapshot = serde_json::Map::new();
    for field in [
        "model",
        "availableModels",
        "modelOverrides",
        "modelSettings",
    ] {
        if let Some(value) = settings.get(field) {
            snapshot.insert(field.into(), value.clone());
        }
    }
    let env = settings["env"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| {
            k.starts_with("ANTHROPIC_")
                || k.starts_with("CLAUDE_CODE_SUBAGENT_MODEL")
                || k.starts_with("ANTHROPIC_CUSTOM_MODEL")
                || k.starts_with("CLAUDE_CODE_USE_")
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    snapshot.insert("env".into(), Value::Object(env));
    crate::util::write_json(&isolated.join("settings.json"), &Value::Object(snapshot))?;
    let credential = home.join(".credentials.json");
    if credential.is_file() {
        fs::copy(credential, isolated.join(".credentials.json"))
            .map_err(|_| "无法读取 Claude 文件登录")?;
    }
    let args = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--safe-mode",
        "--strict-mcp-config",
        "--no-session-persistence",
        "--tools",
        "",
        "--setting-sources",
        "user",
    ]
    .map(str::to_owned);
    let mut cmd = cli_command("claude", &args);
    cmd.current_dir(scratch).env("CLAUDE_CONFIG_DIR", &isolated);
    let request = r#"{"type":"control_request","request_id":"model-menu","request":{"subtype":"initialize"}}"#;
    let (out, _, _) = capture_process(cmd, 12, Some(format!("{request}\n")));
    if !out.success {
        return Err("Claude Code 模型菜单不可用".into());
    }
    claude_models(&out.stdout)
}

pub fn local(tool: &str) -> Result<ModelCatalog, String> {
    if tool == "kimi" {
        let config = fs::read_to_string(paths::kimi_config_toml())
            .map_err(|_| "无法读取 Kimi 本机模型配置")?;
        return Ok(catalog(kimi_models(&config)?, "cli"));
    }
    let scratch = Scratch::new()?;
    match tool {
        "claude" => Ok(catalog(local_claude(&scratch.0)?, "cli")),
        "codex" => {
            let mut cmd = cli_command("codex", &["debug".into(), "models".into()]);
            cmd.current_dir(&scratch.0);
            let (out, _, _) = capture_process(cmd, 12, None);
            if !out.success {
                return Err("Codex 模型目录不可用".into());
            }
            let raw = serde_json::from_str(&out.stdout).map_err(|_| "Codex 模型目录格式无效")?;
            Ok(catalog(codex_models(&raw)?, "cli"))
        }
        _ => Err("此 CLI 需要手动添加模型".into()),
    }
}

pub async fn provider(p: &Provider) -> Result<ModelCatalog, String> {
    let base = match (p.tool.as_str(), p.base_url.trim()) {
        ("kimi", "") => crate::providers::KIMI_DEFAULT_BASE_URL,
        (_, "") => return Err("供应商缺少地址".into()),
        (_, url) => url,
    };
    let mut endpoint = crate::models_endpoint(base);
    let direct = format!("{}/models", base.trim_end_matches('/'));
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "模型目录连接失败")?;
    let mut models = Vec::new();
    let mut cursors = HashSet::new();
    let mut after = None::<String>;
    let mut bearer = p.tool != "claude";
    for _ in 0..100 {
        let mut req = client.get(&endpoint);
        if p.tool == "claude" {
            req = req.header("anthropic-version", "2023-06-01");
        }
        if !p.key.is_empty() {
            req = if bearer {
                req.bearer_auth(&p.key)
            } else {
                req.header("x-api-key", &p.key)
            };
        }
        if let Some(id) = &after {
            req = req.query(&[(
                if p.tool == "claude" {
                    "after_id"
                } else {
                    "after"
                },
                id,
            )]);
        }
        let mut res = req.send().await.map_err(|_| "无法连接供应商的模型目录")?;
        if after.is_none() && res.status().as_u16() == 404 && endpoint != direct {
            endpoint = direct.clone();
            continue;
        }
        if !bearer && !p.key.is_empty() && matches!(res.status().as_u16(), 401 | 403) {
            bearer = true;
            continue;
        }
        if !res.status().is_success() {
            return Err(format!("供应商模型目录 HTTP {}", res.status().as_u16()));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(|_| "读取模型目录失败")? {
            if bytes.len() + chunk.len() > 4_000_000 {
                return Err("供应商目录超出读取范围".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        let raw: Value = serde_json::from_slice(&bytes).map_err(|_| "供应商模型目录格式无效")?;
        for m in raw["data"].as_array().ok_or("供应商缺少模型列表")? {
            if let Some(item) = m["id"]
                .as_str()
                .and_then(|id| option(id, m["display_name"].as_str().or(m["name"].as_str())))
            {
                models.push(item);
            }
        }
        if raw["has_more"] != true {
            return Ok(catalog(models, "provider"));
        }
        let next = raw["last_id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("供应商未返回完整目录游标")?;
        if !cursors.insert(next.to_owned()) {
            return Err("供应商目录游标重复".into());
        }
        after = Some(next.into());
    }
    Err("供应商目录超出分页范围".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn menus_preserve_selectable_ids_and_human_labels() {
        let response = serde_json::json!({"type":"control_response","response":{"request_id":"model-menu","subtype":"success",
            "response":{"models":[{"value":"default","displayName":"Default"},{"value":"sonnet","displayName":"My frontend model"},{"value":"sonnet","displayName":"Duplicate"}]}}});
        let models = catalog(claude_models(&response.to_string()).unwrap(), "cli").models;
        assert_eq!(models.len(), 1);
        assert_eq!(
            (&*models[0].id, &*models[0].name),
            ("sonnet", "My frontend model")
        );
        let c=codex_models(&serde_json::json!({"models":[{"slug":"show","visibility":"list"},{"slug":"internal","visibility":"hide"}]})).unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].id, "show");
        let k = kimi_models("[models.a]\nmodel='same'\n[models.b]\nmodel='same'").unwrap();
        assert_eq!(k.len(), 2);
        assert_eq!(k[0].id, "a");
        assert_eq!(k[1].id, "b");
    }

    #[test]
    fn paginated_provider_menu_only_reads_metadata() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            for (page, id) in ["a", "b"].into_iter().enumerate() {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut bytes = Vec::new();
                let mut buf = [0; 512];
                while !bytes.windows(4).any(|s| s == b"\r\n\r\n") {
                    let n = stream.read(&mut buf).unwrap();
                    assert!(n > 0);
                    bytes.extend_from_slice(&buf[..n]);
                }
                let req = String::from_utf8_lossy(&bytes).to_lowercase();
                let uri = if page == 0 {
                    "/v1/models"
                } else {
                    "/v1/models?after_id=a"
                };
                assert!(req.starts_with(&format!("get {uri} http")));
                assert!(req.contains("x-api-key: fixture-only"));
                let body = serde_json::json!({"data":[{"id":id}],"has_more":page==0,"last_id":id})
                    .to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
                .unwrap();
            }
        });
        let p = Provider {
            id: "p".into(),
            tool: "claude".into(),
            base_url: base,
            key: "fixture-only".into(),
            name: "test".into(),
            model: None,
            wire_api: None,
            active: false,
        };
        let menu = tauri::async_runtime::block_on(provider(&p)).unwrap();
        server.join().unwrap();
        assert_eq!(menu.models.len(), 2);
        assert_eq!(menu.models[1].id, "b");
    }

    #[test]
    #[ignore = "requires installed and configured CLIs; metadata only"]
    fn installed_model_menus() {
        for tool in ["claude", "codex", "kimi"] {
            let menu = local(tool).unwrap();
            assert!(!menu.models.is_empty(), "{tool} menu empty");
            println!("{tool} {}", serde_json::to_string(&menu).unwrap());
        }
    }
}

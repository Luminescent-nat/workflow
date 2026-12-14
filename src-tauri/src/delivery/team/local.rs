//! Snapshot the credential and model entries selected by a local CLI. Do not
//! copy project trust, hooks, plugins, sessions or unrelated provider keys.
use super::*;
use crate::paths;
use toml_edit::{DocumentMut, Item, Table};

pub(crate) const ID: &str = "@local";
pub(super) struct LocalProfile {
    pub model: Option<String>,
    files: Vec<(PathBuf, Vec<u8>)>,
    pub secrets: Vec<String>,
}

fn json(path: &Path) -> Result<Value, String> {
    util::read_json(path).map_err(|_| format!("无法读取本机配置 {}", path.display()))
}
fn toml(path: &Path) -> Result<DocumentMut, String> {
    if !path.exists() {
        return Ok(DocumentMut::new());
    }
    fs::read_to_string(path)
        .map_err(|e| e.to_string())?
        .parse()
        .map_err(|_| format!("无法解析本机配置 {}", path.display()))
}
fn config_home(var: &str, default: PathBuf) -> PathBuf {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or(default)
}
fn secrets(value: &Value, out: &mut Vec<String>) {
    if let Some(obj) = value.as_object() {
        for (k, v) in obj {
            let k = k.to_ascii_lowercase();
            if k.contains("token") || k.contains("api_key") || k.contains("apikey") {
                if let Some(s) = v.as_str().filter(|s| !s.is_empty()) {
                    out.push(s.into());
                }
            }
            secrets(v, out);
        }
    }
}

impl LocalProfile {
    pub fn load(tool: &str, model: Option<&str>) -> Result<Self, String> {
        let mut profile = Self {
            model: model.filter(|s| !s.trim().is_empty()).map(str::to_owned),
            files: Vec::new(),
            secrets: Vec::new(),
        };
        match tool {
            "claude" => profile.claude(&config_home("CLAUDE_CONFIG_DIR", paths::claude_dir()))?,
            "codex" => profile.codex(&config_home("CODEX_HOME", paths::codex_dir()))?,
            "kimi" => profile.kimi(&paths::kimi_dir())?,
            _ => return Err("不支持的本机配置类型".into()),
        }
        Ok(profile)
    }
    fn write_json(&mut self, name: &str, v: Value) -> Result<(), String> {
        secrets(&v, &mut self.secrets);
        self.files.push((
            name.into(),
            serde_json::to_vec(&v).map_err(|e| e.to_string())?,
        ));
        Ok(())
    }
    fn claude(&mut self, root: &Path) -> Result<(), String> {
        let settings = json(&root.join("settings.json"))?;
        let mut env = serde_json::Map::new();
        for (k, v) in settings["env"].as_object().into_iter().flatten() {
            if k.starts_with("ANTHROPIC_") && v.is_string() {
                env.insert(k.clone(), v.clone());
            }
        }
        for name in [
            "ANTHROPIC_BASE_URL",
            "ANTHROPIC_MODEL",
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
        ] {
            if let Ok(v) = std::env::var(name) {
                if !v.is_empty() {
                    env.insert(name.into(), v.into());
                }
            }
        }
        let has_key = ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"]
            .iter()
            .any(|k| {
                env.get(*k)
                    .and_then(Value::as_str)
                    .is_some_and(|v| !v.is_empty())
            });
        if !has_key {
            let auth = json(&root.join(".credentials.json"))?;
            if !auth["claudeAiOauth"]["accessToken"].is_string() {
                return Err("Claude Code 未找到本机 API Key 或文件登录配置".into());
            }
            self.write_json(".credentials.json", auth)?;
        }
        self.model = self.model.take().or_else(|| {
            env.get("ANTHROPIC_MODEL")
                .and_then(Value::as_str)
                .or(settings["model"].as_str())
                .map(str::to_string)
        });
        let mut selected = serde_json::json!({"env":env});
        for field in ["availableModels", "modelOverrides"] {
            if let Some(value) = settings.get(field) {
                selected[field] = value.clone();
            }
        }
        if let Some(model) = &self.model {
            selected["model"] = model.clone().into();
        }
        self.write_json("settings.json", selected)
    }
    fn codex(&mut self, root: &Path) -> Result<(), String> {
        let source = toml(&root.join("config.toml"))?;
        let mut cfg = DocumentMut::new();
        if let Some(path) = source.get("model_catalog_json").and_then(Item::as_str) {
            // The executable resolves catalogs relative to its own home. Snapshot
            // custom metadata alongside the node config so selected models keep it.
            let source_path = root.join(path);
            let bytes = fs::read(&source_path).map_err(|_| "无法读取 Codex 自定义模型目录")?;
            self.files.push(("model-catalog.json".into(), bytes));
            cfg["model_catalog_json"] = toml_edit::value("model-catalog.json");
        }
        self.model = self.model.take().or_else(|| {
            source
                .get("model")
                .and_then(Item::as_str)
                .map(str::to_string)
        });
        if let Some(mode) = source
            .get("windows")
            .and_then(|w| w.get("sandbox"))
            .and_then(Item::as_str)
        {
            if matches!(mode, "elevated" | "unelevated") {
                cfg["windows"]["sandbox"] = toml_edit::value(mode);
            }
        }
        let auth = json(&root.join("auth.json"))?;
        if auth["tokens"]["access_token"].as_str().is_none()
            && !auth["OPENAI_API_KEY"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
            && std::env::var("OPENAI_API_KEY")
                .unwrap_or_default()
                .is_empty()
            && !source.get("model_provider").is_some()
        {
            return Err("Codex 未找到本机登录或 API Key".into());
        }
        if let Some(name) = source.get("model_provider").and_then(Item::as_str) {
            cfg["model_provider"] = toml_edit::value(name);
            if let Some(entry) = source.get("model_providers").and_then(|p| p.get(name)) {
                let mut selected = Table::new();
                let mut safe = Table::new();
                for k in [
                    "name",
                    "base_url",
                    "wire_api",
                    "requires_openai_auth",
                    "env_key",
                    "experimental_bearer_token",
                    "supports_websockets",
                    "query_params",
                    "http_headers",
                    "env_http_headers",
                ] {
                    if let Some(v) = entry.get(k) {
                        safe.insert(k, v.clone());
                    }
                }
                if let Some(var) = safe.get("env_key").and_then(Item::as_str) {
                    if let Ok(k) = std::env::var(var) {
                        self.secrets.push(k);
                    }
                }
                if let Some(k) = safe.get("experimental_bearer_token").and_then(Item::as_str) {
                    self.secrets.push(k.to_string());
                }
                for field in ["http_headers", "env_http_headers"] {
                    if let Some(tbl) = safe.get(field).and_then(Item::as_table_like) {
                        for (_, v) in tbl.iter() {
                            if let Some(s) = v.as_str() {
                                if field == "env_http_headers" {
                                    if let Ok(k) = std::env::var(s) {
                                        self.secrets.push(k);
                                    }
                                } else {
                                    self.secrets.push(s.to_string());
                                    if let Some(k) = s.strip_prefix("Bearer ") {
                                        self.secrets.push(k.to_string());
                                    }
                                }
                            }
                        }
                    }
                }
                selected.insert(name, Item::Table(safe));
                cfg["model_providers"] = Item::Table(selected);
            }
        }
        if let Some(model) = &self.model {
            cfg["model"] = toml_edit::value(model);
        }
        cfg["cli_auth_credentials_store"] = toml_edit::value("file");
        self.files
            .push(("config.toml".into(), cfg.to_string().into_bytes()));
        if let Ok(k) = std::env::var("OPENAI_API_KEY") {
            if !k.is_empty() {
                self.secrets.push(k);
            }
        }
        if !auth.is_null() {
            self.write_json("auth.json", auth)?;
        }
        Ok(())
    }
    fn kimi(&mut self, root: &Path) -> Result<(), String> {
        let source = toml(&root.join("config.toml"))?;
        let alias = self
            .model
            .as_deref()
            .or_else(|| source.get("default_model").and_then(Item::as_str))
            .ok_or("Kimi Code 缺少默认模型")?;
        let models = source
            .get("models")
            .and_then(Item::as_table_like)
            .ok_or("Kimi Code 缺少模型")?;
        let (alias, model) = models
            .iter()
            .find(|(k, _)| *k == alias)
            .or_else(|| {
                models
                    .iter()
                    .find(|(_, m)| m.get("model").and_then(Item::as_str) == Some(alias))
            })
            .ok_or("Kimi 本机配置中找不到指定模型")?;
        let name = model
            .get("provider")
            .and_then(Item::as_str)
            .ok_or("Kimi 模型缺少供应商")?;
        let provider = source
            .get("providers")
            .and_then(|p| p.get(name))
            .ok_or("Kimi 供应商不存在")?;
        let key = provider.get("api_key").and_then(Item::as_str).unwrap_or("");
        if !key.is_empty() {
            self.secrets.push(key.to_string());
        }
        if let Some(oauth) = provider.get("oauth") {
            if oauth.get("storage").and_then(Item::as_str) != Some("file") {
                return Err("Kimi 本机登录需要文件凭证存储".into());
            }
            let credential = oauth
                .get("key")
                .and_then(Item::as_str)
                .and_then(|k| k.strip_prefix("oauth/"))
                .ok_or("Kimi 本机凭证标识无效")?;
            validate_id(credential)?;
            let file = format!("credentials/{credential}.json");
            let auth = json(&root.join(&file))?;
            if !auth["access_token"].as_str().is_some_and(|s| !s.is_empty()) {
                return Err("Kimi 本机登录凭证不可用".into());
            }
            self.write_json(&file, auth)?;
        } else if key.is_empty() {
            return Err("Kimi Code 未找到本机 API Key 或登录配置".into());
        }
        let mut cfg = DocumentMut::new();
        cfg["default_model"] = toml_edit::value(alias);
        let mut selected = Table::new();
        selected.insert(name, provider.clone());
        cfg["providers"] = Item::Table(selected);
        let mut selected = Table::new();
        selected.insert(alias, model.clone());
        cfg["models"] = Item::Table(selected);
        self.model = Some(alias.into());
        self.files
            .push(("config.toml".into(), cfg.to_string().into_bytes()));
        for file in ["device_id", "region"] {
            if let Ok(bytes) = fs::read(root.join(file)) {
                self.files.push((file.into(), bytes));
            }
        }
        Ok(())
    }
    pub fn install(&self, home: &Path) -> Result<(), String> {
        for (file, bytes) in &self.files {
            if file == Path::new("config.toml")
                && self
                    .files
                    .iter()
                    .any(|(p, _)| p == Path::new("model-catalog.json"))
            {
                let mut config = std::str::from_utf8(bytes)
                    .map_err(|_| "Codex 配置编码无效")?
                    .parse::<DocumentMut>()
                    .map_err(|_| "Codex 配置格式无效")?;
                config["model_catalog_json"] =
                    toml_edit::value(home.join("model-catalog.json").to_string_lossy().as_ref());
                util::atomic_write(&home.join(file), config.to_string().as_bytes())?;
                continue;
            }
            util::atomic_write(&home.join(file), bytes)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn node_home_preserves_codex_model_catalog_after_source_changes() {
        let root = std::env::temp_dir().join(format!("flow-model-config-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        let metadata = r#"{"models":[{"slug":"fixture-model","visibility":"list"}]}"#;
        fs::write(root.join("catalog.json"), metadata).unwrap();
        fs::write(
            root.join("config.toml"),
            "model_provider='fixture'\nmodel_catalog_json='catalog.json'",
        )
        .unwrap();
        let mut p = LocalProfile {
            model: Some("fixture-model".into()),
            files: Vec::new(),
            secrets: Vec::new(),
        };
        p.codex(&root).unwrap();
        fs::remove_file(root.join("catalog.json")).unwrap();
        let home = root.join("node");
        p.install(&home).unwrap();
        let config = toml(&home.join("config.toml")).unwrap();
        assert_eq!(config["model"].as_str(), Some("fixture-model"));
        let snapshot = PathBuf::from(config["model_catalog_json"].as_str().unwrap());
        assert!(snapshot.starts_with(&home));
        assert_eq!(fs::read_to_string(snapshot).unwrap(), metadata);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn kimi_local_home_contains_only_the_chosen_model_and_credential() {
        let root = std::env::temp_dir().join(format!("team-account-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("credentials")).unwrap();
        fs::write(
            root.join("config.toml"),
            r#"default_model="a"
[models.a]
provider="first"
model="m"
[providers.first]
type="kimi"
[providers.first.oauth]
storage="file"
key="oauth/kimi-code"
[providers.unused]
api_key="unrelated-secret"
"#,
        )
        .unwrap();
        fs::write(
            root.join("credentials/kimi-code.json"),
            r#"{"access_token":"demo-access","refresh_token":"demo-refresh"}"#,
        )
        .unwrap();
        let mut p = LocalProfile {
            model: None,
            files: Vec::new(),
            secrets: Vec::new(),
        };
        p.kimi(&root).unwrap();
        let home = root.join("isolated");
        p.install(&home).unwrap();
        assert!(!fs::read_to_string(home.join("config.toml"))
            .unwrap()
            .contains("unrelated-secret"));
        assert!(p.secrets.contains(&"demo-refresh".to_string()));
        assert_eq!(p.model.as_deref(), Some("a"));
        fs::remove_dir_all(root).unwrap();
    }
}

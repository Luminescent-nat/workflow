//! 功能4:第三方 API 供应商管理与一键切换(仿 cc-switch)。
//! Claude 写入 ~/.claude/settings.json 的 env;Codex 写入 ~/.codex/config.toml + auth.json;
//! Kimi Code 写入 $KIMI_CODE_HOME/config.toml(default_model + providers + models)。
//! 切换前对实时配置文件创建快照,可一键还原。

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{paths, snapshots, util};

#[derive(Serialize, Deserialize, Clone)]
pub struct Provider {
    #[serde(default)]
    pub id: String,
    /// "claude" | "codex" | "kimi"
    pub tool: String,
    pub name: String,
    pub base_url: String,
    pub key: String,
    #[serde(default)]
    pub model: Option<String>,
    /// 仅 Codex:wire_api,默认 "responses"(codex 0.171.x 起已移除 "chat" 支持)
    #[serde(default)]
    pub wire_api: Option<String>,
    #[serde(default)]
    pub active: bool,
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// 由名称生成 Codex provider 标识(附短 id 保证唯一)。
fn slugify(name: &str, id: &str) -> String {
    let mut base = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            base.push(c.to_ascii_lowercase());
        } else if c == ' ' || c == '-' || c == '_' {
            base.push('-');
        }
    }
    let base = base.trim_matches('-').to_string();
    let base = if base.is_empty() { "provider".to_string() } else { base };
    let suffix: String = id.chars().filter(|c| c.is_ascii_alphanumeric()).take(6).collect();
    if suffix.is_empty() {
        base
    } else {
        format!("{}-{}", base, suffix)
    }
}

pub fn list(providers: &[Provider], tool: &str) -> Vec<Provider> {
    providers.iter().filter(|p| p.tool == tool).cloned().collect()
}

/// 新增或更新供应商;若 id 为空则分配新 id。返回落库后的供应商。
pub fn upsert(providers: &mut Vec<Provider>, mut p: Provider) -> Provider {
    if p.id.is_empty() {
        p.id = new_id();
    }
    if let Some(existing) = providers.iter_mut().find(|x| x.id == p.id) {
        *existing = p.clone();
    } else {
        providers.push(p.clone());
    }
    p
}

pub fn delete(providers: &mut Vec<Provider>, id: &str) {
    providers.retain(|p| p.id != id);
}

/// 切换激活供应商:快照实时文件 → 写入 → 更新 active 标记。
pub fn switch(providers: &mut [Provider], data_dir: &Path, id: &str) -> Result<(), String> {
    let p = providers
        .iter()
        .find(|x| x.id == id)
        .cloned()
        .ok_or_else(|| "供应商不存在".to_string())?;

    let files = match p.tool.as_str() {
        "claude" => vec![paths::claude_settings()],
        "codex" => vec![paths::codex_config(), paths::codex_auth()],
        "kimi" => vec![paths::kimi_config_toml()],
        other => return Err(format!("未知工具: {}", other)),
    };
    snapshots::create(
        data_dir,
        &format!("provider:{}", p.tool),
        "auto",
        None,
        "切换供应商前自动快照",
        &files,
    )?;

    match p.tool.as_str() {
        "claude" => write_claude(&p)?,
        "codex" => write_codex(&p)?,
        "kimi" => write_kimi(&p)?,
        other => return Err(format!("未知工具: {}", other)),
    }

    for x in providers.iter_mut() {
        if x.tool == p.tool {
            x.active = x.id == id;
        }
    }
    Ok(())
}

/// 从当前实时配置导入为一个供应商草稿(未落库)。
pub fn import_current(tool: &str) -> Result<Provider, String> {
    match tool {
        "claude" => {
            let v = util::read_json(&paths::claude_settings())?;
            let env = v.get("env");
            let base = env
                .and_then(|e| e.get("ANTHROPIC_BASE_URL"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let key = env
                .and_then(|e| {
                    e.get("ANTHROPIC_AUTH_TOKEN")
                        .or_else(|| e.get("ANTHROPIC_API_KEY"))
                })
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let model = env
                .and_then(|e| e.get("ANTHROPIC_MODEL"))
                .and_then(|x| x.as_str())
                .map(|s| s.to_string());
            Ok(Provider {
                id: new_id(),
                tool: "claude".into(),
                name: "当前 Claude 配置".into(),
                base_url: base,
                key,
                model,
                wire_api: None,
                active: false,
            })
        }
        "codex" => {
            let auth = util::read_json(&paths::codex_auth())?;
            let key = auth
                .get("OPENAI_API_KEY")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let (base, wire, model) = read_codex_active();
            Ok(Provider {
                id: new_id(),
                tool: "codex".into(),
                name: "当前 Codex 配置".into(),
                base_url: base,
                key,
                model,
                wire_api: Some(wire),
                active: false,
            })
        }
        "kimi" => {
            let (base, key, model) = read_kimi_active(&paths::kimi_config_toml());
            Ok(Provider {
                id: new_id(),
                tool: "kimi".into(),
                name: "当前 Kimi 配置".into(),
                base_url: base,
                key,
                model,
                wire_api: None,
                active: false,
            })
        }
        other => Err(format!("未知工具: {}", other)),
    }
}

fn write_claude(p: &Provider) -> Result<(), String> {
    write_claude_to(&paths::claude_settings(), p)
}

pub fn write_claude_to(path: &Path, p: &Provider) -> Result<(), String> {
    let mut root = util::read_json(path)?;
    if !root.is_object() {
        root = serde_json::json!({});
    }
    let mut env = serde_json::Map::new();
    env.insert(
        "ANTHROPIC_BASE_URL".into(),
        serde_json::Value::String(p.base_url.clone()),
    );
    env.insert(
        "ANTHROPIC_AUTH_TOKEN".into(),
        serde_json::Value::String(p.key.clone()),
    );
    if let Some(m) = &p.model {
        if !m.is_empty() {
            env.insert("ANTHROPIC_MODEL".into(), serde_json::Value::String(m.clone()));
        }
    }
    let overlay = serde_json::json!({ "env": serde_json::Value::Object(env) });
    util::deep_merge(&mut root, &overlay);
    util::write_json(path, &root)
}

fn write_codex(p: &Provider) -> Result<(), String> {
    write_codex_to(&paths::codex_config(), &paths::codex_auth(), p)
}

pub fn write_codex_to(cfg_path: &Path, auth_path: &Path, p: &Provider) -> Result<(), String> {
    // auth.json
    let auth = serde_json::json!({ "OPENAI_API_KEY": p.key });
    util::write_json(auth_path, &auth)?;

    // config.toml(定点改,保留用户其它字段)
    let text = std::fs::read_to_string(cfg_path).unwrap_or_default();
    let mut doc = text
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| format!("解析 config.toml 失败: {}", e))?;

    let slug = slugify(&p.name, &p.id);
    let wire = p.wire_api.clone().unwrap_or_else(|| "responses".to_string());

    doc["model_provider"] = toml_edit::value(slug.clone());
    if let Some(m) = &p.model {
        if !m.is_empty() {
            doc["model"] = toml_edit::value(m.clone());
        }
    }

    let mut entry = toml_edit::Table::new();
    entry["name"] = toml_edit::value(p.name.clone());
    entry["base_url"] = toml_edit::value(p.base_url.clone());
    // key 存于 auth.json 的 OPENAI_API_KEY,故用 requires_openai_auth 让 codex 从 auth.json 读取,
    // 而非 env_key(后者要求 key 在进程环境变量里,与 auth.json 不配套)。
    entry["requires_openai_auth"] = toml_edit::value(true);
    entry["wire_api"] = toml_edit::value(wire);

    let mp = doc
        .entry("model_providers")
        .or_insert(toml_edit::Item::Table(toml_edit::Table::new()));
    if let Some(mt) = mp.as_table_mut() {
        mt.set_implicit(true);
        mt.insert(slug.as_str(), toml_edit::Item::Table(entry));
    }

    util::atomic_write(cfg_path, doc.to_string().as_bytes())
}

/// 读取全局 Codex 当前激活供应商的 base_url/wire_api 与顶层 model,导入时保持保真。
fn read_codex_active() -> (String, String, Option<String>) {
    let text = std::fs::read_to_string(paths::codex_config()).unwrap_or_default();
    let Ok(doc) = text.parse::<toml_edit::DocumentMut>() else {
        return (String::new(), "chat".into(), None);
    };
    let model = doc.get("model").and_then(|x| x.as_str()).map(|s| s.to_string());
    let active = doc
        .get("model_provider")
        .and_then(|x| x.as_str())
        .unwrap_or("");
    let entry = doc
        .get("model_providers")
        .and_then(|x| x.as_table())
        .and_then(|t| t.get(active))
        .and_then(|x| x.as_table());
    let base = entry
        .and_then(|e| e.get("base_url"))
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let wire = entry
        .and_then(|e| e.get("wire_api"))
        .and_then(|x| x.as_str())
        .unwrap_or("responses")
        .to_string();
    (base, wire, model)
}

fn write_kimi(p: &Provider) -> Result<(), String> {
    write_kimi_to(&paths::kimi_config_toml(), p)
}

/// Kimi 官方默认网关(base_url 为空时兜底)。
pub(crate) const KIMI_DEFAULT_BASE_URL: &str = "https://api.kimi.com/coding/v1";
/// [models.<alias>] 的必填字段 max_context_size 默认值。
const KIMI_DEFAULT_MAX_CONTEXT: i64 = 262144;

/// 写入 Kimi config.toml:default_model + [providers."<slug>"] + [models."<slug>"]。
/// 定点修改,保留用户其它字段与既有 provider/model 条目。
pub fn write_kimi_to(cfg_path: &Path, p: &Provider) -> Result<(), String> {
    let text = std::fs::read_to_string(cfg_path).unwrap_or_default();
    let mut doc = text
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| format!("解析 config.toml 失败: {}", e))?;

    let slug = slugify(&p.name, &p.id);
    let base_url = if p.base_url.trim().is_empty() {
        KIMI_DEFAULT_BASE_URL.to_string()
    } else {
        p.base_url.clone()
    };
    let model = p
        .model
        .clone()
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| slug.clone());

    doc["default_model"] = toml_edit::value(slug.clone());

    let mut prov = toml_edit::Table::new();
    prov["type"] = toml_edit::value("kimi");
    prov["api_key"] = toml_edit::value(p.key.clone());
    prov["base_url"] = toml_edit::value(base_url);
    let providers = doc
        .entry("providers")
        .or_insert(toml_edit::Item::Table(toml_edit::Table::new()));
    if let Some(t) = providers.as_table_mut() {
        t.set_implicit(true);
        t.insert(slug.as_str(), toml_edit::Item::Table(prov));
    }

    let mut m = toml_edit::Table::new();
    m["provider"] = toml_edit::value(slug.clone());
    m["model"] = toml_edit::value(model);
    m["max_context_size"] = toml_edit::value(KIMI_DEFAULT_MAX_CONTEXT);
    let models = doc
        .entry("models")
        .or_insert(toml_edit::Item::Table(toml_edit::Table::new()));
    if let Some(t) = models.as_table_mut() {
        t.set_implicit(true);
        t.insert(slug.as_str(), toml_edit::Item::Table(m));
    }

    util::atomic_write(cfg_path, doc.to_string().as_bytes())
}

/// 逆向解析 Kimi config.toml:default_model → models[alias] → providers[slug]。
/// 返回 (base_url, api_key, model);文件缺失/字段不全时对应项为空。
fn read_kimi_active(cfg_path: &Path) -> (String, String, Option<String>) {
    let text = std::fs::read_to_string(cfg_path).unwrap_or_default();
    let doc = match text.parse::<toml_edit::DocumentMut>() {
        Ok(d) => d,
        Err(_) => return (String::new(), String::new(), None),
    };
    let alias = doc
        .get("default_model")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let model_entry = doc
        .get("models")
        .and_then(|x| x.as_table())
        .and_then(|t| t.get(alias.as_str()))
        .and_then(|x| x.as_table());
    let slug = model_entry
        .and_then(|m| m.get("provider"))
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let model = model_entry
        .and_then(|m| m.get("model"))
        .and_then(|x| x.as_str())
        .map(|s| s.to_string());
    let prov = doc
        .get("providers")
        .and_then(|x| x.as_table())
        .and_then(|t| t.get(slug.as_str()))
        .and_then(|x| x.as_table());
    let base = prov
        .and_then(|t| t.get("base_url"))
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let key = prov
        .and_then(|t| t.get("api_key"))
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    (base, key, model)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("adc-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn claude_write_merges_and_preserves() {
        let dir = temp_dir();
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"theme":"dark","env":{"FOO":"bar"}}"#).unwrap();
        let p = Provider {
            id: "1".into(),
            tool: "claude".into(),
            name: "t".into(),
            base_url: "https://x/v1".into(),
            key: "sk-1".into(),
            model: Some("claude-3".into()),
            wire_api: None,
            active: false,
        };
        write_claude_to(&path, &p).unwrap();
        let v: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(v["env"]["ANTHROPIC_BASE_URL"], "https://x/v1");
        assert_eq!(v["env"]["ANTHROPIC_AUTH_TOKEN"], "sk-1");
        assert_eq!(v["env"]["ANTHROPIC_MODEL"], "claude-3");
        assert_eq!(v["theme"], "dark"); // 其它字段保留
        assert_eq!(v["env"]["FOO"], "bar"); // 其它 env 保留
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn codex_write_sets_provider_and_auth() {
        let dir = temp_dir();
        let cfg = dir.join("config.toml");
        let auth = dir.join("auth.json");
        std::fs::write(&cfg, "approval_policy = \"on-request\"\n").unwrap();
        let p = Provider {
            id: "abc123".into(),
            tool: "codex".into(),
            name: "My Proxy".into(),
            base_url: "https://prox/v1".into(),
            key: "sk-2".into(),
            model: Some("gpt-5".into()),
            wire_api: Some("responses".into()),
            active: false,
        };
        write_codex_to(&cfg, &auth, &p).unwrap();
        let toml = std::fs::read_to_string(&cfg).unwrap();
        assert!(toml.contains("model_provider = \"my-proxy-abc123\""));
        assert!(toml.contains("[model_providers.my-proxy-abc123]"));
        assert!(toml.contains("base_url = \"https://prox/v1\""));
        assert!(toml.contains("wire_api = \"responses\""));
        assert!(toml.contains("approval_policy")); // 其它字段保留
        let a: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&auth).unwrap()).unwrap();
        assert_eq!(a["OPENAI_API_KEY"], "sk-2");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn kimi_write_roundtrip_and_preserves() {
        let dir = temp_dir();
        let cfg = dir.join("config.toml");
        std::fs::write(&cfg, "theme = \"dark\"\n").unwrap();
        let p = Provider {
            id: "abc123".into(),
            tool: "kimi".into(),
            name: "My Kimi".into(),
            base_url: "https://prox/v1".into(),
            key: "sk-kimi".into(),
            model: Some("kimi-k2".into()),
            wire_api: None,
            active: false,
        };
        write_kimi_to(&cfg, &p).unwrap();

        // TOML 解析往返:default_model / providers / models 字段正确
        let text = std::fs::read_to_string(&cfg).unwrap();
        let doc = text.parse::<toml_edit::DocumentMut>().unwrap();
        assert_eq!(doc["default_model"].as_str(), Some("my-kimi-abc123"));
        let prov = &doc["providers"]["my-kimi-abc123"];
        assert_eq!(prov["type"].as_str(), Some("kimi"));
        assert_eq!(prov["api_key"].as_str(), Some("sk-kimi"));
        assert_eq!(prov["base_url"].as_str(), Some("https://prox/v1"));
        let model = &doc["models"]["my-kimi-abc123"];
        assert_eq!(model["provider"].as_str(), Some("my-kimi-abc123"));
        assert_eq!(model["model"].as_str(), Some("kimi-k2"));
        assert_eq!(model["max_context_size"].as_integer(), Some(262144));
        assert_eq!(doc["theme"].as_str(), Some("dark")); // 其它字段保留

        // import 逆向解析一致
        let (base, key, m) = read_kimi_active(&cfg);
        assert_eq!(base, "https://prox/v1");
        assert_eq!(key, "sk-kimi");
        assert_eq!(m.as_deref(), Some("kimi-k2"));

        // 空 base_url 兜底官方网关;空 model 兜底 alias
        let p2 = Provider {
            base_url: String::new(),
            model: None,
            ..p.clone()
        };
        write_kimi_to(&cfg, &p2).unwrap();
        let text = std::fs::read_to_string(&cfg).unwrap();
        let doc = text.parse::<toml_edit::DocumentMut>().unwrap();
        assert_eq!(
            doc["providers"]["my-kimi-abc123"]["base_url"].as_str(),
            Some("https://api.kimi.com/coding/v1")
        );
        assert_eq!(
            doc["models"]["my-kimi-abc123"]["model"].as_str(),
            Some("my-kimi-abc123")
        );
        assert_eq!(doc["theme"].as_str(), Some("dark")); // 仍然保留
        std::fs::remove_dir_all(&dir).ok();
    }
}

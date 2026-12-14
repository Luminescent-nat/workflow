//! SSOT 持久化:data_dir/config.json 保存供应商等配置。

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::providers::Provider;
use crate::util;
use crate::workspaces::Workspace;

#[derive(Serialize, Deserialize, Default)]
pub struct AppConfig {
    #[serde(default)]
    pub model_profiles: Vec<crate::delivery::catalog::ModelProfile>,
    #[serde(default)]
    pub team_designs: std::collections::HashMap<String, crate::delivery::team::TeamDesign>,
    #[serde(default)]
    pub providers: Vec<Provider>,
    #[serde(default)]
    pub workspaces: Vec<Workspace>,
}

/// 加载 SSOT 配置;文件缺失/为空返回默认。
/// 解析失败(文件损坏)时把原文件重命名为 config.json.corrupt-<时间戳>.bak 留证,
/// 返回 (默认配置, Some(警告消息)),由调用方记录 warn 日志,避免静默丢配置。
pub fn load(path: &Path) -> (AppConfig, Option<String>) {
    let err = match util::read_json(path) {
        Ok(serde_json::Value::Null) => return (AppConfig::default(), None),
        Ok(v) => match serde_json::from_value(v) {
            Ok(cfg) => return (cfg, None),
            Err(e) => e.to_string(),
        },
        Err(e) => e,
    };
    let ts = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("config.json");
    let bak = path.with_file_name(format!("{}.corrupt-{}.bak", name, ts));
    let _ = std::fs::rename(path, &bak);
    let bak_name = bak
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    (
        AppConfig::default(),
        Some(format!("配置文件解析失败({}),已备份为 {}", err, bak_name)),
    )
}

pub fn save(path: &Path, cfg: &AppConfig) -> Result<(), String> {
    let v = serde_json::to_value(cfg).map_err(|e| e.to_string())?;
    util::write_json(path, &v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrupt_config_is_backed_up_and_defaults_returned() {
        let dir = std::env::temp_dir().join(format!("adc-store-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        std::fs::write(&path, "{ not valid json").unwrap();

        let (cfg, warn) = load(&path);
        assert!(cfg.providers.is_empty() && cfg.workspaces.is_empty());
        assert!(warn.is_some(), "损坏时应返回警告");
        assert!(!path.exists(), "原损坏文件应被重命名");
        let baks: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("config.json.corrupt-")
            })
            .collect();
        assert_eq!(baks.len(), 1, "应生成 .bak 备份");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn valid_or_missing_config_loads_without_warning() {
        let dir = std::env::temp_dir().join(format!("adc-store-ok-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        std::fs::write(&path, r#"{"providers":[],"workspaces":[]}"#).unwrap();
        let (_cfg, warn) = load(&path);
        assert!(warn.is_none());

        let (_cfg, warn) = load(&dir.join("missing.json"));
        assert!(warn.is_none(), "文件缺失属正常首启,不应告警");
        std::fs::remove_dir_all(&dir).ok();
    }
}

//! 通用快照 / 还原引擎(功能10 底座)。
//! 所有"改环境"动作:先 snapshot 受影响文件,再写入,失败可 restore。
//! scope 例:provider:claude / skills / mcp / role / workspace:<id> / baseline

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub struct FileRecord {
    /// 原始绝对路径
    pub original: String,
    /// 快照目录内的存储文件名
    pub stored: String,
    /// 快照时该路径是否存在(还原时用于决定是恢复还是删除)
    pub existed: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SnapshotManifest {
    pub id: String,
    pub scope: String,
    pub kind: String, // baseline | named | auto
    pub label: Option<String>,
    pub created_at: String,
    pub note: String,
    pub files: Vec<FileRecord>,
}

fn snapshots_root(data_dir: &Path) -> PathBuf {
    data_dir.join("snapshots")
}

/// 保留策略:每个 scope 最多保留的最新快照数。
const KEEP_PER_SCOPE: usize = 20;

/// scope 可能含 ':' '/'(如 provider:claude、ws:<path>),需净化为合法目录名(Windows)。
fn scope_path(data_dir: &Path, scope: &str) -> PathBuf {
    let safe: String = scope
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    snapshots_root(data_dir).join(safe)
}

fn copy_dir_all(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_all(&from, &to)?;
        } else {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// 为一组文件/目录创建快照,返回 manifest。
pub fn create(
    data_dir: &Path,
    scope: &str,
    kind: &str,
    label: Option<String>,
    note: &str,
    files: &[PathBuf],
) -> Result<SnapshotManifest, String> {
    let id = uuid::Uuid::new_v4().to_string();
    let dir = scope_path(data_dir, scope).join(&id);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let mut records = Vec::new();
    for (i, f) in files.iter().enumerate() {
        let existed = f.exists();
        let base_name = f
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".to_string());
        let stored_name = format!("{}__{}", i, base_name);
        let stored_path = dir.join(&stored_name);
        if existed {
            if f.is_dir() {
                copy_dir_all(f, &stored_path).map_err(|e| e.to_string())?;
            } else {
                fs::copy(f, &stored_path).map_err(|e| e.to_string())?;
            }
        }
        records.push(FileRecord {
            original: f.to_string_lossy().to_string(),
            stored: stored_name,
            existed,
        });
    }

    let manifest = SnapshotManifest {
        id,
        scope: scope.to_string(),
        kind: kind.to_string(),
        label,
        created_at: chrono::Local::now().to_rfc3339(),
        note: note.to_string(),
        files: records,
    };
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    fs::write(dir.join("manifest.json"), bytes).map_err(|e| e.to_string())?;
    prune(data_dir, scope, &dir);
    Ok(manifest)
}

/// 保留策略:每个 scope 只保留最新 KEEP_PER_SCOPE 个快照(按目录 mtime,新→旧),
/// 更旧的整个删除。protected 指向刚创建的快照目录,永不删除;
/// 删除失败仅告警不阻塞。
fn prune(data_dir: &Path, scope: &str, protected: &Path) {
    let dir = scope_path(data_dir, scope);
    let mut items: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
    if let Ok(rd) = fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            if !p.is_dir() || p == protected {
                continue;
            }
            let mtime = p
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            items.push((p, mtime));
        }
    }
    items.sort_by(|a, b| b.1.cmp(&a.1));
    for (p, _) in items.into_iter().skip(KEEP_PER_SCOPE - 1) {
        if let Err(e) = fs::remove_dir_all(&p) {
            eprintln!("[snapshots] 清理旧快照失败 {}: {}", p.display(), e);
        }
    }
}

/// 列出某 scope 下的快照(新→旧)。
pub fn list(data_dir: &Path, scope: &str) -> Vec<SnapshotManifest> {
    let dir = scope_path(data_dir, scope);
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(&dir) {
        for e in rd.flatten() {
            let manifest_path = e.path().join("manifest.json");
            if let Ok(bytes) = fs::read(&manifest_path) {
                if let Ok(m) = serde_json::from_slice::<SnapshotManifest>(&bytes) {
                    out.push(m);
                }
            }
        }
    }
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    out
}

/// 还原指定快照:存在的恢复,快照时不存在的则删除当前。
pub fn restore(data_dir: &Path, scope: &str, id: &str) -> Result<(), String> {
    // id 参与路径拼接,必须净化,防止 ../ 穿越到快照目录之外。
    if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("快照 ID 无效".into());
    }
    let dir = scope_path(data_dir, scope).join(id);
    let bytes = fs::read(dir.join("manifest.json")).map_err(|e| e.to_string())?;
    let manifest: SnapshotManifest =
        serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;

    for rec in &manifest.files {
        let original = PathBuf::from(&rec.original);
        let stored = dir.join(&rec.stored);
        if rec.existed {
            if stored.is_dir() {
                if original.exists() {
                    let _ = fs::remove_dir_all(&original);
                }
                copy_dir_all(&stored, &original).map_err(|e| e.to_string())?;
            } else {
                if let Some(p) = original.parent() {
                    fs::create_dir_all(p).map_err(|e| e.to_string())?;
                }
                fs::copy(&stored, &original).map_err(|e| e.to_string())?;
            }
        } else if original.is_dir() {
            let _ = fs::remove_dir_all(&original);
        } else if original.exists() {
            let _ = fs::remove_file(&original);
        }
    }
    Ok(())
}

/// 跨所有 scope 列举快照(新→旧),供快照管理 UI。
pub fn list_all(data_dir: &Path) -> Vec<SnapshotManifest> {
    let root = snapshots_root(data_dir);
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(&root) {
        for scope_dir in rd.flatten() {
            if !scope_dir.path().is_dir() {
                continue;
            }
            if let Ok(items) = fs::read_dir(scope_dir.path()) {
                for it in items.flatten() {
                    let m = it.path().join("manifest.json");
                    if let Ok(bytes) = fs::read(&m) {
                        if let Ok(man) = serde_json::from_slice::<SnapshotManifest>(&bytes) {
                            out.push(man);
                        }
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_restore_roundtrip_with_colon_scope() {
        let data = std::env::temp_dir().join(format!("adc-snap-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&data).unwrap();
        let target = data.join("settings.json");
        std::fs::write(&target, "original").unwrap();

        let m = create(&data, "provider:claude", "auto", None, "t", &[target.clone()]).unwrap();
        std::fs::write(&target, "modified").unwrap();
        restore(&data, "provider:claude", &m.id).unwrap();

        assert_eq!(std::fs::read_to_string(&target).unwrap(), "original");
        assert!(!list(&data, "provider:claude").is_empty());
        assert!(!list_all(&data).is_empty());
        std::fs::remove_dir_all(&data).ok();
    }

    #[test]
    fn prune_keeps_only_latest_20_per_scope() {
        let data = std::env::temp_dir().join(format!("adc-snap-prune-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&data).unwrap();

        for _ in 0..25 {
            create(&data, "role", "auto", None, "t", &[]).unwrap();
        }
        let count = fs::read_dir(scope_path(&data, "role")).unwrap().count();
        assert!(count <= KEEP_PER_SCOPE, "超过保留上限: {}", count);
        assert_eq!(list(&data, "role").len(), count);

        // 其它 scope 不受影响
        create(&data, "mcp", "auto", None, "t", &[]).unwrap();
        assert_eq!(fs::read_dir(scope_path(&data, "mcp")).unwrap().count(), 1);
        std::fs::remove_dir_all(&data).ok();
    }

    #[test]
    fn restore_rejects_invalid_id() {
        let data = std::env::temp_dir().join(format!("adc-snap-id-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&data).unwrap();
        assert!(restore(&data, "provider:claude", "../../evil").is_err());
        assert!(restore(&data, "provider:claude", "").is_err());
        std::fs::remove_dir_all(&data).ok();
    }
}

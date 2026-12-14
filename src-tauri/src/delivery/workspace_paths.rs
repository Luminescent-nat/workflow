//! 工作区路径工具：规范化校验与重叠判定。
//! 全程仅使用 `Path`/`PathBuf`/`OsStr`，不做 UTF-8 转换，
//! 以保留 Unix 上的非 Unicode 路径。

use std::fs;
use std::path::{Path, PathBuf};

/// 校验路径为"存在的目录"，并解析符号链接与 `..` 得到规范化绝对路径。
/// 错误信息为中文；Windows 下 `canonicalize` 可能带 `\\?\` 前缀，
/// 两侧一致时不影响按分量的比较，故不手工剥除。
pub(super) fn canonical_workspace(path: &Path) -> Result<PathBuf, String> {
    // 先用 metadata 校验存在性与类型（跟随符号链接）
    let meta = fs::metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("路径不存在：{}", path.display()),
        _ => format!("无法访问路径 {}：{}", path.display(), e),
    })?;
    if !meta.is_dir() {
        return Err(format!("不是目录：{}", path.display()));
    }
    // 再规范化：解析链接与 `..`
    fs::canonicalize(path).map_err(|e| format!("无法规范化路径 {}：{}", path.display(), e))
}

/// 判定两个已规范化的绝对路径是否相同或互为祖先。
/// `Path::starts_with` 按完整路径分量比较，同名前缀的兄弟目录
/// （如 `a` 与 `ab`）天然视为独立。
pub(super) fn overlaps(left: &Path, right: &Path) -> bool {
    left.starts_with(right) || right.starts_with(left)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 临时目录守卫：析构时自动清理，测试 panic 也不会残留。
    struct TempRoot(PathBuf);

    impl TempRoot {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("wp-test-{tag}-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&dir).unwrap();
            TempRoot(dir)
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn 不存在的路径返回中文错误() {
        let root = TempRoot::new("missing");
        let err = canonical_workspace(&root.0.join("no-such-dir")).unwrap_err();
        assert!(err.contains("不存在"), "错误信息应为中文：{err}");
    }

    #[test]
    fn 文件路径返回不是目录() {
        let root = TempRoot::new("file");
        let file = root.0.join("plain.txt");
        fs::write(&file, b"x").unwrap();
        let err = canonical_workspace(&file).unwrap_err();
        assert!(err.contains("不是目录"), "错误信息应为中文：{err}");
    }

    #[test]
    fn 上跳分量归一后与直接路径一致() {
        let root = TempRoot::new("dotdot");
        fs::create_dir_all(root.0.join("a")).unwrap();
        let direct = canonical_workspace(&root.0.join("a")).unwrap();
        let via_dotdot = canonical_workspace(&root.0.join("a/../a")).unwrap();
        assert_eq!(direct, via_dotdot);
        assert!(via_dotdot.is_absolute());
    }

    #[test]
    fn 重叠判定区分祖先相同与兄弟前缀() {
        let root = TempRoot::new("overlap");
        fs::create_dir_all(root.0.join("a")).unwrap();
        fs::create_dir_all(root.0.join("ab")).unwrap();
        let base = canonical_workspace(&root.0).unwrap();
        let a = canonical_workspace(&root.0.join("a")).unwrap();
        let ab = canonical_workspace(&root.0.join("ab")).unwrap();
        // 相同路径与互为祖先均判定重叠，且判定对称
        assert!(overlaps(&a, &a));
        assert!(overlaps(&base, &a) && overlaps(&a, &base));
        // 同名前缀的兄弟目录相互独立
        assert!(!overlaps(&a, &ab) && !overlaps(&ab, &a));
    }
}

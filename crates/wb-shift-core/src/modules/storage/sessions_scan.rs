//! `~/.workbuddy` 下的两个纯文件系统扫描：`projects/` 索引与按扩展名的 id 集合。
//!
//! 与 `sessions` 的资产包组装无关，只是它的输入；单独成文件是为了让 `sessions.rs`
//! 回到 500 行以内（`scripts/check-structure.mjs` 的门槛），同时不改任何口径：
//! 链接一律不计入（删除会拒绝，展示也不能算体积）。
//!
//! 单独成文件的原因同上：口径与 `Entry::exists` 必须同源，改动只能发生在这里。

use super::roots::is_link;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// `projects/` 的一次扫描结果：正文文件与同名附属目录。
#[derive(Default)]
pub(super) struct ProjectIndex {
    pub(super) bodies: HashMap<String, PathBuf>,
    pub(super) sidecars: HashMap<String, PathBuf>,
}

/// 扫 `projects/<项目>/<id>.jsonl` 与 `projects/<项目>/<id>/`。
///
/// 两级都要看：既有 `<项目>/<id>.jsonl` 的常规布局，也有直接挂在 `projects/<id>.jsonl`
/// 的老布局（升级前留下）。
pub(super) fn project_index(data_root: &Path) -> ProjectIndex {
    let mut index = ProjectIndex::default();
    let projects = data_root.join("projects");
    let Ok(entries) = std::fs::read_dir(&projects) else {
        return index;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if is_link(&meta) {
            continue;
        }
        if meta.is_dir() {
            let Ok(children) = std::fs::read_dir(&path) else {
                continue;
            };
            for child in children.flatten() {
                let child_path = child.path();
                let Ok(child_meta) = std::fs::symlink_metadata(&child_path) else {
                    continue;
                };
                if is_link(&child_meta) {
                    continue;
                }
                let name = child.file_name().to_string_lossy().to_string();
                if child_meta.is_file() {
                    if let Some(stem) = name.strip_suffix(".jsonl") {
                        index.bodies.insert(stem.to_string(), child_path);
                    }
                } else if child_meta.is_dir() {
                    index.sidecars.insert(name, child_path);
                }
            }
            continue;
        }
        let name = path.file_name().map(|n| n.to_string_lossy().to_string());
        if let Some(stem) = name.as_deref().and_then(|n| n.strip_suffix(".jsonl")) {
            index.bodies.insert(stem.to_string(), path);
        }
    }
    index
}

/// `root/<sub>/` 下符合扩展名的会话 id 集合（`extension = None` 时取整个文件名）。
///
/// 存在性来自一次 `read_dir`，不再为每个会话的每个子项单独 `stat`。
pub(super) fn asset_ids(root: &Path, sub: &str, extension: Option<&str>) -> HashSet<String> {
    let mut ids = HashSet::new();
    let Ok(entries) = std::fs::read_dir(root.join(sub)) else {
        return ids;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        // 链接不算存在：删除会拒绝，展示上也不能计入体积（与 `Entry::exists` 同口径）。
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if is_link(&meta) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        match extension {
            Some(ext) => {
                if let Some(stem) = name.strip_suffix(ext) {
                    ids.insert(stem.to_string());
                }
            }
            None => {
                ids.insert(name);
            }
        }
    }
    ids
}

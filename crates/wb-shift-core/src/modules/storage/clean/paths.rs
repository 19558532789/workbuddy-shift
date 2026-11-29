//! `sessionPaths` 分支：按前端给定的绝对路径 + 指纹逐条校验，**执行期零扫描**。
//!
//! 这是唯一允许「按路径删」的入口（清单 R7-06），路径可信度来自前端，所以校验必须是
//! 白名单根 → 形状 → 指纹三级串行，任何一级不过都只把**该项**记入 `skipped`，
//! 绝不整批失败（否则一条被 `touch` 过的文件就能挡住另外 19 条）。
//!
//! 错误分成两档，界线是「调用方写错了请求，还是某一条数据变脏了」：
//! - **整批 400**（上游 `Err`，交给宿主映射）：`targets` 不是数组 / 为空、`kind` 未知、
//!   缺 `id`、缺 `paths`。这些是编程错误，静默降级只会让 bug 更难发现。
//! - **仅该项 skipped**：路径越界 / 形状不符 / 指纹不符 / 行读不到 / 行守卫不一致 /
//!   `rowGuard` 畸形（`row-guard-invalid`）。文件与行各自独立判定，互不连坐。
//!
//! 单独成文件的原因：`mod.rs` 只留分发，越过 500 行会被 `scripts/check-structure.mjs` 拦下。

use super::plan::{Plan, RowWork, Work};
use super::{fetch_row, root_for_variant, CleanContext};
use crate::modules::storage::roots::{ensure_within, is_link, usage_of};
use crate::modules::storage::sessions::deleted_at_of;
use crate::modules::storage::trash::mtime_ms;
use crate::modules::variant::WbVariant;
use serde_json::{json, Map, Value};
use std::path::{Component, Path, PathBuf};

/// `target.kind = "sessionPaths"`：按路径 + 指纹清理，不做全量扫描。
pub(super) fn plan_session_paths(
    ctx: &CleanContext,
    target: &Value,
    plan: &mut Plan,
) -> Result<(), String> {
    let id = target
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| "sessionPaths 缺少 id".to_string())?;
    let target_variant = target.get("variant").and_then(Value::as_str);
    let variant = target_variant
        .map(|raw| WbVariant::parse(Some(raw)))
        .unwrap_or(ctx.variant);
    let (root_id, root) = root_for_variant(ctx, variant);
    if ctx.client_running {
        return Err("请先退出 WorkBuddy 客户端，再删除会话".to_string());
    }

    let delete_row = target
        .get("deleteRow")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    // `rowGuard` 缺席（无键 / `null`）= 老口径「不做行级校验」；存在但读不出
    // `updatedAt` = **本项**的 guard 无效。后者绝不能让整批 400：前端一条脏数据
    // 就能把同批另外 107 条一起挡死（R7-06 实测过）。
    let guard = match target.get("rowGuard") {
        Some(value) if !value.is_null() => GuardState::from_json(value),
        _ => GuardState::Absent,
    };
    let paths = target
        .get("paths")
        .and_then(Value::as_array)
        .ok_or_else(|| "sessionPaths 缺少 paths 数组".to_string())?;

    for entry in paths {
        match validate_session_path(root_id, &root, id, entry) {
            Ok(PathOutcome::Keep(work)) => plan.works.push(work),
            Ok(PathOutcome::Skip(reason)) => plan.skipped.push(json!({
                "path": entry.get("path").and_then(Value::as_str).unwrap_or_default(),
                "reason": reason,
            })),
            Err(error) => return Err(error),
        }
    }

    if delete_row {
        // 读不到行（库被锁 / 该档位没有 sessions 表）时无法核对指纹：不删行，
        // 但文件仍按各项自身结果处理——与 `rowGuard` 不一致同一口径。
        let mut unreadable = false;
        // guard 本身无效时不必读行：反正不会删，少一次库读取与一条重复的 skipped。
        let row = if matches!(guard, GuardState::Invalid) {
            None
        } else {
            match fetch_row(&root, id) {
                Ok(row) => row,
                Err(error) => {
                    unreadable = true;
                    plan.skipped.push(json!({
                        "sessionId": id,
                        "reason": "row-unavailable",
                        "detail": error,
                    }));
                    None
                }
            }
        };
        let deletable = match (&row, &guard) {
            // 畸形 guard 是调用方数据问题，与「行被客户端改过」（row-guard-mismatch）
            // 语义不同：前者永远删不了，后者下次列举就能恢复，必须分开报。
            (_, GuardState::Invalid) => {
                plan.skipped.push(row_skip(id, "row-guard-invalid"));
                false
            }
            (Some(row), GuardState::Valid(guard)) => {
                if guard.matches(row) {
                    true
                } else {
                    plan.skipped.push(row_skip(id, "row-guard-mismatch"));
                    false
                }
            }
            (Some(_), GuardState::Absent) => true,
            _ => {
                if !unreadable {
                    plan.skipped.push(row_skip(id, "row-not-found"));
                }
                false
            }
        };
        plan.rows
            .push(RowWork::paths(id, variant.as_str(), row, deletable));
        if deletable {
            plan.warnings.push(format!(
                "「{}」已从本机删除；云端同步可能重新拉回该会话",
                id
            ));
        }
    }
    plan.labels.push(format!("会话「{}」", id));
    Ok(())
}

fn row_skip(id: &str, reason: &str) -> Value {
    json!({ "sessionId": id, "reason": reason })
}

enum PathOutcome {
    Keep(Work),
    Skip(String),
}

/// 校验单条路径：白名单根 → 形状 → 磁盘指纹。返回 `Skip` 时由调用方记入 `skipped`。
fn validate_session_path(
    root_id: &'static str,
    root: &Path,
    target_id: &str,
    entry: &Value,
) -> Result<PathOutcome, String> {
    let raw = entry
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if raw.trim().is_empty() {
        return Ok(PathOutcome::Skip("missing-path".to_string()));
    }
    let path = PathBuf::from(&raw);
    if ensure_within(root, &path).is_err() {
        return Ok(PathOutcome::Skip("out-of-root".to_string()));
    }
    let rel = match path.strip_prefix(root) {
        Ok(rel) => rel.to_path_buf(),
        Err(_) => return Ok(PathOutcome::Skip("out-of-root".to_string())),
    };
    // `..` / 盘符 / 根前缀一律按越界处理：`ensure_within` 对**不存在**的路径用最近存在祖先
    // 比较，`root/../x` 会通过；形状校验虽然也会挡住，但拒绝原因必须是「越界」。
    if rel
        .components()
        .any(|component| !matches!(component, Component::Normal(_) | Component::CurDir))
    {
        return Ok(PathOutcome::Skip("out-of-root".to_string()));
    }
    let class = match classify_rel(&rel, target_id) {
        Some(class) => class,
        None => return Ok(PathOutcome::Skip("shape-mismatch".to_string())),
    };
    if let Some(kind) = entry.get("kind").and_then(Value::as_str) {
        if kind != class {
            return Ok(PathOutcome::Skip("kind-mismatch".to_string()));
        }
    }
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(_) => return Ok(PathOutcome::Skip("missing".to_string())),
    };
    if is_link(&meta) {
        return Ok(PathOutcome::Skip("symlink".to_string()));
    }
    let usage = usage_of(&path);
    let mtime = mtime_ms(&path);
    let bytes = entry.get("bytes").and_then(Value::as_u64);
    let files = entry.get("files").and_then(Value::as_u64);
    let given_mtime = entry.get("mtimeMs").and_then(Value::as_i64);
    // 三项全等才算同一份资产（清单 5.1：`bytes` + `files` + `mtimeMs` 与磁盘一致）：
    // 只比 bytes 会放过「内容被等长覆盖」，只比 mtime 会放过「同秒内被改写」。
    //
    // `mtimeMs` **必填且不做「0 = 未提供」的豁免**：清单 5.1 是严格三项，把 0 当哨兵
    // 会让任何一批全 0 的请求把校验降级成两项；而列表接口（`sessions::Entry::mtime_ms`）
    // 已经给出真实毫秒值，`exists: false` 的子项本来就不该进 `paths`。
    let fingerprint_ok =
        bytes == Some(usage.bytes) && files == Some(usage.files) && given_mtime == Some(mtime);
    if !fingerprint_ok {
        return Ok(PathOutcome::Skip("fingerprint-mismatch".to_string()));
    }
    Ok(PathOutcome::Keep(Work {
        root_id,
        root: root.to_path_buf(),
        path,
        usage,
        category: format!("session.{class}"),
        session_id: Some(target_id.to_string()),
    }))
}

/// 相对路径是否属于 6 类会话资产之一，且路径里的 `<id>` 与目标 id 相等。
///
/// 这是「按路径删」的唯一屏障：任何一类不匹配（别的 id、`logs/`、白名单外的形状）都返回
/// `None`，调用方据此记 `shape-mismatch`，绝不落进删除流程。
fn classify_rel(rel: &Path, target_id: &str) -> Option<&'static str> {
    let mut comps: Vec<String> = Vec::new();
    for component in rel.components() {
        match component {
            Component::Normal(part) => comps.push(part.to_string_lossy().to_string()),
            Component::CurDir => {}
            _ => return None,
        }
    }
    match comps.as_slice() {
        [artifact, file]
            if artifact == "artifact-index" && file == &format!("{target_id}.json") =>
        {
            Some("artifact-index")
        }
        [history, name] if history == "file-history" && name == target_id => Some("file-history"),
        [changes, file] if changes == "changes-index" && file == &format!("{target_id}.json") => {
            Some("changes-index")
        }
        [detail, name] if detail == "changes-detail" && name == target_id => Some("changes-detail"),
        // `projects/**` 的 `**` 至少一层：`projects/<id>` 是项目目录，不是会话附属目录。
        [projects, middle @ .., last] if projects == "projects" && !middle.is_empty() => {
            if let Some(stem) = last.strip_suffix(".jsonl") {
                if stem == target_id {
                    return Some("body");
                }
            }
            if last == target_id {
                return Some("sidecar");
            }
            None
        }
        _ => None,
    }
}

/// 行指纹：与库内 `updated_at` / `deleted_at` 比对。
struct RowGuard {
    updated_at: i64,
    deleted_at: i64,
}

/// `target.rowGuard` 的三种状态：没给 / 合法 / 畸形。
///
/// 畸形不返回 `Err`（那会让宿主把整批映射成 400、零写入）：清理是「多条目标一起提交」
/// 的接口，一条脏 guard 不该让另外 107 条一条都删不掉。畸形只降级成**该项不删行**。
enum GuardState {
    /// 没有该键或是 `null`：老口径「省略即不做行级校验」。
    Absent,
    Valid(RowGuard),
    /// 有该键但 `updatedAt` 缺失 / 不是整数，或 `deletedAt` 既不是整数也不是 null。
    Invalid,
}

impl GuardState {
    fn from_json(value: &Value) -> Self {
        let Some(object) = value.as_object() else {
            return Self::Invalid;
        };
        let Some(updated_at) = object.get("updatedAt").and_then(Value::as_i64) else {
            return Self::Invalid;
        };
        // `deletedAt` 缺席或为 null 时按 0（与 `deleted_at_of` 对 NULL 的口径一致），
        // 这是合法的老请求；只有「给了个非数字」才算畸形。
        let deleted_at = match object.get("deletedAt") {
            None | Some(Value::Null) => 0,
            Some(raw) => match raw.as_i64() {
                Some(value) => value,
                None => return Self::Invalid,
            },
        };
        Self::Valid(RowGuard {
            updated_at,
            deleted_at,
        })
    }
}

impl RowGuard {
    /// 库里这一行是否仍是「列举时看到的那一行」。
    fn matches(&self, row: &Map<String, Value>) -> bool {
        updated_at_of(row) == self.updated_at && deleted_at_of(row) == self.deleted_at
    }
}

fn updated_at_of(row: &Map<String, Value>) -> i64 {
    row.get("updated_at").and_then(Value::as_i64).unwrap_or(0)
}

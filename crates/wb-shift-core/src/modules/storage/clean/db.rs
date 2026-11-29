//! 数据库写入面：删行前的整库在线备份（带去重）、删行、清理关联成员。单独成文件只为控制规模。

use super::CleanContext;
use crate::modules::variant::WbVariant;
use rusqlite::types::Value as SqlValue;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// 可复用备份的时间窗：备份生成后 10 分钟内，源库指纹未变即可复用。
const BACKUP_REUSE_WINDOW_MS: i64 = 10 * 60 * 1000;

/// 备份结果：绝对路径 + 命中复用的相对路径（未复用为 `None`）。
pub(crate) struct BackupOutcome {
    pub path: String,
    pub reused_from: Option<String>,
}

/// 备份时记录的源库指纹：`(size, mtimeMs, walSize)` 三项一起判，避免「同大小同时间
/// 但内容已变」时复用过期备份（清单 R7-06 风险节）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct SourceFingerprint {
    size: u64,
    mtime_ms: i64,
    wal_size: u64,
}

fn source_fingerprint(source: &Path) -> Result<SourceFingerprint, String> {
    let meta = std::fs::symlink_metadata(source)
        .map_err(|error| format!("读取数据库状态失败：{error}"))?;
    let wal = PathBuf::from(format!("{}-wal", source.to_string_lossy()));
    let wal_size = std::fs::metadata(&wal).map(|m| m.len()).unwrap_or(0);
    let mtime_ms = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    Ok(SourceFingerprint {
        size: meta.len(),
        mtime_ms,
        wal_size,
    })
}

/// 在已有备份里找一份指纹一致、仍在时间窗内的可复用备份。
fn find_reusable_backup(
    ctx: &CleanContext,
    fingerprint: &SourceFingerprint,
) -> Result<Option<PathBuf>, String> {
    let root = ctx.roots.storage_backup_root();
    let Ok(entries) = std::fs::read_dir(&root) else {
        return Ok(None);
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.path())
        .collect();
    // 目录名是时间戳，倒序优先复用最新一份。
    dirs.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
    let variant = ctx.variant.as_str();
    for dir in dirs {
        let meta_path = dir.join(format!("{variant}.meta.json"));
        let Ok(text) = std::fs::read_to_string(&meta_path) else {
            continue;
        };
        let Ok(meta) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let created_at = meta.get("createdAt").and_then(Value::as_i64).unwrap_or(0);
        let age = now_ms().saturating_sub(created_at);
        if age > BACKUP_REUSE_WINDOW_MS {
            continue;
        }
        let size = meta.get("size").and_then(Value::as_u64);
        let mtime_ms = meta.get("mtimeMs").and_then(Value::as_i64);
        let wal_size = meta.get("walSize").and_then(Value::as_u64);
        let matches = match (size, mtime_ms, wal_size) {
            (Some(size), Some(mtime_ms), Some(wal_size)) => {
                SourceFingerprint {
                    size,
                    mtime_ms,
                    wal_size,
                } == *fingerprint
            }
            _ => false,
        };
        if !matches {
            continue;
        }
        let db_path = dir.join(format!("{variant}.db"));
        if !db_path.is_file() {
            continue;
        }
        return Ok(Some(db_path));
    }
    Ok(None)
}

/// 整库在线备份到 `backups/storage/<stamp>/<variant>.db`，并复制 `-wal` / `-shm`。
///
/// 同数据根下已有 ≤10 分钟、源库指纹完全一致的备份时直接复用，不再复制整库；
/// 复用路径通过 [`BackupOutcome::reused_from`] 回传给响应与清单。
pub(crate) fn backup_db(ctx: &CleanContext, stamp: &str) -> Result<BackupOutcome, String> {
    let source = ctx.data_root.join("workbuddy.db");
    if !source.is_file() {
        return Err("找不到 workbuddy.db，拒绝在无备份的情况下删行".to_string());
    }
    let fingerprint = source_fingerprint(&source)?;

    if let Some(reused) = find_reusable_backup(ctx, &fingerprint)? {
        let reused_from = relative_to_store(&ctx.roots.store, &reused)?;
        return Ok(BackupOutcome {
            path: reused.to_string_lossy().to_string(),
            reused_from: Some(reused_from),
        });
    }

    let dir = ctx.roots.storage_backup_root().join(stamp);
    std::fs::create_dir_all(&dir).map_err(|error| format!("创建备份目录失败：{error}"))?;
    let target = dir.join(format!("{}.db", ctx.variant.as_str()));
    let src =
        rusqlite::Connection::open_with_flags(&source, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|error| format!("打开数据库失败：{error}"))?;
    let mut dst =
        rusqlite::Connection::open(&target).map_err(|error| format!("创建备份失败：{error}"))?;
    {
        let backup = rusqlite::backup::Backup::new(&src, &mut dst)
            .map_err(|error| format!("初始化在线备份失败：{error}"))?;
        backup
            .run_to_completion(5, std::time::Duration::from_millis(50), None)
            .map_err(|error| format!("在线备份失败：{error}"))?;
    }
    for suffix in ["-wal", "-shm"] {
        let side = PathBuf::from(format!("{}{suffix}", source.to_string_lossy()));
        if side.is_file() {
            let _ = std::fs::copy(&side, dir.join(format!("{}{suffix}", ctx.variant.as_str())));
        }
    }

    // 侧车指纹：下次备份先比对这份记录，命中即复用。
    let meta = json!({
        "size": fingerprint.size,
        "mtimeMs": fingerprint.mtime_ms,
        "walSize": fingerprint.wal_size,
        "createdAt": now_ms(),
        "variant": ctx.variant.as_str(),
    });
    let meta_path = dir.join(format!("{}.meta.json", ctx.variant.as_str()));
    let meta_text = serde_json::to_string_pretty(&meta)
        .map_err(|error| format!("序列化备份指纹失败：{error}"))?;
    crate::modules::config::atomic_write(&meta_path, &meta_text)
        .map_err(|error| format!("写入备份指纹失败：{error}"))?;

    Ok(BackupOutcome {
        path: target.to_string_lossy().to_string(),
        reused_from: None,
    })
}

/// 把备份绝对路径换算成相对工具根的 POSIX 路径（响应 `reusedBackup` 用）。
fn relative_to_store(store: &Path, target: &Path) -> Result<String, String> {
    let rel = target
        .strip_prefix(store)
        .map_err(|_| "备份路径不在工具存储根内".to_string())?;
    Ok(rel
        .components()
        .map(|component| component.as_os_str().to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join("/"))
}

/// 只读取一行会话（按主键索引查询，不是全表扫描）；无行返回 `None`。
pub(crate) fn fetch_row(
    data_root: &Path,
    session_id: &str,
) -> Result<Option<Map<String, Value>>, String> {
    let db = data_root.join("workbuddy.db");
    let conn = Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| format!("打开数据库失败：{error}"))?;
    let mut stmt = conn
        .prepare("SELECT * FROM sessions WHERE id = ?1")
        .map_err(|error| format!("查询会话行失败：{error}"))?;
    let names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let mut rows = stmt
        .query([session_id])
        .map_err(|error| format!("查询会话行失败：{error}"))?;
    let Some(row) = rows
        .next()
        .map_err(|error| format!("读取会话行失败：{error}"))?
    else {
        return Ok(None);
    };
    let mut map = Map::new();
    for (index, name) in names.iter().enumerate() {
        let value = row.get::<_, SqlValue>(index).unwrap_or(SqlValue::Null);
        map.insert(name.clone(), sql_to_json(value));
    }
    Ok(Some(map))
}

fn sql_to_json(value: SqlValue) -> Value {
    match value {
        SqlValue::Null => Value::Null,
        SqlValue::Integer(number) => json!(number),
        SqlValue::Real(number) => json!(number),
        SqlValue::Text(text) => Value::String(text),
        SqlValue::Blob(blob) => Value::String(format!("<blob {} bytes>", blob.len())),
    }
}

pub(crate) fn delete_row(data_root: &Path, session_id: &str) -> Result<(), String> {
    let db = data_root.join("workbuddy.db");
    let conn =
        rusqlite::Connection::open(&db).map_err(|error| format!("打开数据库失败：{error}"))?;
    let changed = conn
        .execute("DELETE FROM sessions WHERE id = ?1", [session_id])
        .map_err(|error| format!("删除会话行失败：{error}"))?;
    if changed == 0 {
        return Err("会话行已不存在（可能被客户端清理）".to_string());
    }
    Ok(())
}

/// 从关联主表里移除已删除的成员；主表不可读时跳过（行已删，残留成员由维护入口清理）。
pub(crate) fn remove_group_members(
    store_root: &Path,
    variant: WbVariant,
    session_ids: &[String],
) -> Result<(), String> {
    let file = store_root.join("session_links.json");
    let Ok(text) = std::fs::read_to_string(&file) else {
        return Ok(());
    };
    let Ok(mut value) = serde_json::from_str::<Value>(&text) else {
        return Ok(());
    };
    let Some(groups) = value.get_mut("groups").and_then(Value::as_array_mut) else {
        return Ok(());
    };
    let mut touched = false;
    for group in groups.iter_mut() {
        if group.get("variant").and_then(Value::as_str) != Some(variant.as_str()) {
            continue;
        }
        let Some(members) = group.get_mut("members").and_then(Value::as_array_mut) else {
            continue;
        };
        let before = members.len();
        members.retain(|member| {
            let id = member
                .get("sessionId")
                .and_then(Value::as_str)
                .unwrap_or_default();
            !session_ids.iter().any(|candidate| candidate == id)
        });
        if members.len() != before {
            touched = true;
        }
    }
    if !touched {
        return Ok(());
    }
    let payload = serde_json::to_string_pretty(&value).map_err(|error| error.to_string())?;
    crate::modules::config::atomic_write(&file, &payload).map_err(|error| error.to_string())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

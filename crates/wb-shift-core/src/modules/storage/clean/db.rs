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

/// 单步复制的页数：4096 页 ≈ 16 MiB（4 KiB 页）。
///
/// 不用 `Backup::run_to_completion(5, 50ms)` 的原因（R7-06 实测）：那个参数是 SQLite
/// 官方「备份一个**有活写者**的在线库」示例，语义是「每复制 5 页停 50 ms 让写者插队」。
/// 落到本路径上等于「每 20 KiB 睡 50 ms」：767 页的库 = 154 步 = **固定 7.65 s 纯 sleep**
/// （实测 7776.9 ms 里有 7650 ms 是 sleep），1.4 GB 的库会变成 ~57 分钟。备份在这里是
/// 「改库之前必须落地的同步前置步骤」，节流只会把等待时间线性乘上库大小，不会让任何人有
/// 更好的体验；而且本路径的所有会话类清理都已要求客户端退出（见 `CleanContext`），
/// 没有「活写者要被让路」这个前提。
const BACKUP_PAGES_PER_STEP: std::os::raw::c_int = 4096;

/// 源库被占用（`Busy` / `Locked`）时的重试间隔与总预算。
///
/// 正常路径**完全不 sleep**：只有 `step` 明确回报「这一页现在拷不了」才等。
/// 总预算给到 30 s：客户端在跑时写事务通常只有毫秒级，真等不到就按「失败零写入」报错，
/// 而不是无上限挂住整个 HTTP 请求（旧实现是无限重试，没有出口）。
const BACKUP_BUSY_RETRY_MS: u64 = 20;
const BACKUP_BUSY_BUDGET_MS: u64 = 30_000;

/// 把源库整库复制到 `dst`：一步 16 MiB，**只在源库被占用时**短暂等待。
fn copy_all_pages(src: &Connection, dst: &mut Connection) -> Result<(), String> {
    use rusqlite::backup::StepResult;
    let backup = rusqlite::backup::Backup::new(src, dst)
        .map_err(|error| format!("初始化在线备份失败：{error}"))?;
    let mut waited_ms: u64 = 0;
    loop {
        match backup.step(BACKUP_PAGES_PER_STEP) {
            Ok(StepResult::Done) => return Ok(()),
            Ok(StepResult::More) => {}
            Ok(StepResult::Busy) | Ok(StepResult::Locked) => {
                if waited_ms >= BACKUP_BUSY_BUDGET_MS {
                    return Err(format!(
                        "在线备份失败：源库持续被占用超过 {} 秒，本次未做任何修改",
                        BACKUP_BUSY_BUDGET_MS / 1000
                    ));
                }
                std::thread::sleep(std::time::Duration::from_millis(BACKUP_BUSY_RETRY_MS));
                waited_ms += BACKUP_BUSY_RETRY_MS;
            }
            Err(error) => return Err(format!("在线备份失败：{error}")),
            // `StepResult` 是 `non_exhaustive`：当前只有 More / Busy / Locked / Done 四个，
            // 未来新增的「还有事可做」类结果按继续处理，真正的失败走上面 `Err` 分支。
            Ok(_) => {}
        }
    }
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

    let reusable = find_reusable_backup(ctx, &fingerprint)?;
    if let Some(reused) = reusable {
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
    copy_all_pages(&src, &mut dst)?;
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

/// 批量删行：**一个连接、一个事务**，返回与 `ids` 等长的逐行结果。
///
/// 为什么不是循环「开连接 + 单条 DELETE」（R7-06 实测：20 条目标的 18.9 s 里占 2/3）：
/// 每次 `execute` 都是一次自动提交，WAL 库上等于一次 `fsync`；一条清理要删 20 行就是
/// 20 次落盘等待，成本随条数线性放大。合成一个事务后只有最后一次提交要等盘。
///
/// 语义与逐条删**完全一致**：
/// - 单行失败（含「行已不存在」）只影响该行，其余照删——SQLite 的单条语句失败不会
///   让整个事务失效，错误按行回传；
/// - 提交失败时全批同败（这时一行都没落盘，调用方看到的是「谁都没删」而不是「删了一半」）。
pub(crate) fn delete_rows(data_root: &Path, ids: &[String]) -> Vec<Result<(), String>> {
    if ids.is_empty() {
        return Vec::new();
    }
    let db = data_root.join("workbuddy.db");
    let mut conn = match rusqlite::Connection::open(&db) {
        Ok(conn) => conn,
        Err(error) => {
            let message = format!("打开数据库失败：{error}");
            return ids.iter().map(|_| Err(message.clone())).collect();
        }
    };
    let tx = match conn.transaction() {
        Ok(tx) => tx,
        Err(error) => {
            let message = format!("开启删除事务失败：{error}");
            return ids.iter().map(|_| Err(message.clone())).collect();
        }
    };
    let mut results: Vec<Result<(), String>> = Vec::with_capacity(ids.len());
    for id in ids {
        match tx.execute("DELETE FROM sessions WHERE id = ?1", [id]) {
            Ok(0) => results.push(Err("会话行已不存在（可能被客户端清理）".to_string())),
            Ok(_) => results.push(Ok(())),
            Err(error) => results.push(Err(format!("删除会话行失败：{error}"))),
        }
    }
    if let Err(error) = tx.commit() {
        let message = format!("提交删除事务失败：{error}");
        return ids.iter().map(|_| Err(message.clone())).collect();
    }
    results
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

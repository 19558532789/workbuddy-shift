//! 会话库备份：**唯一命名**的备份目录 + 「先备份再动任何东西」的两个落盘动作。
//!
//! 备份是数据安全的最后一道防线，因此这里只有两条硬规则：
//!
//! 1. **目录名必须唯一**（`utc_iso()` 只有秒粒度，同一秒内的第二次操作会撞名）；
//! 2. **撞名换名重试，绝不删除已存在的备份**——旧实现撞名时 `remove_file` 掉同名备份，
//!    于是「同一秒内连点两次」会静默把第一份备份（用户唯一能回滚的那份）抹掉。
//!
//! 调用点只有三处，共用同一份实现：[`super::copy`] 的批量真复制、[`super::conversations`]
//! 的归属迁移、[`super::content`] 覆盖同步前的目标正文备份。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::Connection;

use crate::modules::config::{backup_dir, utc_iso};

use super::conversations;

/// 会话库（`codebuddy.db`）的备份子目录名。
pub(super) const DB_BACKUP_KIND: &str = "codebuddy-ide-db";
/// 覆盖同步前「目标正文」的备份子目录名。
pub(super) const BODY_BACKUP_KIND: &str = "codebuddy-ide-body";
/// 会话库文件名（备份文件沿用同一个名字，用户一眼能认出来）。
const DB_FILE_NAME: &str = "codebuddy.db";
/// 撞名重试上限：同一秒内最多重试这么多次，超过就报错而不是硬写。
const MAX_ATTEMPTS: u32 = 8;

/// 会话库备份的 kind 根（`<工具存储根>/backups/codebuddy-ide-db`，实际目录在它下面按时间分）。
pub(super) fn db_backup_root() -> PathBuf {
    backup_dir().join(DB_BACKUP_KIND)
}

/// 在 `kind_root` 下**新建**一个唯一目录并返回它。
///
/// 时间戳用 [`utc_iso`]（保持既有目录名格式，便于人工按时间找备份），唯一后缀由
/// 「纳秒 + 进程内单调序号」拼成：同秒、同线程、并发都能拿到不同的名字。
/// 撞名时**换一个新名字再试**，不删除任何已存在的目录。
pub(super) fn new_backup_dir(kind_root: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(kind_root)
        .map_err(|error| format!("创建备份目录失败（{}）：{error}", kind_root.display()))?;
    for _ in 0..MAX_ATTEMPTS {
        let dir = kind_root.join(unique_stamp());
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            // 撞名：已存在的备份目录/文件属于上一次操作，换名字重试即可。
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("创建备份目录失败（{}）：{error}", dir.display())),
        }
    }
    Err(format!(
        "创建备份目录失败：{} 下连续 {MAX_ATTEMPTS} 次撞名，已停止操作",
        kind_root.display()
    ))
}

/// 备份目录名：`<秒级 UTC ISO>-<纳秒>-<进程内序号>`（不含冒号，Windows / macOS 通用）。
fn unique_stamp() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.subsec_nanos())
        .unwrap_or(0);
    format!("{}-{nanos:09}-{seq}", utc_iso())
}

/// 备份会话库本体（`VACUUM INTO`：连 WAL 里的未落盘内容一起，得到一份一致快照）。
///
/// 返回备份文件路径：备份失败即 `Err`（调用方必须**中止**后续写入），成功路径写进报告与
/// 错误文案，让用户事后能找回。
pub(super) fn backup_database_in(db: &Path, kind_root: &Path) -> Result<PathBuf, String> {
    let dir = new_backup_dir(kind_root)?;
    let backup = dir.join(DB_FILE_NAME);
    // 目录是刚 `create_dir` 出来的，正常不可能已有同名文件；真撞上就报错，不覆盖。
    if backup.exists() {
        return Err(format!(
            "备份文件已存在，未覆盖：{}",
            backup.to_string_lossy()
        ));
    }
    let conn =
        Connection::open(db).map_err(|error| format!("打开 CodeBuddy 会话库失败：{error}"))?;
    conn.execute(
        "VACUUM INTO ?1",
        rusqlite::params![backup.to_string_lossy()],
    )
    .map_err(|error| {
        format!(
            "备份 CodeBuddy 会话库失败（{}）：{error}（请退出 CodeBuddy CLI 后重试）",
            backup.to_string_lossy()
        )
    })?;
    Ok(backup)
}

/// 备份目标会话正文（覆盖同步之前）：整份复制到 `<kind_root>/<唯一目录>/<target_id>.jsonl`。
///
/// 调用方必须把它放在**任何写动作之前**；这里失败即 `Err`，目标原文件一个字节都不动。
/// 复制后按字节数核对，确认落盘的确实是完整正文（`fs::copy` 返回的字节数不等于源长度时
/// 说明中途出错，不能当成备份成功）。
pub(super) fn backup_body(
    source_body: &Path,
    kind_root: &Path,
    target_id: &str,
) -> Result<PathBuf, String> {
    if !conversations::is_safe_conversation_id(target_id) {
        return Err("会话 id 非法，无法备份目标会话正文".to_string());
    }
    let dir = new_backup_dir(kind_root)?;
    let backup = dir.join(format!("{target_id}.jsonl"));
    let copied = std::fs::copy(source_body, &backup).map_err(|error| {
        format!(
            "备份目标会话正文失败（{}）：{error}",
            backup.to_string_lossy()
        )
    })?;
    let expected = std::fs::metadata(source_body)
        .map(|meta| meta.len())
        .unwrap_or(copied);
    if copied != expected {
        return Err(format!(
            "备份目标会话正文不完整（{}）：期望 {expected} 字节，实际 {copied} 字节",
            backup.to_string_lossy()
        ));
    }
    Ok(backup)
}

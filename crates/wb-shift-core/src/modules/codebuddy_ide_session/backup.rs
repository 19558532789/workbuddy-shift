//! 会话库备份：`VACUUM INTO` 库快照与「覆盖前正文」副本两个落盘动作。
//!
//! **目录命名不在这里**：唯一命名的实现归 [`crate::modules::backup::new_backup_dir`]
//! （旧目录树通道与新版会话库共用同一份），本模块只负责「备份什么、备份到哪个 kind 根」。
//! 两条硬规则由共用实现保证，这里不再重复：目录名必须唯一（`utc_iso()` 只有秒粒度）、
//! 撞名换名重试且**绝不删除已存在的备份**。
//!
//! 调用点只有三处，共用同一份实现：[`super::copy`] 的批量真复制、[`super::conversations`]
//! 的归属迁移、[`super::content`] 覆盖同步前的目标正文备份。

use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::modules::backup::new_backup_dir;
use crate::modules::config::backup_dir;

use super::conversations;

/// 会话库（`codebuddy.db`）的备份子目录名。
pub(super) const DB_BACKUP_KIND: &str = "codebuddy-ide-db";
/// 覆盖同步前「目标正文」的备份子目录名。
pub(super) const BODY_BACKUP_KIND: &str = "codebuddy-ide-body";
/// 会话库文件名（备份文件沿用同一个名字，用户一眼能认出来）。
const DB_FILE_NAME: &str = "codebuddy.db";

/// 会话库备份的 kind 根（`<工具存储根>/backups/codebuddy-ide-db`，实际目录在它下面按时间分）。
pub(super) fn db_backup_root() -> PathBuf {
    backup_dir().join(DB_BACKUP_KIND)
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

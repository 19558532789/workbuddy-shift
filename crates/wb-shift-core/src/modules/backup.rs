//! 备份目录的**唯一命名**：所有备份通道共用一份实现。
//!
//! 备份是数据安全的最后一道防线，因此这里只有两条硬规则：
//!
//! 1. **目录名必须唯一**：`utc_iso()` 只有秒粒度，同一秒内的第二次操作会撞名。撞名后写进
//!    同一个目录，就是把「进入操作前的原始状态」覆盖成「第一次操作之后」的内容——用户真要
//!    回滚时，拿到的是已经被前一次操作污染的快照。
//! 2. **撞名换名重试，绝不删除已存在的备份**：旧实现撞名时 `remove_file` 掉同名备份，
//!    于是「同一秒内连点两次」会静默把第一份备份（用户唯一能回滚的那份）抹掉。
//!
//! 谁在用（三套通道共用这一份实现，**不要**在调用点各写一遍）：
//!
//! - 旧目录树（插件 / JetBrains / CodeBuddy IDE 旧格式）：[`crate::modules::vscode_session`]
//!   的复制、[`crate::modules::vscode_session_sync`] 的增量同步与覆盖、
//!   [`crate::modules::session_groups`] 的「加成员 / 复制并建组」；
//! - 新版会话库：`codebuddy_ide_session` 的 `VACUUM INTO` 库备份与覆盖前正文备份；
//! - 其它零散落盘：`session::copy::memory` 的工作记忆备份（目录层唯一）、
//!   `auth_file` 的切换前登录态备份（那里只需要唯一**文件名**，用 [`unique_stamp`]）。
//!
//! **例外（本次未改）**：`session::copy::pinned` 的置顶备份仍在共用秒级目录
//! （`backup_dir()/<kind>/<utc_iso()>/`）。它的安全性由**文件名层**保证——备份文件名是
//! `<uid>-conversations-<now_ms>-<seq:04>.json`，同毫秒内靠进程内序号错开，所以目录复用不会
//! 覆盖。目录层唯一化只覆盖真正会撞名的通道，不是「全通道统一」。
//!
//! 与 [`crate::modules::session_backup`] 的分工：后者管「操作专属临时目录 + 生命周期 +
//! 回收」，本模块只管「给一份新备份起一个不撞名的目录名」，不参与清理决策。
//! 备份的删除只允许由持有可靠完成状态的生命周期代码发起，这里一律新建。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::modules::config::utc_iso;

/// 撞名重试上限：同一秒内最多重试这么多次，超过就报错而不是硬写。
///
/// 一个极端但真实的场景是「纳秒精度被系统时钟粒度吃掉」（某些 Windows 环境的
/// `SystemTime` 只有 ~15.6ms 粒度）：此时唯一性靠进程内序号兜住，8 次足够覆盖
/// 「同一次操作里连发多次备份」的量级。
const MAX_ATTEMPTS: u32 = 8;

/// 在 `kind_root` 下**新建**一个唯一目录并返回它。
///
/// 时间戳用 [`utc_iso`]（保持既有目录名格式，便于人工按时间找备份），唯一后缀由
/// 「纳秒 + 进程内单调序号」拼成：同秒、同线程、并发都能拿到不同的名字。
/// 撞名时**换一个新名字再试**，不删除任何已存在的目录。
pub fn new_backup_dir(kind_root: &Path) -> Result<PathBuf, String> {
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

/// 唯一时间戳：`<秒级 UTC ISO>-<纳秒>-<进程内序号>`（不含冒号，Windows / macOS 通用）。
///
/// 用于「文件名本身要唯一、目录可以共用」的备份点（例如 `backups/*.info` 登录态备份）。
pub fn unique_stamp() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.subsec_nanos())
        .unwrap_or(0);
    format!("{}-{nanos:09}-{seq}", utc_iso())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 同秒内连建 N 次：N 个互不相同的目录，且每一份都还在（旧实现会删掉前面那份）。
    #[test]
    fn same_second_backup_dirs_never_collide() {
        let root =
            std::env::temp_dir().join(format!("wb-shift-backup-unique-{}", std::process::id()));
        let kind_root = root.join("kind");
        let _ = std::fs::remove_dir_all(&root);

        let mut created: Vec<PathBuf> = Vec::new();
        for index in 0..5 {
            let dir = new_backup_dir(&kind_root).expect("备份目录应当建得出来");
            std::fs::write(dir.join("payload"), format!("{index}")).expect("写备份内容");
            created.push(dir);
        }

        let mut distinct = created.clone();
        distinct.sort();
        distinct.dedup();
        assert_eq!(distinct.len(), 5, "五次备份必须是五个不同目录：{created:?}");
        for (index, dir) in created.iter().enumerate() {
            assert_eq!(
                std::fs::read_to_string(dir.join("payload")).expect("备份文件必须还在"),
                format!("{index}"),
                "每一份备份都必须原样保留：{}",
                dir.display()
            );
        }

        let _ = std::fs::remove_dir_all(&root);
    }

    /// kind 根下已有的目录（上一次操作的备份）不会被本次操作碰到。
    #[test]
    fn preexisting_backup_dir_is_never_touched() {
        let root =
            std::env::temp_dir().join(format!("wb-shift-backup-existing-{}", std::process::id()));
        let kind_root = root.join("kind");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&kind_root).expect("建 kind 根");
        // 造一份「上一次操作的备份」：名字与本次无关，本次必须一个字节都不动它。
        let previous = kind_root.join("2026-01-01T00-00-00Z-000000000-0");
        std::fs::create_dir_all(&previous).expect("建旧备份目录");
        std::fs::write(previous.join("keep"), b"before").expect("写旧备份内容");

        let fresh = new_backup_dir(&kind_root).expect("新备份目录应当建得出来");

        assert_ne!(fresh, previous);
        assert_eq!(
            std::fs::read(previous.join("keep")).expect("旧备份必须还在"),
            b"before"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// 唯一时间戳连取两次就不同（不依赖跨秒）。
    #[test]
    fn unique_stamp_never_repeats() {
        let stamps: Vec<String> = (0..8).map(|_| unique_stamp()).collect();
        let mut distinct = stamps.clone();
        distinct.sort();
        distinct.dedup();
        assert_eq!(
            distinct.len(),
            stamps.len(),
            "时间戳必须两两不同：{stamps:?}"
        );
        // 仍以可读的时间前缀开头（人工找备份时靠它）。
        assert!(stamps[0].starts_with(&utc_iso()), "{}", stamps[0]);
    }

    /// 备份根被同名普通文件占住 → 报错而不是悄悄写到别处。
    #[test]
    fn unwritable_backup_root_reports_an_error() {
        let root =
            std::env::temp_dir().join(format!("wb-shift-backup-blocked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("建临时根");
        let blocked = root.join("kind");
        std::fs::write(&blocked, b"not a directory").expect("占住备份根");

        let error = new_backup_dir(&blocked).expect_err("备份根不可用必须报错");
        assert!(error.contains("创建备份目录失败"), "{error}");

        let _ = std::fs::remove_dir_all(&root);
    }
}

//! 「会话归属兜底」的**唯一**启用判定与查询实现。
//!
//! 两处调用点共用这一份，不得各写一遍（审计 F9：`limits::ledger::payload` 走批量查询、
//! `rate_limit_events::parse` 走逐事件查询，两处口径曾经不一致）：
//!
//! - 日志扫描侧：[`crate::modules::limits::ledger::payload::resolve_by_uid`]（一次批量查）；
//! - hook 实时侧：`rate_limit_events::parse::attribute_cli`（逐事件，见该函数注释）。
//!
//! ## 为什么需要兜底（它补的缺口是真的）
//!
//! CLI 的 429 事件原本只有两条归因链：日志内鉴权 uid、轮换状态文件
//! （`~/.codebuddy-rotate/state.json`）。两条都依赖「本工具介入过」才存在的数据，
//! 于是「一直用同一个账号、从没切过 CLI」的机器上两条链同时为空，429 被整条丢弃：
//! 账号卡片不出限额标记，用户只看到模型报限额（2026-11-28 本机实证）。
//!
//! ## 为什么现在要收窄（错误归因比丢事件更糟）
//!
//! 兜底读的是 `conversations.user_id` 的**当前值**，而归属迁移（`conversations.rs` 的
//! `migrate_sessions`）会改这一列。极端时序下把「现在属于谁」当成「当时属于谁」，
//! 就会把 429 记到别的账号头上——用户会看到一个根本没被限流的账号亮红灯，
//! 而真正被限流的账号静默不提示。**宁可少标一次限额，也不要把 429 记到别的账号上。**
//!
//! 因此兜底只在「没有更权威来源」时启用：该来源的状态文件**不存在**。状态文件存在却
//! 证明不了该事件时刻，一律按原逻辑丢弃事件，不猜。两侧判据的起点是同一个字段、同一个解析
//! 函数（[`crate::modules::limits::state_updated_at`]）——**缺 `updatedAt`
//! 就是「证明不了」**，两边都不许放行：
//!
//! - **日志扫描侧**（[`crate::modules::limits::ledger::payload`]）：`updatedAt` 必须不晚于该
//!   事件时刻（缺字段 / 晚于事件 / 内容损坏 → 丢弃）。这条链没有进程快照，`updatedAt` 是它
//!   唯一的时态证据。
//! - **hook 实时侧**（`rate_limit_events::parse::attribute_cli`）：同样要求 `updatedAt` 存在且
//!   可解析，此外对**文件 mtime** 与会话进程启动时刻 `snap_at` 核对不变式 INV（见该函数）。
//!   mtime 只是旁证——它会随拷贝 / 还原 / 第三方改写变化，**不能替代** `updatedAt`。早先这里
//!   只按 mtime 判定，于是同一份「有 `activeAccountId`、缺 `updatedAt`」的 `state.json` 在
//!   hook 侧被判成可用、在扫描侧被判成不可用（2026-11 实测分歧，本轮修掉）。

use std::collections::HashMap;
use std::path::Path;

/// 兜底是否启用（**唯一口径**）。
///
/// - **状态文件不存在** → 这台机器从没用本工具切过该来源的账号，没有更权威的来源可用，
///   允许用客户端自己记的会话归属兜底；
/// - **状态文件存在** → 有更权威的来源。此时它没能覆盖该事件时刻，说明「当时生效的是谁」
///   无从证实，**不兜底**（调用方按原逻辑丢弃该事件）。
pub(crate) fn fallback_enabled(state_file: &Path) -> bool {
    !state_file.exists()
}

/// 兜底查询：返回 `sessionId → uid`，受 [`fallback_enabled`] 门控。
///
/// `lookup` 由调用方注入「一次批量查会话库」的实现（生产是
/// `codebuddy_ide_session::conversation_account_uids`，单测传临时库桩，绝不读真实
/// `~/.codebuddy/codebuddy.db`）。由此得到两条性质：
///
/// - 状态文件存在时**一次库都不开**；
/// - 需要兜底时也只开**一次**（不论有多少个事件）。
pub(crate) fn fallback_session_uids(
    state_file: &Path,
    session_ids: &[String],
    lookup: impl FnOnce(&[String]) -> HashMap<String, String>,
) -> HashMap<String, String> {
    if session_ids.is_empty() || !fallback_enabled(state_file) {
        return HashMap::new();
    }
    lookup(session_ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn temp_state(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "wb-shift-session-owner-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("临时目录");
        dir.join("state.json")
    }

    /// 状态文件不存在 → 兜底启用，且只查一次库。
    #[test]
    fn missing_state_file_enables_one_batch_lookup() {
        let state = temp_state("missing");
        let calls = Cell::new(0);
        let ids = vec!["s-1".to_string(), "s-2".to_string()];

        let owners = fallback_session_uids(&state, &ids, |asked| {
            calls.set(calls.get() + 1);
            assert_eq!(asked.len(), 2, "必须是**一次**批量查询，不是逐条查");
            HashMap::from([("s-1".to_string(), "uid-1".to_string())])
        });

        assert_eq!(calls.get(), 1, "批量查询只发一次");
        assert_eq!(owners.get("s-1").map(String::as_str), Some("uid-1"));

        let _ = std::fs::remove_dir_all(state.parent().unwrap());
    }

    /// 状态文件存在 → 不兜底，**一次库都不开**（哪怕事件里有会话 id）。
    #[test]
    fn existing_state_file_disables_the_lookup_entirely() {
        let state = temp_state("existing");
        std::fs::write(&state, b"{}").expect("写状态文件");
        let calls = Cell::new(0);

        let owners = fallback_session_uids(&state, &["s-1".to_string()], |_| {
            calls.set(calls.get() + 1);
            HashMap::from([("s-1".to_string(), "uid-1".to_string())])
        });

        assert!(owners.is_empty());
        assert_eq!(calls.get(), 0, "有更权威来源时不得查会话库");

        let _ = std::fs::remove_dir_all(state.parent().unwrap());
    }

    /// 没有会话 id 时不白跑一次库。
    #[test]
    fn empty_session_list_never_touches_the_database() {
        let state = temp_state("empty");
        let calls = Cell::new(0);
        let owners = fallback_session_uids(&state, &[], |_| {
            calls.set(calls.get() + 1);
            HashMap::new()
        });
        assert!(owners.is_empty());
        assert_eq!(calls.get(), 0);
        let _ = std::fs::remove_dir_all(state.parent().unwrap());
    }
}

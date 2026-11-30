//! 新版会话库口径的「这条会话还在不在」（**三态**，只认正向证据）。
//!
//! 调用方是关联组的存活判定（[`crate::modules::session_groups::liveness`]）：管理页隐藏与
//! 批量清理删掉必须是同一集合，所以这里的每一态都必须能说清「能不能据此下结论」。
//!
//! 三态的口径与理由：
//!
//! - [`DbMemberLiveness::Alive`]：库里查得到该行。客户端自己就是按行显示会话的，
//!   行在了就等于会话还在——正文读不出来只影响同步，不改存活结论。
//! - [`DbMemberLiveness::Uncertain`]：行在库里，但正文这一刻读不出来（IDE / CLI 正在追加
//!   写该 JSONL，完整性校验失败即 `Unavailable`）。此时**必须**说「判不了」：升级后新建的
//!   会话根本不在旧 `history/` 索引里，把它交回索引判定必然落到 `Gone`，于是管理页隐藏整组、
//!   批量清理连带删掉成员与基线（2026-11-30 审计 F5，真实数据可复现）。
//! - [`DbMemberLiveness::Absent`]：库里没有该行。这不是「已消失」，只是「新库没有结论」：
//!   旧格式会话在新库里本来就没有行，交回索引判定才是对的。

use std::path::Path;

use rusqlite::{params, OptionalExtension};

use crate::modules::session_link::ContentState;

use super::content;
use super::conversations;

/// 新库对「成员是否存活」的结论。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DbMemberLiveness {
    /// 库里查得到该行 → 会话确实还在。
    Alive,
    /// 行在，但正文此刻无法确认（正在被客户端写入）→ 判不了，上层必须落 `Unknown`。
    Uncertain,
    /// 库里查不到该行 → 新库对此没有证据，交回旧索引判定。
    Absent,
}

/// 生产入口：按真实 `~/.codebuddy` 判定。缺库 / 缺正文目录时按 [`DbMemberLiveness::Absent`]。
pub(crate) fn member_liveness(session_id: &str) -> DbMemberLiveness {
    let (Some(db), Some(projects)) = (conversations::db_path(), conversations::projects_root())
    else {
        return DbMemberLiveness::Absent;
    };
    member_liveness_in(&db, &projects, session_id)
}

/// [`member_liveness`] 的可测实现：显式传入会话库与正文根（用例用临时目录）。
pub(crate) fn member_liveness_in(db: &Path, projects: &Path, session_id: &str) -> DbMemberLiveness {
    if !conversations::is_safe_conversation_id(session_id) || !row_exists(db, session_id) {
        return DbMemberLiveness::Absent;
    }
    match content::read_content_in(projects, session_id) {
        // 正文正在被追加写：内容无法确认 → 不能判「已消失」。
        ContentState::Unavailable(_) => DbMemberLiveness::Uncertain,
        // 行就是存活证据；正文缺失（`Missing`）只影响同步，不改存活结论。
        ContentState::Ready(_) | ContentState::Missing => DbMemberLiveness::Alive,
    }
}

/// 会话库是否还有这一行（已删除 / 已归档不算）。
///
/// 查询失败（库损坏、旧版缺列）一律按「查不到」处理：那属于「新库没有证据」，
/// 交回索引判定，绝不当成「已确认消失」。
fn row_exists(db: &Path, session_id: &str) -> bool {
    let Ok(conn) = conversations::open_read_only(db) else {
        return false;
    };
    conn.query_row(
        "SELECT 1 FROM conversations \
         WHERE id = ?1 AND deleted_at IS NULL AND archived_at IS NULL",
        params![session_id],
        |_| Ok(()),
    )
    .optional()
    .ok()
    .flatten()
    .is_some()
}

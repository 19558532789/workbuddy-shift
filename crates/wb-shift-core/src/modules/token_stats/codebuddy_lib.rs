//! CodeBuddy 新版会话库（`~/.codebuddy`，IDE 与 CLI **共用**）的 Token 归因管道（R10-02a）。
//!
//! 2026-11-27 起 CodeBuddy IDE 改用内置 CLI 内核：会话正文不再写进扩展数据根的
//! `…/history/<工作区>/index.json`，而是写 `~/.codebuddy/projects/<工作区>/<会话>.jsonl`，
//! 账号归属只记在 `~/.codebuddy/codebuddy.db` 的 `conversations.user_id` 上。
//!
//! 于是同一批 JSONL 会被两个入口读到：IDE 的「会话列表/复制」走
//! [`crate::modules::codebuddy_ide_session`]，Token 统计的 `codebuddy-cli` 来源走这里。
//! 统计侧原来只传了空 uid 表 + `namespace = None`，整段用量只能落「未归属」；本模块把
//! 账号表接进归因管道，语义与 WorkBuddy 的 [`super::jsonl::session_uid_index_at`] 一致：
//!
//! - 文件名（= conversation id）→ `conversations.user_id` 给出**文件级**归属；
//! - 复制/迁移之后的历史边界仍由归属索引（`usage_origin`，`cb:library:<会话>` 键）决定，
//!   索引没命中就回退文件级 uid——所以「复制前记 A、复制后记 B」不需要额外标记。
//!
//! **fail-open 是硬要求**：库打不开（不存在 / 客户端持写锁 / WAL 未回放 / 只读打开失败）、
//! 没有 `conversations` 表、缺 `user_id` 列、查询失败，一律退化成**空表**，统计照常返回、
//! 只是落回「未归属」。绝不重试循环，也绝不把整次统计判成失败。

use super::*;

/// 会话库只读连接的 `busy_timeout`。
///
/// 统计是**只读旁路**：客户端正握着写锁时，宁可立刻放弃归因（落「未归属」），也不能让
/// Token 统计页挂在这里。150 ms 足以吸收一次短事务提交，又不会让整次统计出现可感知停顿；
/// 拿不到锁就直接返回空表，**不做重试**（重试只会把页面拖得更慢）。
const CODEBUDDY_DB_BUSY_TIMEOUT: Duration = Duration::from_millis(150);

/// 会话库文件名（与 `codebuddy_ide_session::conversations::DB_FILE` 同名同义）。
const CODEBUDDY_DB_FILE: &str = "codebuddy.db";

/// 读 `codebuddy.db` 的 `conversations(id, user_id)`，得到「会话 id → 归属账号 uid」。
///
/// `data_root` 是 CodeBuddy 的用户目录（`<home>/.codebuddy`），库就在它下面。
/// 语义逐条照抄 [`super::jsonl::session_uid_index_at`]（WorkBuddy 的 `sessions` 表）：
/// 只收「id 与 user_id 都非空」的行，其余（NULL / 空串）不参与归因。
///
/// 返回空表的所有情形见模块文档——调用方**不需要**区分「库不存在」与「库被锁」，
/// 两者对统计的含义相同：这一段用量归「未归属」。
pub(super) fn session_uid_index_at_codebuddy(data_root: &Path) -> HashMap<String, String> {
    let mut index = HashMap::new();
    if data_root.as_os_str().is_empty() {
        return index;
    }
    let db = data_root.join(CODEBUDDY_DB_FILE);
    if !db.is_file() {
        return index;
    }
    let Some(conn) = open_readonly(&db) else {
        return index;
    };
    if !crate::modules::session::table_exists(&conn, "conversations") {
        return index;
    }
    let Ok(mut stmt) = conn.prepare("SELECT id, user_id FROM conversations") else {
        return index;
    };
    let Ok(rows) = stmt.query_map([], |row| {
        Ok((
            row.get::<_, Option<String>>(0)?,
            row.get::<_, Option<String>>(1)?,
        ))
    }) else {
        return index;
    };
    for (id, uid) in rows.flatten() {
        if let (Some(id), Some(uid)) = (id, uid) {
            if !id.is_empty() && !uid.is_empty() {
                index.insert(id, uid);
            }
        }
    }
    index
}

/// 只读打开会话库并设置短 `busy_timeout`。
///
/// 不复用 `session::open_db`：那个 helper 的 `busy_timeout` 是 5 秒（给切号等写路径用），
/// 统计页面等不起。打开失败（含「WAL 里还有未回放内容、只读连接无法恢复」这类只读限制）
/// 一律返回 `None`，由调用方退化成空表。
fn open_readonly(db: &Path) -> Option<rusqlite::Connection> {
    let conn =
        rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .ok()?;
    let _ = conn.busy_timeout(CODEBUDDY_DB_BUSY_TIMEOUT);
    Some(conn)
}

/// CodeBuddy CLI（新库）的单根统计入口：**带账号归因**的多根扫描包装。
///
/// 与 [`super::jsonl::source`] 同口径（解码 / 窗口裁剪 / 明细行 / 按会话快照完全一致），
/// 差别只有归属：
/// - `uid_by_session` 来自 [`session_uid_index_at_codebuddy`]；
/// - `namespace` 由调用方给（生产路径传 [`usage_origin::NS_CODEBUDDY_LIB`]），决定归属索引的键；
/// - 存活键写回共享的 `attribution.alive_keys`：索引里的 `cb:library:<会话>` 条目在统计末尾
///   的 GC 中要靠它保命（否则每轮统计都会把边界记录清空）。
///
/// **指纹集合不借用** `attribution.workbuddy_seen`：CLI 日志与 WorkBuddy 日志是两套格式，
/// 共用一份集合会把「时间戳与用量恰好相同」的两条不同记录误判成副本重放而少计
/// （原实现的 CLI 路径就是独立集合）。集合按调用新建，与「一次来源扫描」同寿命。
pub(super) fn source_with_sessions_attributed(
    root: PathBuf,
    name: &str,
    cutoff: Option<i64>,
    detail: bool,
    uid_by_session: &HashMap<String, String>,
    attribution: &mut Attribution,
    namespace: Option<&'static str>,
) -> (Value, Vec<SessionTotals>) {
    let mut seen: HashSet<WbFingerprint> = HashSet::new();
    let Attribution {
        origin, alive_keys, ..
    } = attribution;
    let spec = ScanSpec {
        cutoff,
        detail,
        uid_by_session,
    };
    // `origin` 只读、`alive_keys` 取可变：两者是 `Attribution` 的不同字段，拆开借用。
    let origin = namespace.map(|namespace| (&*origin, namespace));
    scan_roots(
        std::slice::from_ref(&root),
        name,
        &spec,
        origin,
        alive_keys,
        &mut seen,
    )
}

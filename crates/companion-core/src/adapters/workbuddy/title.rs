//! WorkBuddy 会话标题的只读来源（客户端自己的 `workbuddy.db`）。
//!
//! ## 为什么不能从 hook 载荷里拿标题
//!
//! WorkBuddy 的 `UserPromptSubmit` 载荷只有 `agent_edition` / `agent_source` /
//! `hook_event_name` / `prompt` / `session_id` —— **没有 `session_title`、没有 `cwd`、
//! 没有 `timestamp`**（2026-11-28 实测）。于是悬浮窗此前只能把首条用户消息整段当成
//! 会话名。真实标题在客户端自己的会话库里：`sessions.custom_title`（用户重命名）
//! 优先于 `sessions.title`（客户端生成的摘要）。
//!
//! ## 只读、短超时、失败静默
//!
//! 这是采集路径上的**旁路**查询，不能反过来影响 Hook 链路，也不能干扰客户端写库：
//!
//! - 只用 `SQLITE_OPEN_READ_ONLY`（`SQLITE_OPEN_NO_MUTEX`）打开，任何情况下都不写库；
//! - `busy_timeout` 只有 [`BUSY_TIMEOUT`]（50ms），客户端正在写库时宁可这次拿不到；
//! - 只取 `custom_title` / `title` 两列（`WHERE deleted_at IS NULL`），不读 prompt 正文；
//! - 库缺失 / 0 字节（国际化版在未登录时确实会留一个空文件）/ 表结构不兼容 / 查询失败
//!   一律折算成 [`TitleLookup::unavailable`]：调用方回退到载荷里的文案，且**不得**
//!   据此把会话判成不可打开。
//! - 标题正文不进诊断日志（见 `relations` 之外的调用点：只统计命中与否）。

use rusqlite::{Connection, OpenFlags};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 标题缓存有效期：一次 `UserPromptSubmit` 会连着产生多帧事件（start / meta / step），
/// 30 秒内只查一次库，避免把 hook 路径变成数据库轮询。
pub const TTL_MS: i64 = 30_000;

/// 只读连接的最长等待。客户端写库时抢占会得到 `SQLITE_BUSY`，那就这次不取标题 ——
/// 卡片晚 30 秒显示真实标题，远好过让 hook 在库锁上排队。
pub const BUSY_TIMEOUT: Duration = Duration::from_millis(50);

/// 缓存条目上限：会话数量远超悬浮窗能显示的数量，超过就顺手清理过期项。
const MAX_ENTRIES: usize = 512;

/// 一次标题查询的结果。
///
/// `queried` 与 `present` 必须分开：只有「SQL 成功执行且确实没有这一行」才能得出
/// 「这个会话点不开」；库不可用时得出同样的结论会把正常会话误判成死链。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TitleLookup {
    /// SQL 成功执行（库可读、表与列都在）。`false` 时其余字段无意义。
    pub queried: bool,
    /// `sessions` 里存在一条 `deleted_at IS NULL` 的该 id 行。
    pub present: bool,
    /// `custom_title` → `title` 的第一个非空值（已 trim）。空串按缺失处理。
    pub title: Option<String>,
}

impl TitleLookup {
    /// 库缺失 / 0 字节 / 打不开 / 结构不兼容 / 查询失败：调用方一律回退。
    fn unavailable() -> Self {
        Self::default()
    }

    /// 查询成功，但 `sessions` 里没有这一行（或只有 `deleted_at` 非空的删除行）。
    fn missing() -> Self {
        Self {
            queried: true,
            present: false,
            title: None,
        }
    }
}

/// 会话库位置：国内版 `~/.workbuddy/workbuddy.db`，国际版 `~/.workbuddy-ai/workbuddy.db`。
///
/// `home` 必须来自 `Collector.home`，这样 `WB_SHIFT_HOME` 沙箱自然生效：开发构建读的是
/// 沙箱里的（通常不存在的）库，从而稳定回退到载荷文案。
pub fn database_path(home: &Path, agent_type: &str) -> PathBuf {
    let dir = if agent_type == "workbuddy-ai" {
        ".workbuddy-ai"
    } else {
        ".workbuddy"
    };
    home.join(dir).join("workbuddy.db")
}

/// 空串与纯空白按缺失处理（客户端会用空串占位）。
fn trimmed(value: Option<String>) -> Option<String> {
    value
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

/// 对指定会话库做一次只读查询；任何失败都折算成 [`TitleLookup::unavailable`]。
///
/// 只读 `custom_title` / `title` 两列；`deleted_at IS NULL` 由 SQL 过滤，删除行与不存在
/// 的行在结果上等价（都是 `present == false`）。
pub fn lookup(database: &Path, session_id: &str) -> TitleLookup {
    // 0 字节文件是「客户端装了但还没登录」的正常形态，先按字节数挡掉：
    // 这样连连接都不建立，也不可能走到「只读打开顺手创建了空库」的边缘路径。
    let size = std::fs::metadata(database)
        .map(|meta| meta.len())
        .unwrap_or(0);
    if size == 0 || session_id.is_empty() {
        return TitleLookup::unavailable();
    }
    let Ok(db) = Connection::open_with_flags(
        database,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return TitleLookup::unavailable();
    };
    if db.busy_timeout(BUSY_TIMEOUT).is_err() {
        return TitleLookup::unavailable();
    }
    let row = (|| -> rusqlite::Result<Option<(Option<String>, Option<String>)>> {
        let mut statement = db.prepare(
            "SELECT custom_title, title FROM sessions WHERE id = ?1 AND deleted_at IS NULL",
        )?;
        let mut rows = statement.query([session_id])?;
        match rows.next()? {
            Some(row) => Ok(Some((row.get(0)?, row.get(1)?))),
            None => Ok(None),
        }
    })();
    match row {
        Ok(Some((custom_title, title))) => TitleLookup {
            queried: true,
            present: true,
            title: trimmed(custom_title).or_else(|| trimmed(title)),
        },
        Ok(None) => TitleLookup::missing(),
        // 表/列不存在（老版本客户端）或读失败：保持乐观，不回标题也不判死链。
        Err(_) => TitleLookup::unavailable(),
    }
}

/// 带 TTL 的标题缓存（键 = 档位 + 会话 id）。
#[derive(Default)]
pub struct Titles {
    entries: HashMap<String, (i64, TitleLookup)>,
}

impl Titles {
    pub fn new() -> Self {
        Self::default()
    }

    /// 取标题：命中 30 秒内的缓存直接返回，否则查库并记录。
    ///
    /// `time` 由调用方给（毫秒 epoch），和 hub 的事件时间同源，便于测试固定时钟。
    pub fn lookup(
        &mut self,
        home: &Path,
        agent_type: &str,
        session_id: &str,
        time: i64,
    ) -> TitleLookup {
        let key = format!("{agent_type}:{session_id}");
        if let Some((fetched_at, hit)) = self.entries.get(&key) {
            if time.saturating_sub(*fetched_at) < TTL_MS {
                return hit.clone();
            }
        }
        let hit = lookup(&database_path(home, agent_type), session_id);
        if self.entries.len() >= MAX_ENTRIES {
            let ttl = TTL_MS;
            self.entries
                .retain(|_, (fetched_at, _)| time.saturating_sub(*fetched_at) < ttl);
        }
        self.entries.insert(key, (time, hit.clone()));
        hit
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// 临时 home（用例自行清理）。
    struct Home(PathBuf);

    impl Home {
        fn new() -> Self {
            static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "wb-title-{}-{}-{}",
                std::process::id(),
                crate::now(),
                SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        /// 造一个只有 `sessions` 表的最小库（列与真实库一致的那三列）。
        fn database(&self, agent_type: &str, rows: &[(&str, &str, &str, bool)]) -> PathBuf {
            let path = database_path(&self.0, agent_type);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let db = Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE sessions (id TEXT PRIMARY KEY, title TEXT, custom_title TEXT, deleted_at TEXT);",
            )
            .unwrap();
            for (id, title, custom_title, deleted) in rows {
                db.execute(
                    "INSERT INTO sessions (id, title, custom_title, deleted_at) VALUES (?1, ?2, ?3, ?4)",
                    rusqlite::params![id, title, custom_title, if *deleted { Some("2026-11-28") } else { None }],
                )
                .unwrap();
            }
            path
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const SID: &str = "2db481ec-4265-46dc-a497-10b119927240";

    #[test]
    fn custom_title_wins_over_the_generated_title() {
        let home = Home::new();
        let db = home.database(
            "workbuddy",
            &[(SID, "自动摘要标题", "用户改过的名字", false)],
        );
        let hit = lookup(&db, SID);
        assert!(hit.queried);
        assert!(hit.present);
        assert_eq!(hit.title.as_deref(), Some("用户改过的名字"));
    }

    #[test]
    fn an_empty_custom_title_falls_back_to_title() {
        let home = Home::new();
        let db = home.database("workbuddy", &[(SID, "自动摘要标题", "   ", false)]);
        assert_eq!(lookup(&db, SID).title.as_deref(), Some("自动摘要标题"));
    }

    #[test]
    fn a_deleted_row_is_not_used_as_a_title_source() {
        let home = Home::new();
        let db = home.database("workbuddy", &[(SID, "删掉的会话", "删掉的名字", true)]);
        let hit = lookup(&db, SID);
        // 查询成功、但这一行不该复用：既不回标题，也说明它不可打开。
        assert!(hit.queried);
        assert!(!hit.present);
        assert_eq!(hit.title, None);
    }

    #[test]
    fn an_unknown_id_is_a_successful_query_without_a_row() {
        let home = Home::new();
        let db = home.database("workbuddy", &[]);
        let hit = lookup(&db, SID);
        assert_eq!(hit, TitleLookup::missing());
    }

    #[test]
    fn a_missing_or_zero_byte_database_falls_back_without_panicking() {
        let home = Home::new();
        // 完全不存在。
        assert_eq!(
            lookup(&database_path(&home.0, "workbuddy"), SID),
            TitleLookup::unavailable()
        );
        // 国际版未登录时会留下 0 字节文件。
        let empty = home.database("workbuddy-ai", &[]);
        std::fs::write(&empty, b"").unwrap();
        let hit = lookup(&empty, SID);
        assert!(!hit.queried);
        assert!(!hit.present);
        // 不是 SQLite 的垃圾文件同样只回退。
        std::fs::write(&empty, b"not a database").unwrap();
        assert!(!lookup(&empty, SID).queried);
    }

    #[test]
    fn a_table_without_deleted_at_is_treated_as_unavailable() {
        // 老版本客户端的库可能没有 `deleted_at`：宁可回退，也不能误判成「会话不存在」。
        let home = Home::new();
        let path = database_path(&home.0, "workbuddy");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let db = Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE sessions (id TEXT PRIMARY KEY, title TEXT);")
            .unwrap();
        db.execute(
            "INSERT INTO sessions (id, title) VALUES (?1, ?2)",
            rusqlite::params![SID, "旧库标题"],
        )
        .unwrap();
        let hit = lookup(&path, SID);
        assert!(!hit.queried);
        assert_eq!(hit.title, None);
    }

    #[test]
    fn the_international_edition_reads_its_own_database() {
        let home = Home::new();
        let db = home.database("workbuddy-ai", &[(SID, "international title", "", false)]);
        assert_eq!(
            database_path(&home.0, "workbuddy-ai"),
            home.0.join(".workbuddy-ai/workbuddy.db")
        );
        let mut titles = Titles::new();
        let hit = titles.lookup(&home.0, "workbuddy-ai", SID, 0);
        assert_eq!(hit.title.as_deref(), Some("international title"));
        // 国内版目录下没有库：同一 id 走另一档位仍然是「不可用」而不是「无此行」。
        assert!(!titles.lookup(&home.0, "workbuddy", SID, 0).queried);
        assert!(db.exists());
    }

    #[test]
    fn the_cache_serves_repeats_within_the_ttl_and_refreshes_after_it() {
        let home = Home::new();
        let db = home.database("workbuddy", &[(SID, "第一版", "", false)]);
        let mut titles = Titles::new();
        assert_eq!(
            titles
                .lookup(&home.0, "workbuddy", SID, 1_000)
                .title
                .as_deref(),
            Some("第一版")
        );
        // 换掉库里的标题：TTL 内仍然回缓存。
        let conn = Connection::open(&db).unwrap();
        conn.execute(
            "UPDATE sessions SET title = ?1 WHERE id = ?2",
            rusqlite::params!["第二版", SID],
        )
        .unwrap();
        drop(conn);
        assert_eq!(
            titles
                .lookup(&home.0, "workbuddy", SID, 1_000 + TTL_MS - 1)
                .title
                .as_deref(),
            Some("第一版")
        );
        // 过了 TTL 重新查库。
        assert_eq!(
            titles
                .lookup(&home.0, "workbuddy", SID, 1_000 + TTL_MS)
                .title
                .as_deref(),
            Some("第二版")
        );
    }

    #[test]
    fn lookups_never_write_to_the_client_database() {
        let home = Home::new();
        let db = home.database("workbuddy", &[(SID, "只读", "", false)]);
        let before = std::fs::metadata(&db).unwrap().len();
        let _ = lookup(&db, SID);
        let _ = lookup(&db, "00000000-0000-4000-8000-000000000000");
        assert_eq!(std::fs::metadata(&db).unwrap().len(), before);
        // 也绝不能顺手创建出另一个库。
        assert!(!database_path(&home.0, "workbuddy-ai").exists());
    }
}

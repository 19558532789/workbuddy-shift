//! Token 历史库（R9-01）：把每次**完整扫描**到的会话落盘，删除会话后仍能展示历史用量。
//!
//! 为什么需要：`token_stats` 每次打开页面重新扫 `~/.workbuddy/projects/**/*.jsonl`，只有
//! 进程内单文件解析缓存（见 `cache.rs`）。WorkBuddy 删除会话时通常连正文文件一起删，
//! 下次扫描就不再计入——用户看到的数字「凭空少了一截」。
//!
//! 本文件只负责**写入侧**（建表、upsert、标删、清空、概况）；把历史行合并回响应的是
//! `history_merge.rs`，设置面回包在 `history_settings.rs`。三者共用同一个库与同一套
//! `Totals::value()` 形状。
//!
//! 口径（与任务书 R9-01 一致）：
//! - 每个来源扫描**完整成功**后 upsert 本轮的会话（`last_seen_at = now`、清 `deleted_at`）；
//! - 按日 / 按模型 / 按小时行对该会话**先删后写**，避免重复累加；
//! - 只有「数据根可读 + 扫描完整」时，才把本次**未出现**的会话标 `deleted_at`；
//!   根缺失 / 扫描失败一律不判定（fail-open——否则一次读盘失败就会把整个来源标成已删除）；
//! - `keepDeleted`（`token_history.json`）关闭时**不再新增**「未出现」会话的删除标记，
//!   也不参与合并；已写入的行保留到用户点「清空已删除历史」；
//! - **不设自动保留上限**：用户不点清空就一直留着（体积在设置页展示）。
//!
//! 隐私：库里存会话标题、项目名、账号 uid。它**不进诊断包**（`diagnostics` 只收集
//! 账号库/配置，不遍历 store 下的 SQLite），标题也不写进任何日志：错误只报路径与 SQL 阶段。

use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::modules::config::{keep_deleted_enabled, store_dir_at, token_history_config_file_at};

use super::*;

/// 历史库文件名（与 `credit_ledger.db` 同级）。
const HISTORY_FILE: &str = "token_history.db";

/// 历史库路径：`<home>/.workbuddy-shift/token_history.db`（认 `WB_SHIFT_HOME`）。
pub fn history_path_at(home: &Path) -> PathBuf {
    store_dir_at(home).join(HISTORY_FILE)
}

fn open(path: &Path) -> Result<Connection, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("创建目录失败：{error}"))?;
    }
    let conn = Connection::open(path).map_err(|error| format!("打开历史库失败：{error}"))?;
    // WAL：统计页读库时不会阻塞下一次扫描的批量写。
    let _ = conn.pragma_update(None, "journal_mode", "WAL");
    let _ = conn.pragma_update(None, "synchronous", "NORMAL");
    // 历史库是**尽力而为**的附加数据：写不进去只影响「删除后还能看到」，不能拖慢或
    // 弄挂整次统计。busy_timeout 给一点余量后立刻失败，交给调用方降级。
    let _ = conn.busy_timeout(std::time::Duration::from_millis(500));
    ensure_schema(&conn)?;
    Ok(conn)
}

fn ensure_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS sessions (
            source        TEXT NOT NULL,
            session_id    TEXT NOT NULL,
            title         TEXT,
            project       TEXT NOT NULL DEFAULT '',
            uid           TEXT NOT NULL DEFAULT '',
            first_seen_at INTEGER,
            last_seen_at  INTEGER,
            deleted_at    INTEGER,
            totals_json   TEXT NOT NULL,
            hours_json    TEXT NOT NULL,
            PRIMARY KEY (source, session_id)
        );
        CREATE INDEX IF NOT EXISTS idx_token_history_deleted
            ON sessions(source, deleted_at);
        CREATE TABLE IF NOT EXISTS daily (
            source      TEXT NOT NULL,
            session_id  TEXT NOT NULL,
            date        TEXT NOT NULL,
            totals_json TEXT NOT NULL,
            PRIMARY KEY (source, session_id, date)
        );
        CREATE TABLE IF NOT EXISTS models (
            source      TEXT NOT NULL,
            session_id  TEXT NOT NULL,
            model       TEXT NOT NULL,
            totals_json TEXT NOT NULL,
            PRIMARY KEY (source, session_id, model)
        );
        CREATE TABLE IF NOT EXISTS daily_models (
            source      TEXT NOT NULL,
            session_id  TEXT NOT NULL,
            date        TEXT NOT NULL,
            model       TEXT NOT NULL,
            totals_json TEXT NOT NULL,
            PRIMARY KEY (source, session_id, date, model)
        );",
    )
    .map_err(|error| format!("建历史库表失败：{error}"))
}

/// 一个会话在**本轮扫描**中的完整快照（写入历史库的最小单位）。
///
/// `totals` / `daily` / `models` / `hours` 都是 `Totals::value()` 的形状：合并历史行时
/// 与实时行走同一套「逐字段相加 + 重算派生值」的逻辑，不需要第二套口径。
pub(super) struct SessionRecord {
    pub(super) session_id: String,
    pub(super) title: Option<String>,
    pub(super) project: String,
    pub(super) uid: String,
    pub(super) first_seen_at: Option<i64>,
    pub(super) last_seen_at: Option<i64>,
    pub(super) totals: Value,
    pub(super) daily: Vec<(String, Value)>,
    pub(super) models: Vec<(String, Value)>,
    pub(super) daily_models: Vec<(String, String, Value)>,
    pub(super) hours: Vec<(String, Value)>,
}

impl SessionRecord {
    /// 从扫描收集器的会话快照构造。
    ///
    /// `first_at` / `last_at` 回答「这个会话最早/最晚一次调用」，维度明细按会话留一份
    /// （被删掉后仍要能画进趋势图）。写成单一定构造函数而不是拆 `new` + 多个 setter：
    /// 落盘字段少一个，读出侧就会少一条曲线，集中在一处更好核对。
    pub(super) fn from_session(session: &SessionTotals) -> Self {
        let dims = &session.dims;
        let mut daily: Vec<(String, Value)> = dims
            .daily
            .iter()
            .map(|(date, totals)| (date.clone(), totals.value()))
            .collect();
        daily.sort_by(|left, right| left.0.cmp(&right.0));
        let mut models: Vec<(String, Value)> = dims
            .models
            .iter()
            .map(|(model, totals)| (model.clone(), totals.value()))
            .collect();
        models.sort_by(|left, right| left.0.cmp(&right.0));
        let mut daily_models: Vec<(String, String, Value)> = Vec::new();
        for (model, points) in &dims.daily_by_model {
            for (date, totals) in points {
                daily_models.push((date.clone(), model.clone(), totals.value()));
            }
        }
        daily_models.sort_by(|left, right| (&left.0, &left.1).cmp(&(&right.0, &right.1)));
        let mut hours: Vec<(String, Value)> = dims
            .hours
            .iter()
            .map(|(hour, totals)| (hour.clone(), totals.value()))
            .collect();
        hours.sort_by(|left, right| left.0.cmp(&right.0));
        Self {
            session_id: session.session_id.clone(),
            title: session.title.clone(),
            project: session.project.clone(),
            uid: session.uid.clone(),
            first_seen_at: session.first_at,
            last_seen_at: session.last_at,
            totals: session.totals.value(),
            daily,
            models,
            daily_models,
            hours,
        }
    }
}

/// 一轮统计的历史库写手（一次扫描只开一次库，避免每个来源都建连）。
///
/// 打开失败时**整体降级为不记录**：`open_at` 返回 `None`，调用方照常返回实时统计。
pub(super) struct Recorder {
    conn: Connection,
    keep_deleted: bool,
    now: i64,
}

impl Recorder {
    /// 按家目录打开历史库；`keep_deleted` 从 `token_history.json` 读。
    pub(super) fn open_at(home: &Path, now: i64) -> Option<Self> {
        let keep_deleted = keep_deleted_enabled(&load_token_history_config_at_home(home));
        let path = history_path_at(home);
        match open(&path) {
            Ok(conn) => Some(Self {
                conn,
                keep_deleted,
                now,
            }),
            Err(error) => {
                // 只报阶段与路径，不报任何会话内容。
                eprintln!(
                    "[token-history] 本次不记录历史（{}）：{error}",
                    path.display()
                );
                None
            }
        }
    }

    /// 写入一个来源本轮扫描到的会话，并按需标记已消失的会话。
    ///
    /// `complete` = 该来源的数据根存在且扫描正常返回（`parseErrors > 0` 仍算完整：
    /// 那只表示个别坏文件被跳过，不足以判定「所有未出现的会话都被删了」）。
    /// 写失败只记日志、返回错误的字符串给调用方（调用方可以忽略）。
    pub(super) fn record(
        &mut self,
        source: &str,
        complete: bool,
        records: &[SessionRecord],
    ) -> Result<(), String> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| format!("开启事务失败：{error}"))?;
        for record in records {
            upsert_session(&tx, source, record, self.now)?;
        }
        if complete && self.keep_deleted {
            mark_missing_deleted(&tx, source, records, self.now)?;
        }
        tx.commit()
            .map_err(|error| format!("提交历史库事务失败：{error}"))
    }

    /// 把历史库中**已删除**的会话合并进一个来源的响应，返回合并的会话条数。
    ///
    /// 关闭保留时直接返回 0：历史行留在库里（用户还能清空），但页面不再展示。
    /// 实时扫描命中的会话（同一 id 仍在磁盘上）一律跳过，避免与实时行重复计数。
    pub(super) fn merge(&self, source: &str, value: &mut Value) -> usize {
        if !self.keep_deleted {
            value["historicalSessions"] = json!(0);
            return 0;
        }
        match history_merge::merge_deleted(&self.conn, source, value) {
            Ok(count) => {
                value["historicalSessions"] = json!(count);
                count
            }
            Err(error) => {
                // 读失败按「没有历史」处理：页面照常显示实时数据。
                eprintln!("[token-history] 合并历史失败（{source}）：{error}");
                value["historicalSessions"] = json!(0);
                0
            }
        }
    }

    /// 库里的历史条数 / 已删除条数 / 文件体积（设置页展示用；不读任何会话内容）。
    pub(super) fn status(&self, path: &Path) -> Value {
        let total = self
            .conn
            .query_row("SELECT COUNT(*) FROM sessions", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap_or(0);
        let deleted = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM sessions WHERE deleted_at IS NOT NULL",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap_or(0);
        json!({
            "sessions": total,
            "deletedSessions": deleted,
            "bytes": std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0),
        })
    }
}

/// 把本轮某来源的会话快照写进历史库，并把已删除的会话并回响应。
///
/// 一行调用包住「写 + 读」两步：调用方顺序错（先合并后写）会让本轮新标记的删除
/// 晚一轮才显示，这类错误在编排层看不出来，所以固定成一次调用。
///
/// 写失败只记一行日志（不含会话内容）：历史库是**附加**数据，任何磁盘/锁问题都不该
/// 让整次统计失败。`complete` 决定「未出现的会话」是否可以标为已删除。
pub(super) fn record_and_merge(
    recorder: &mut Option<Recorder>,
    source: &str,
    complete: bool,
    sessions: &[SessionTotals],
    value: &mut Value,
) {
    record_source(recorder, source, complete, sessions);
    merge_source(recorder, source, value);
}

/// 把本轮某来源的会话快照写进历史库（`collect_statistics` 的唯一写入口）。
pub(super) fn record_source(
    recorder: &mut Option<Recorder>,
    source: &str,
    complete: bool,
    sessions: &[SessionTotals],
) {
    let Some(recorder) = recorder.as_mut() else {
        return;
    };
    let records: Vec<SessionRecord> = sessions.iter().map(SessionRecord::from_session).collect();
    if let Err(error) = recorder.record(source, complete, &records) {
        eprintln!("[token-history] 写入历史失败（{source}）：{error}");
    }
}

/// 把历史库里已删除的会话并进该来源的响应（没开历史库时只写 `historicalSessions: 0`）。
pub(super) fn merge_source(recorder: &Option<Recorder>, source: &str, value: &mut Value) {
    match recorder.as_ref() {
        Some(recorder) => {
            recorder.merge(source, value);
        }
        None => value["historicalSessions"] = json!(0),
    }
}

fn upsert_session(
    conn: &Connection,
    source: &str,
    record: &SessionRecord,
    now: i64,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO sessions
            (source, session_id, title, project, uid, first_seen_at, last_seen_at, deleted_at,
             totals_json, hours_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, ?8, ?9)
         ON CONFLICT(source, session_id) DO UPDATE SET
             title = excluded.title,
             project = excluded.project,
             uid = excluded.uid,
             first_seen_at = COALESCE(sessions.first_seen_at, excluded.first_seen_at),
             last_seen_at = excluded.last_seen_at,
             -- 云端回拉 / 副本恢复：实时命中说明会话又回来了，清掉删除标记。
             deleted_at = NULL,
             totals_json = excluded.totals_json,
             hours_json = excluded.hours_json",
        params![
            source,
            record.session_id,
            record.title,
            record.project,
            record.uid,
            record.first_seen_at,
            record.last_seen_at.or(Some(now)),
            record.totals.to_string(),
            Value::Object(record.hours.iter().cloned().collect()).to_string(),
        ],
    )
    .map_err(|error| format!("写入历史会话失败：{error}"))?;

    // 先删后写：同一会话的日/模型行是本轮全量重算的结果，直接覆盖才不会重复累加。
    conn.execute(
        "DELETE FROM daily WHERE source = ?1 AND session_id = ?2",
        params![source, record.session_id],
    )
    .map_err(|error| format!("清理历史按日行失败：{error}"))?;
    conn.execute(
        "DELETE FROM models WHERE source = ?1 AND session_id = ?2",
        params![source, record.session_id],
    )
    .map_err(|error| format!("清理历史按模型行失败：{error}"))?;
    conn.execute(
        "DELETE FROM daily_models WHERE source = ?1 AND session_id = ?2",
        params![source, record.session_id],
    )
    .map_err(|error| format!("清理历史按模型趋势行失败：{error}"))?;

    for (date, totals) in &record.daily {
        conn.execute(
            "INSERT INTO daily (source, session_id, date, totals_json) VALUES (?1, ?2, ?3, ?4)",
            params![source, record.session_id, date, totals.to_string()],
        )
        .map_err(|error| format!("写入历史按日行失败：{error}"))?;
    }
    for (model, totals) in &record.models {
        conn.execute(
            "INSERT INTO models (source, session_id, model, totals_json) VALUES (?1, ?2, ?3, ?4)",
            params![source, record.session_id, model, totals.to_string()],
        )
        .map_err(|error| format!("写入历史按模型行失败：{error}"))?;
    }
    for (date, model, totals) in &record.daily_models {
        conn.execute(
            "INSERT INTO daily_models (source, session_id, date, model, totals_json)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![source, record.session_id, date, model, totals.to_string()],
        )
        .map_err(|error| format!("写入历史按模型趋势行失败：{error}"))?;
    }
    Ok(())
}

/// 把本轮**没有出现**的会话标记为已删除。
///
/// 逐条 UPDATE 而不是一条 `NOT IN (...)`：日志多的用户单个来源有几千个会话，
/// 拼 SQL 会撞上 SQLite 的绑定参数上限；这里只在「确实有会话消失」时才产生写操作。
fn mark_missing_deleted(
    conn: &Connection,
    source: &str,
    records: &[SessionRecord],
    now: i64,
) -> Result<(), String> {
    let seen: HashSet<&str> = records
        .iter()
        .map(|record| record.session_id.as_str())
        .collect();
    let mut stmt = conn
        .prepare("SELECT session_id FROM sessions WHERE source = ?1 AND deleted_at IS NULL")
        .map_err(|error| format!("查询存活会话失败：{error}"))?;
    let rows = stmt
        .query_map([source], |row| row.get::<_, String>(0))
        .map_err(|error| format!("读取存活会话失败：{error}"))?;
    let missing: Vec<String> = rows
        .flatten()
        .filter(|session_id| !seen.contains(session_id.as_str()))
        .collect();
    drop(stmt);
    for session_id in &missing {
        conn.execute(
            "UPDATE sessions SET deleted_at = ?3 WHERE source = ?1 AND session_id = ?2",
            params![source, session_id, now],
        )
        .map_err(|error| format!("标记已删除会话失败：{error}"))?;
    }
    Ok(())
}

/// 读开关（注入家目录）：沙箱/单测都只碰 `<home>/.workbuddy-shift/token_history.json`。
fn load_token_history_config_at_home(home: &Path) -> Value {
    crate::modules::config::load_token_history_config_at(&token_history_config_file_at(home))
}

/// 删除所有**已删除**会话的历史（保留仍在磁盘上的会话）。
///
/// 返回删除的会话条数。这是设置页「清空已删除历史」的唯一实现点。
pub fn clear_deleted_at(home: &Path) -> Result<usize, String> {
    let path = history_path_at(home);
    if !path.is_file() {
        return Ok(0);
    }
    let conn = open(&path)?;
    let tx = conn
        .unchecked_transaction()
        .map_err(|error| format!("开启事务失败：{error}"))?;
    let removed = tx
        .execute("DELETE FROM sessions WHERE deleted_at IS NOT NULL", [])
        .map_err(|error| format!("删除已删除会话历史失败：{error}"))?;
    // 明细表按 (source, session_id) 孤立：会话行删掉后它们不会自动消失。
    tx.execute(
        "DELETE FROM daily WHERE NOT EXISTS (
             SELECT 1 FROM sessions s
              WHERE s.source = daily.source AND s.session_id = daily.session_id)",
        [],
    )
    .map_err(|error| format!("清理历史按日行失败：{error}"))?;
    tx.execute(
        "DELETE FROM models WHERE NOT EXISTS (
             SELECT 1 FROM sessions s
              WHERE s.source = models.source AND s.session_id = models.session_id)",
        [],
    )
    .map_err(|error| format!("清理历史按模型行失败：{error}"))?;
    tx.execute(
        "DELETE FROM daily_models WHERE NOT EXISTS (
             SELECT 1 FROM sessions s
              WHERE s.source = daily_models.source AND s.session_id = daily_models.session_id)",
        [],
    )
    .map_err(|error| format!("清理历史按模型趋势行失败：{error}"))?;
    tx.commit()
        .map_err(|error| format!("提交历史库事务失败：{error}"))?;
    Ok(removed)
}

/// 历史库概况（设置页展示行数与体积；不返回任何会话内容）。
pub fn status_at(home: &Path) -> Value {
    let path = history_path_at(home);
    match open(&path) {
        Ok(conn) => Recorder {
            conn,
            keep_deleted: true,
            now: 0,
        }
        .status(&path),
        Err(_) => json!({ "sessions": 0, "deletedSessions": 0, "bytes": 0 }),
    }
}

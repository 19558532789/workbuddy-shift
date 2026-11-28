//! Token 历史库（R9-01）：把每次**完整扫描**到的会话落盘，删除会话后仍能展示历史用量。
//!
//! 为什么需要：`token_stats` 每次打开页面重新扫 `~/.workbuddy/projects/**/*.jsonl`，只有
//! 进程内单文件解析缓存（见 `cache.rs`）。WorkBuddy 删除会话时通常连正文文件一起删，
//! 下次扫描就不再计入——用户看到的数字「凭空少了一截」。
//!
//! 口径（与任务书 R9-01 一致）：
//! - 每个来源扫描**完整成功**后 upsert 本轮的会话（`last_seen_at = now`、清 `deleted_at`）；
//! - 按日 / 按模型 / 按小时行对该会话**先删后写**，避免重复累加；
//! - 只有「数据根可读 + 扫描完整」时，才把本次**未出现**的会话标 `deleted_at`；
//!   根缺失 / 扫描失败一律不判定（fail-open——否则一次读盘失败就会把整个来源标成已删除）；
//! - `keepDeleted`（`token_history.json`）关闭时**不再新增**「未出现」会话的删除标记，
//!   也不参与合并；已写入的行保留到用户点「清空已删除历史」。
//!
//! 隐私：库里存会话标题、项目名、账号 uid。它**不进诊断包**（`diagnostics` 只收集
//! 账号库/配置，不遍历 store 下的 SQLite），标题也不写进任何日志：错误只报路径与 SQL 阶段。

use rusqlite::{params, Connection};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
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
                eprintln!("[token-history] 本次不记录历史（{}）：{error}", path.display());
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
        match self.deleted_sessions(source, value) {
            Ok(merged) => {
                let count = merged.len();
                apply_merged(value, merged);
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

    /// 读出该来源所有已删除会话，并跳过仍在实时结果里的 id。
    fn deleted_sessions(
        &self,
        source: &str,
        value: &Value,
    ) -> Result<Vec<HistoricalSession>, String> {
        let live: HashSet<&str> = value
            .get("sessions")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(|row| row.get("sessionId").and_then(Value::as_str))
                    .collect()
            })
            .unwrap_or_default();

        let mut stmt = self
            .conn
            .prepare(
                "SELECT session_id, title, project, uid, totals_json, hours_json
                   FROM sessions WHERE source = ?1 AND deleted_at IS NOT NULL",
            )
            .map_err(|error| format!("查询已删除会话失败：{error}"))?;
        let rows = stmt
            .query_map([source], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                ))
            })
            .map_err(|error| format!("读取已删除会话失败：{error}"))?;

        let mut sessions: Vec<HistoricalSession> = Vec::new();
        for row in rows {
            let (session_id, title, project, uid, totals_json, hours_json) =
                row.map_err(|error| format!("解析已删除会话失败：{error}"))?;
            if live.contains(session_id.as_str()) {
                continue;
            }
            let Some(totals) = parse_totals(&totals_json) else {
                continue;
            };
            let hours = parse_map(&hours_json);
            sessions.push(HistoricalSession {
                session_id,
                title,
                project,
                uid,
                totals,
                hours,
                daily: Vec::new(),
                models: Vec::new(),
                daily_models: Vec::new(),
            });
        }
        if sessions.is_empty() {
            return Ok(sessions);
        }

        // 逐会话明细：三条按 source 过滤的查询比「每个会话查一次」少两个数量级的往返。
        // 索引表用**自有 String** 做键：下面要 `&mut sessions[*index]` 写明细，
        // 借用 `session_id` 的 `&str` 键会把整个 Vec 冻住。
        let by_session: HashMap<String, usize> = sessions
            .iter()
            .enumerate()
            .map(|(index, session)| (session.session_id.clone(), index))
            .collect();
        let mut stmt = self
            .conn
            .prepare(
                "SELECT d.session_id, d.date, d.totals_json FROM daily d
                   JOIN sessions s ON s.source = d.source AND s.session_id = d.session_id
                  WHERE d.source = ?1 AND s.deleted_at IS NOT NULL",
            )
            .map_err(|error| format!("查询历史按日失败：{error}"))?;
        let rows = stmt
            .query_map([source], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(|error| format!("读取历史按日失败：{error}"))?;
        for row in rows.flatten() {
            if let Some(index) = by_session.get(row.0.as_str()) {
                if let Some(totals) = parse_totals(&row.2) {
                    sessions[*index].daily.push((row.1, totals));
                }
            }
        }

        let mut stmt = self
            .conn
            .prepare(
                "SELECT m.session_id, m.model, m.totals_json FROM models m
                   JOIN sessions s ON s.source = m.source AND s.session_id = m.session_id
                  WHERE m.source = ?1 AND s.deleted_at IS NOT NULL",
            )
            .map_err(|error| format!("查询历史按模型失败：{error}"))?;
        let rows = stmt
            .query_map([source], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(|error| format!("读取历史按模型失败：{error}"))?;
        for row in rows.flatten() {
            if let Some(index) = by_session.get(row.0.as_str()) {
                if let Some(totals) = parse_totals(&row.2) {
                    sessions[*index].models.push((row.1, totals));
                }
            }
        }

        let mut stmt = self
            .conn
            .prepare(
                "SELECT dm.session_id, dm.date, dm.model, dm.totals_json FROM daily_models dm
                   JOIN sessions s ON s.source = dm.source AND s.session_id = dm.session_id
                  WHERE dm.source = ?1 AND s.deleted_at IS NOT NULL",
            )
            .map_err(|error| format!("查询历史按模型趋势失败：{error}"))?;
        let rows = stmt
            .query_map([source], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .map_err(|error| format!("读取历史按模型趋势失败：{error}"))?;
        for row in rows.flatten() {
            if let Some(index) = by_session.get(row.0.as_str()) {
                if let Some(totals) = parse_totals(&row.3) {
                    sessions[*index].daily_models.push((row.1, row.2, totals));
                }
            }
        }
        Ok(sessions)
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

/// 历史库里的一个已删除会话（读取侧的中间结构）。
struct HistoricalSession {
    session_id: String,
    title: Option<String>,
    project: String,
    uid: String,
    totals: Value,
    hours: Map<String, Value>,
    daily: Vec<(String, Value)>,
    models: Vec<(String, Value)>,
    daily_models: Vec<(String, String, Value)>,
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

/// 把历史会话并进一份来源响应：总量 / 会话行 / 按日 / 按模型 / 按小时 / 项目 / 账号。
fn apply_merged(value: &mut Value, sessions: Vec<HistoricalSession>) {
    let Some(root) = value.as_object_mut() else {
        return;
    };
    for session in &sessions {
        add_totals(root.get_mut("summary"), &session.totals);

        let mut row = session.totals.clone();
        if let Some(row) = row.as_object_mut() {
            row.insert(
                "key".to_string(),
                json!(format!("{} · {}", session.project, session.session_id)),
            );
            row.insert("title".to_string(), json!(session.title));
            row.insert("project".to_string(), json!(session.project));
            row.insert("sessionId".to_string(), json!(session.session_id));
            row.insert("uid".to_string(), json!(session.uid));
            // 前端据此标「已删除（历史）」，CSV 也靠它区分历史行。
            row.insert("historical".to_string(), json!(true));
        }
        push_row(&mut *root, "sessions", row);

        for (date, totals) in &session.daily {
            push_grouped(root, "daily", date, totals);
        }
        for (model, totals) in &session.models {
            push_grouped(root, "models", model, totals);
        }
        for (hour, totals) in &session.hours {
            push_grouped(root, "hours", hour, totals);
        }
        push_grouped(root, "projects", &session.project, &session.totals);

        if let Some(map) = root.get_mut("dailyByModel").and_then(Value::as_object_mut) {
            for (date, model, totals) in &session.daily_models {
                let series = map
                    .entry(model.clone())
                    .or_insert_with(|| Value::Array(Vec::new()));
                if let Some(rows) = series.as_array_mut() {
                    push_row_in(rows, date, totals);
                }
            }
        }
        merge_account(root, session);
    }
    // 合并后行序失效：按总量倒序重排，保持与实时数据一致的展示顺序。
    sort_by_total(root, "sessions");
    sort_by_total(root, "daily");
    sort_by_total(root, "models");
    sort_by_total(root, "projects");
    sort_by_total(root, "hours");
}

fn merge_account(root: &mut Map<String, Value>, session: &HistoricalSession) {
    let Some(accounts) = root.get_mut("accounts").and_then(Value::as_array_mut) else {
        return;
    };
    let existing = accounts.iter().position(|row| {
        row.get("uid").and_then(Value::as_str).unwrap_or_default() == session.uid
    });
    let index = match existing {
        Some(index) => index,
        None => {
            accounts.push(json!({
                "uid": session.uid,
                "summary": json!({
                    "total": 0, "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0,
                    "uncachedInput": 0, "records": 0, "cacheHitRate": null
                }),
                "models": [], "projects": [], "daily": [], "dailyByModel": {}, "hours": [],
            }));
            accounts.len() - 1
        }
    };
    let Some(account) = accounts[index].as_object_mut() else {
        return;
    };
    add_totals(account.get_mut("summary"), &session.totals);
    for (date, totals) in &session.daily {
        push_grouped(account, "daily", date, totals);
    }
    for (model, totals) in &session.models {
        push_grouped(account, "models", model, totals);
    }
    for (hour, totals) in &session.hours {
        push_grouped(account, "hours", hour, totals);
    }
    push_grouped(account, "projects", &session.project, &session.totals);
    if let Some(map) = account.get_mut("dailyByModel").and_then(Value::as_object_mut) {
        for (date, model, totals) in &session.daily_models {
            let series = map
                .entry(model.clone())
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Some(rows) = series.as_array_mut() {
                push_row_in(rows, date, totals);
            }
        }
    }
}

/// 往 `Object[key]` 的分组数组里累加一行（同 key 相加，不同 key 追加）。
fn push_grouped(container: &mut Map<String, Value>, field: &str, key: &str, totals: &Value) {
    let Some(rows) = container.get_mut(field).and_then(Value::as_array_mut) else {
        return;
    };
    push_row_in(rows, key, totals);
}

fn push_row_in(rows: &mut Vec<Value>, key: &str, totals: &Value) {
    if let Some(existing) = rows.iter_mut().find(|row| {
        row.get("key").and_then(Value::as_str).unwrap_or_default() == key
    }) {
        add_totals(Some(existing), totals);
        return;
    }
    let mut row = totals.clone();
    if let Some(row) = row.as_object_mut() {
        row.insert("key".to_string(), json!(key));
    }
    rows.push(row);
}

fn push_row(root: &mut Map<String, Value>, field: &str, row: Value) {
    match root.get_mut(field).and_then(Value::as_array_mut) {
        Some(rows) => rows.push(row),
        None => {
            root.insert(field.to_string(), Value::Array(vec![row]));
        }
    }
}

/// 逐字段相加 + 重算派生值（`total` / `uncachedInput` / `cacheHitRate`）。
///
/// 派生值一律重算而不是相加：命中率相加没有意义，`total` 也不是三个数字的简单和
/// （口径见 `projection::Totals::value`）。
fn add_totals(target: Option<&mut Value>, extra: &Value) {
    let (Some(target), Some(extra)) = (target.and_then(Value::as_object_mut), extra.as_object())
    else {
        return;
    };
    for field in ["input", "output", "cacheRead", "cacheWrite", "records"] {
        let sum = target
            .get(field)
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .saturating_add(extra.get(field).and_then(Value::as_u64).unwrap_or(0));
        target.insert(field.to_string(), json!(sum));
    }
    let input = target.get("input").and_then(Value::as_u64).unwrap_or(0);
    let read = target.get("cacheRead").and_then(Value::as_u64).unwrap_or(0);
    let output = target.get("output").and_then(Value::as_u64).unwrap_or(0);
    let write = target.get("cacheWrite").and_then(Value::as_u64).unwrap_or(0);
    target.insert(
        "total".to_string(),
        json!(input.saturating_add(output).saturating_add(write)),
    );
    target.insert(
        "uncachedInput".to_string(),
        json!(input.saturating_sub(read)),
    );
    target.insert(
        "cacheHitRate".to_string(),
        if input > 0 {
            json!(read as f64 / input as f64)
        } else {
            Value::Null
        },
    );
}

fn sort_by_total(root: &mut Map<String, Value>, field: &str) {
    if let Some(rows) = root.get_mut(field).and_then(Value::as_array_mut) {
        rows.sort_by_key(|row| std::cmp::Reverse(total_value(row)));
    }
}

fn parse_totals(text: &str) -> Option<Value> {
    serde_json::from_str::<Value>(text).ok()
}

fn parse_map(text: &str) -> Map<String, Value> {
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|value| match value {
            Value::Object(map) => Some(map),
            _ => None,
        })
        .unwrap_or_default()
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
        .execute(
            "DELETE FROM sessions WHERE deleted_at IS NOT NULL",
            [],
        )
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

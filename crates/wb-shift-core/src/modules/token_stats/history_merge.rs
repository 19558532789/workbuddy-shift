//! Token 历史库的**读取侧**：把「已删除」的会话合并进一份来源响应。
//!
//! 与 `history.rs`（写入侧）按职责拆开：写入侧只回答「本轮扫到什么、谁不见了」，
//! 读取侧只回答「怎么把历史行拼回与实时数据同形的响应」。两侧共用同一个库与同一套
//! `Totals::value()` 形状，所以数字口径不会分叉；拆开是因为写入侧还要管表结构、
//! 事务与 fail-open 判定，两侧的失败语义完全不同（写失败可以整轮丢弃，读失败必须
//! 退回「没有历史」）。
//!
//! 合并的关键约束（R9-01）：
//! - 实时扫描命中的 `(source, session_id)` 一律跳过——同一份用量只能算一次；
//! - 历史行必须补齐 `summary` / `daily` / `models` / `dailyByModel` / `hours` /
//!   `projects` / `accounts`，只加总量会让趋势图与账号面板少一截；
//! - 合并后按总量重排，保持与实时数据一致的展示顺序。

use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

use super::*;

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

/// 读出该来源所有已删除会话并合并进 `value`，返回合并的会话条数。
///
/// `Err` 只表示读库失败；调用方按「没有历史」降级（页面照常显示实时数据）。
pub(super) fn merge_deleted(
    conn: &Connection,
    source: &str,
    value: &mut Value,
) -> Result<usize, String> {
    let sessions = {
        let live = live_session_ids(value);
        load_deleted_sessions(conn, source, &live)?
    };
    let count = sessions.len();
    if count > 0 {
        apply_merged(value, sessions);
    }
    Ok(count)
}

/// 实时结果里已有的会话 id：历史行命中这些 id 时必须跳过，否则同一份用量算两次。
fn live_session_ids(value: &Value) -> HashSet<String> {
    value
        .get("sessions")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|row| row.get("sessionId").and_then(Value::as_str))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn load_deleted_sessions(
    conn: &Connection,
    source: &str,
    live: &HashSet<String>,
) -> Result<Vec<HistoricalSession>, String> {
    let mut stmt = conn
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
        if live.contains(&session_id) {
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
    // 索引表用自有 `String` 做键：下面要 `&mut sessions[*index]` 写明细，
    // 借用 `session_id` 的 `&str` 键会把整个 Vec 冻住。
    let by_session: HashMap<String, usize> = sessions
        .iter()
        .enumerate()
        .map(|(index, session)| (session.session_id.clone(), index))
        .collect();

    let mut stmt = conn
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
    drop(stmt);

    let mut stmt = conn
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
    drop(stmt);

    let mut stmt = conn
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
        push_row(root, "sessions", row);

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

/// 账号面板也要算上历史会话，否则「按账号」合计与总量对不上。
fn merge_account(root: &mut Map<String, Value>, session: &HistoricalSession) {
    let Some(accounts) = root.get_mut("accounts").and_then(Value::as_array_mut) else {
        return;
    };
    let existing = accounts
        .iter()
        .position(|row| row.get("uid").and_then(Value::as_str).unwrap_or_default() == session.uid);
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
    if let Some(map) = account
        .get_mut("dailyByModel")
        .and_then(Value::as_object_mut)
    {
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
    if let Some(existing) = rows
        .iter_mut()
        .find(|row| row.get("key").and_then(Value::as_str).unwrap_or_default() == key)
    {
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
    let write = target
        .get("cacheWrite")
        .and_then(Value::as_u64)
        .unwrap_or(0);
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

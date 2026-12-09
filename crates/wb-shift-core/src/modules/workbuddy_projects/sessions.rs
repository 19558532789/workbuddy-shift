//! Reuse ordinary conversation linkage and apply the target project's native ID to its local rows.

use rusqlite::{params, OptionalExtension, TransactionBehavior};
use serde_json::Value;
use std::path::Path;

use crate::modules::{
    account, process,
    session::{self, SessionPaths},
    session_backup, session_groups,
    session_link::{self, MemberState, StoreState},
};

use super::model::{ProjectSession, SessionUpdate};

pub(super) fn preview(
    source: &Value,
    target: &Value,
    source_id: &str,
    target_id: Option<&str>,
) -> Result<Vec<ProjectSession>, String> {
    let variant = account::variant_of(source);
    let paths = SessionPaths::for_variant(variant);
    let source_uid = uid(source)?;
    let target_uid = uid(target)?;
    let store = match session_link::load_store(&paths) {
        StoreState::Ready(store) => Some(store),
        StoreState::Missing => None,
        StoreState::Unavailable(reason) => return Err(reason),
    };
    let source_rows = session::list_sessions_for_user(variant, &source_uid);
    let target_rows = session::list_sessions_for_user(variant, &target_uid);
    let mut result = Vec::new();
    for row in source_rows.as_array().into_iter().flatten() {
        if row["projectId"].as_str() != Some(source_id) {
            continue;
        }
        let Some(id) = row["id"].as_str() else {
            continue;
        };
        let title = row["title"].as_str().unwrap_or_default();
        let cwd = row["cwd"].as_str().unwrap_or_default();
        let history = row["hasHistory"].as_bool().unwrap_or(false);
        let local = row["projectTransport"].as_str() == Some("local");
        let mut item = ProjectSession {
            id: id.to_string(),
            title: title.to_string(),
            cwd: cwd.to_string(),
            has_history: history,
            target_project_bound: false,
            target_session_id: None,
            blocked: if !local {
                Some("这条会话没有可复制的 WorkBuddy 本地记录".into())
            } else if !history {
                Some("本机缺少会话正文".into())
            } else {
                None
            },
            sync: None,
        };
        if let Some(group) = store.as_ref().and_then(|store| {
            session_link::find_group_for_identity(store, variant, &source_uid, id)
        }) {
            let original = group.members.iter().find(|member| {
                member.session_id == id
                    && member.uid == source_uid
                    && member.state == MemberState::Active
                    && session_link::member_variant(group, member) == variant
            });
            let copy = session_link::active_member_for(group, &target_uid)
                .filter(|member| session_link::member_variant(group, member) == variant);
            if let (Some(original), Some(copy)) = (original, copy) {
                let row = target_rows
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|row| row["id"].as_str() == Some(copy.session_id.as_str()));
                if let Some(row) = row {
                    item.target_session_id = Some(copy.session_id.clone());
                    item.target_project_bound =
                        target_id.is_some() && row["projectId"].as_str() == target_id;
                    if row["projectId"]
                        .as_str()
                        .is_some_and(|id| Some(id) != target_id)
                    {
                        item.blocked = Some("目标副本已在另一个 WorkBuddy 项目中".into());
                    } else if item.blocked.is_none() {
                        let check = session_groups::preview_pair(
                            session_groups::SessionClient::Workbuddy,
                            None,
                            &group.id,
                            &original.member_id,
                            &copy.member_id,
                        );
                        if let Ok(check) = check {
                            let modes = check["availableModes"].as_array();
                            let available_mode = modes
                                .into_iter()
                                .flatten()
                                .find(|mode| mode.as_str() == Some("fastForward"));
                            item.sync = Some(SessionUpdate {
                                group_id: group.id.clone(),
                                source_member_id: original.member_id.clone(),
                                target_member_id: copy.member_id.clone(),
                                available_mode: available_mode
                                    .and_then(Value::as_str)
                                    .map(str::to_string),
                                state: check["verdict"]
                                    .as_str()
                                    .or_else(|| check["state"].as_str())
                                    .unwrap_or("unknown")
                                    .to_string(),
                                record_count: check["recordCount"].clone(),
                                extra_target_count: check["extraTargetCount"].as_u64(),
                                preview_token: check["previewToken"].as_str().map(str::to_string),
                            });
                        }
                    }
                }
            }
        }
        result.push(item);
    }
    Ok(result)
}

fn uid(account: &Value) -> Result<String, String> {
    account::get_str(account, "uid").ok_or_else(|| "账号缺少用户标识".into())
}

pub(super) fn ensure_target_available(target: &Value) -> Result<(), String> {
    let variant = account::variant_of(target);
    let paths = SessionPaths::for_variant(variant);
    if process::is_workbuddy_running(variant)
        && session::current_user_uid_at(&paths.auth_file)
            .is_none_or(|current| uid(target).as_deref() == Ok(current.as_str()))
    {
        return Err(session::SESSION_COPY_APP_RUNNING.into());
    }
    require_project_schema(&paths)?;
    Ok(())
}

fn require_project_schema(paths: &SessionPaths) -> Result<rusqlite::Connection, String> {
    let db = paths.workbuddy_db();
    let conn =
        session::open_db(&db, true).ok_or_else(|| "没有可用的 WorkBuddy 会话库".to_string())?;
    conn.prepare("SELECT project_id, space_id FROM sessions LIMIT 0")
        .map_err(|_| "当前 WorkBuddy 会话库不支持原生项目归属".to_string())?;
    Ok(conn)
}

pub(super) struct SessionResult {
    pub bound: usize,
    pub synced: usize,
}

pub(super) fn apply(
    source: &Value,
    target: &Value,
    target_id: &str,
    selected: &[ProjectSession],
    backup_dir: &Path,
) -> Result<SessionResult, String> {
    if selected.is_empty() {
        return Ok(SessionResult {
            bound: 0,
            synced: 0,
        });
    }
    ensure_target_available(target)?;
    let ids: Vec<_> = selected.iter().map(|row| row.id.clone()).collect();
    let report = session::copy_sessions_cross(source, target, &ids, false)?;
    if report["needsRecovery"].as_bool() == Some(true)
        || report["errors"]
            .as_array()
            .is_some_and(|items| !items.is_empty())
    {
        return Err("部分项目会话未完成复制，请处理会话问题后刷新预览".into());
    }
    let targets = selected
        .iter()
        .map(|row| {
            report["copied"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|copy| copy["id"].as_str() == Some(row.id.as_str()))
                .and_then(|copy| copy["newId"].as_str())
                .or_else(|| {
                    report["alreadyLinked"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|copy| copy["id"].as_str() == Some(row.id.as_str()))
                        .and_then(|copy| copy["sessionId"].as_str())
                })
                .map(str::to_string)
                .ok_or_else(|| format!("会话「{}」没有可核验的目标副本", row.title))
        })
        .collect::<Result<Vec<_>, _>>()?;
    bind(target, target_id, &targets, backup_dir)?;
    let mut synced = 0;
    for row in selected {
        let Some(sync) = row
            .sync
            .as_ref()
            .filter(|sync| sync.available_mode.as_deref() == Some("fastForward"))
        else {
            continue;
        };
        let Some(token) = sync.preview_token.as_deref() else {
            return Err(format!("会话「{}」已变化，请重新预览", row.title));
        };
        let report = session_groups::sync_pair(
            session_groups::SessionClient::Workbuddy,
            None,
            &sync.group_id,
            &sync.source_member_id,
            &sync.target_member_id,
            token,
            "fastForward",
            false,
            false,
        )?;
        if report["synced"].as_array().is_none_or(Vec::is_empty) {
            return Err(format!("会话「{}」未同步完成，请刷新预览", row.title));
        }
        synced += 1;
    }
    Ok(SessionResult {
        bound: targets.len(),
        synced,
    })
}

fn bind(target: &Value, project_id: &str, ids: &[String], backup_dir: &Path) -> Result<(), String> {
    let variant = account::variant_of(target);
    let paths = SessionPaths::for_variant(variant);
    let _lock = session_link::try_acquire_variant_ops_lock(&paths, variant)?;
    ensure_target_available(target)?;
    let uid = uid(target)?;
    let db = paths.workbuddy_db();
    std::fs::create_dir_all(backup_dir)
        .map_err(|error| format!("会话归属备份目录创建失败：{error}"))?;
    session::snapshot_workbuddy_db(&db, &backup_dir.join("workbuddy.db"))?;
    let mut conn = session::open_db(&db, false).ok_or_else(|| "无法打开目标会话库".to_string())?;
    session_backup::ensure_full_synchronous(&conn)?;
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(db_error)?;
    for id in ids {
        let row = tx.query_row(
            "SELECT project_id, transport FROM sessions WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL",
            params![id, uid],
            |row| Ok((row.get::<_, Option<String>>(0)?, row.get::<_, Option<String>>(1)?)),
        ).optional().map_err(db_error)?;
        let Some((current, transport)) = row else {
            return Err("目标副本已不存在或归属已变，请重新预览".into());
        };
        if transport.as_deref() != Some("local") {
            return Err("目标副本并非本地会话，无法更改项目归属".into());
        }
        if let Some(current) = current.filter(|id| !id.is_empty() && id != "-1") {
            if current == project_id {
                continue;
            }
            return Err("目标副本已在另一个项目中，请重新预览".into());
        }
        let updated = tx
            .execute(
                // 项目会话在 WorkBuddy 里没有 space 归属（space 是客户端的普通分组）。
                // 复用旧副本时必须同时清空 space_id，否则 project_id + seed space 会双重归属，
                // 客户端可能继续按分组展示。
                "UPDATE sessions SET project_id = ?1, space_id = NULL \
             WHERE id = ?2 AND user_id = ?3 AND deleted_at IS NULL",
                params![project_id, id, uid],
            )
            .map_err(db_error)?;
        if updated != 1 {
            return Err("目标副本归属发生变化，请重新预览".into());
        }
    }
    tx.commit().map_err(db_error)?;
    session::invalidate_list_cache();
    Ok(())
}

fn db_error(error: rusqlite::Error) -> String {
    format!("本地会话归属写入失败：{error}")
}

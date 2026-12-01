//! 会话复制：旧目录树复制入口 + 新版会话库的「真复制」（生成新 id）编排。
//!
//! 两套存储的复制语义不同，这里按 [`CopyItem::store`] 分流：
//!
//! - **旧目录树**（`store` 为 `None`）：沿用插件内核，默认沿用源会话 id、冲突才重随机；
//! - **新版会话库**（`store == "db"`）：**必须生成新 id**——库里一条会话只属于一个账号，
//!   沿用源 id 就等于改归属，源账号会立刻看不到它，「关联会话」也就没有第二份可同步。
//!
//! 两类条目可以同时出现在一次请求里（旧会话与新会话一起勾选），报告合并成同一形状。

use super::content;
use super::conversations;
use super::*;
use crate::modules::session_link::ContentState;

/// 把勾选的会话复制到目标账号（默认沿用源会话 id，目标已有同 id 时才重随机）。返回复制报告。
///
/// 源端（数据根 + 当前登录 uid）由 [`copy_source`] 在关闭 IDE **之前**解析后传入；
/// 备份根固定为 `<工具存储根>/backups/<backup_kind>/<本次操作唯一的目录>/`（供人工回滚）。
pub(crate) fn copy_codebuddy_ide_sessions(
    root: &std::path::Path,
    source_uid: &str,
    target_uid: &str,
    items: &[CopyItem],
) -> Result<Value, String> {
    // 唯一目录：同一秒内连做两次复制必须留下两份索引备份（见 `modules::backup`）。
    let backup_root = crate::modules::backup::new_backup_dir(
        &backup_dir().join(CODEBUDDY_IDE_STORE.backup_kind),
    )?;
    copy_codebuddy_ide_sessions_in(root, &backup_root, source_uid, target_uid, items)
}

/// 复制内核入口（源端与备份根已解析）：旧库交给共用内核，新库走「真复制」。
pub(crate) fn copy_codebuddy_ide_sessions_in(
    root: &std::path::Path,
    backup_root: &std::path::Path,
    source_uid: &str,
    target_uid: &str,
    items: &[CopyItem],
) -> Result<Value, String> {
    let (db_items, legacy_items): (Vec<&CopyItem>, Vec<&CopyItem>) = items
        .iter()
        .partition(|item| item.store.as_deref() == Some(conversations::STORE_DB));
    // 只有新库条目时不必进旧内核（它会按工作区索引扫盘，扫不到还会把条目记成「源会话目录
    // 不存在」，把一次正常的新库复制报成错误）。
    let mut report = if legacy_items.is_empty() {
        json!({
            "sourceUid": source_uid,
            "targetUid": target_uid,
            "copied": [],
            "skipped": [],
            "errors": [],
        })
    } else {
        let legacy: Vec<CopyItem> = legacy_items.into_iter().cloned().collect();
        vscode_session::copy_sessions_in_with(
            CODEBUDDY_IDE_STORE,
            IDE_COPY,
            root,
            backup_root,
            source_uid,
            target_uid,
            &legacy,
        )?
    };
    if db_items.is_empty() {
        return Ok(report);
    }
    let extra = copy_db_sessions(source_uid, target_uid, &db_items)?;
    // 旧库没有条目时，共用内核返回的 `sourceUid` / `targetUid` 仍然有用；这里只并入三类清单。
    for key in ["copied", "skipped", "errors"] {
        if let Some(extra_items) = extra.get(key).and_then(Value::as_array) {
            if extra_items.is_empty() {
                continue;
            }
            match report.get_mut(key).and_then(Value::as_array_mut) {
                Some(list) => list.extend(extra_items.iter().cloned()),
                None => report[key] = Value::Array(extra_items.clone()),
            }
        }
    }
    if let Some(paths) = extra.get("backup").cloned() {
        report["dbBackup"] = paths;
    }
    Ok(report)
}

/// 新版会话库的批量真复制：逐条生成新 id，单条失败只记进 `errors`，不影响其余条目。
///
/// 写库前先 `VACUUM INTO` 备份（与切号迁移同一份备份位置）：插入新行是结构性写入，
/// 出问题时用户至少能拿回一份完整快照。
fn copy_db_sessions(
    source_uid: &str,
    target_uid: &str,
    items: &[&CopyItem],
) -> Result<Value, String> {
    if !conversations::available() {
        return Err(
            "未找到新版 CodeBuddy 会话库（~/.codebuddy/codebuddy.db），无法复制升级后的会话。\
             请先打开 CodeBuddy IDE 或 CLI 一次。"
                .to_string(),
        );
    }
    let db = conversations::db_path()
        .ok_or_else(|| "未找到 CodeBuddy 会话库（~/.codebuddy/codebuddy.db）".to_string())?;
    let projects = conversations::projects_root()
        .ok_or_else(|| "未找到 CodeBuddy 会话正文目录（~/.codebuddy/projects）".to_string())?;
    copy_db_sessions_in(
        &db,
        &projects,
        &backup::db_backup_root(),
        source_uid,
        target_uid,
        items,
    )
}

/// [`copy_db_sessions`] 的可测实现：显式传入会话库、正文根与备份 kind 根。
///
/// 备份是**整批前置条件**：备份不成 → 直接 `Err`，一条正文都不写、库里一行都不加。
///
/// 每条真复制成功后写一条归属边界（R10-02b）：副本继承了来源的整份历史，没有这条边界，
/// 复制前的历史会跟着副本翻到目标账号名下。
pub(crate) fn copy_db_sessions_in(
    db: &std::path::Path,
    projects: &std::path::Path,
    backup_root: &std::path::Path,
    source_uid: &str,
    target_uid: &str,
    items: &[&CopyItem],
) -> Result<Value, String> {
    // 归属边界的时刻：在**整批操作开始前**取一次，整批共用。
    //
    // 语义上它划的是「复制开始之前的历史归来源账号，之后新增的归目标账号」；用写盘后的
    // 时间（甚至每条各取一次）会把「复制期间写进副本的行」也算成来源历史，而且让同一批
    // 条目之间出现没有意义的边界差异。整批共用一个时刻，段的边界才与用户看到的一次
    // 「复制」动作对齐。
    let boundary_ms = crate::modules::config::now_ms();
    // 归属索引落在工具存储根下：由备份根（`<store>/backups/<kind>`）反推。
    // 反推不出来（单测注入的临时备份目录）就整块跳过——宁可不写，也不把索引写到不相干的
    // 目录里污染用户的真实存储。
    let origin_store_root = crate::modules::usage_origin::store_root_from_backup_root(backup_root);
    let backup = backup::backup_database_in(db, backup_root)
        .map_err(|error| format!("{error}，已停止复制（未写入任何会话）"))?;
    let mut copied: Vec<Value> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    let mut errors: Vec<Value> = Vec::new();
    for item in items {
        let source_id = item.conversation_id.as_str();
        match content::read_content_in(projects, source_id) {
            ContentState::Ready(_) => {}
            ContentState::Missing => {
                skipped.push(
                    json!({ "id": source_id, "error": "来源会话正文缺失", "store": conversations::STORE_DB }),
                );
                continue;
            }
            ContentState::Unavailable(reason) => {
                skipped.push(
                    json!({ "id": source_id, "error": reason, "store": conversations::STORE_DB }),
                );
                continue;
            }
        }
        let new_id = content::id_shape_of(source_id).new_id();
        match content::copy_conversation_in(
            db,
            projects,
            source_id,
            target_uid,
            &new_id,
            NORMALIZE_REASON_COPY,
        ) {
            Ok(done) => {
                // 行与正文都已经落盘、写后自检也过了：这时才写归属边界。写不进去只影响
                // 归属（退回「文件自身 uid」），**不得**把一次成功的复制报成失败——
                // `record_copy_quiet` 的签名里没有 `Result`，从类型上就不可能冒泡。
                if let Some(store_root) = &origin_store_root {
                    crate::modules::usage_origin::record_copy_quiet(
                        store_root,
                        crate::modules::usage_origin::NS_CODEBUDDY_LIB,
                        &done.new_id,
                        crate::modules::usage_origin::NS_CODEBUDDY_LIB,
                        source_id,
                        boundary_ms,
                        source_uid,
                    );
                }
                copied.push(content::copy_report_item(
                    &item.workspace_hash,
                    source_id,
                    &done.new_id,
                ));
            }
            // `store` 让前端按**条目**取词：这一条是新库的真复制（不是切号迁移），
            // 失败时不能笼统说成「未迁移」。
            Err(error) => errors
                .push(json!({ "id": source_id, "error": error, "store": conversations::STORE_DB })),
        }
    }
    Ok(json!({
        "sourceUid": source_uid,
        "targetUid": target_uid,
        "copied": copied,
        "skipped": skipped,
        "errors": errors,
        "backup": backup.to_string_lossy(),
    }))
}

/// 复制时对「末条停在 incomplete」的归一留痕原因（与 WorkBuddy 侧同一词表）。
const NORMALIZE_REASON_COPY: &str = "copy normalize";

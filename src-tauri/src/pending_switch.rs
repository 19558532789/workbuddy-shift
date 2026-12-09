//! 自动脱离重启：被 self_guard 拒绝的切号请求落盘为 `runtime/pending-switch.json`，
//! 拉起新实例后由启动流程续跑（ISS-03）。
//!
//! 请求传递**只走文件**，不走命令行参数：命令行在进程列表 / 快捷方式里可见，且
//! 重启链路不保证参数原样带到。幂等由 `requestId`（uuid v4）保证：同一 requestId
//! 只执行一次；记录超过 2 分钟窗口不再执行。
//!
//! 边界：core 的拒绝点不动；本模块只在宿主层接住拒绝、写盘、交棒，以及新实例启动时
//! 读取并续跑。续跑失败保留请求文件并广播提示，成功后删除。

use std::path::PathBuf;

use serde_json::Value;
use tauri::Emitter;
use wb_shift_core::modules::{account, config, error_log, session, switch, variant::WbVariant};

/// 待执行切换的有效窗口（毫秒）：超过即视为过期，不再续跑。
const PENDING_WINDOW_MS: i64 = 120_000;
/// 已执行 requestId 列表保留的条数（防文件无限增长）。
const PROCESSED_CAP: usize = 50;

/// 待续跑的切号请求（持久化形状，JSON 字段名按前端约定 camelCase）。
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct PendingSwitchRecord {
    request_id: String,
    account_id: String,
    variant: String,
    restart: bool,
    copy_session_ids: Vec<String>,
    sync_selections: Value,
    archive_claimed: bool,
    created_at: i64,
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ProcessedIndex {
    request_ids: Vec<String>,
}

fn runtime_dir() -> PathBuf {
    config::store_dir().join("runtime")
}

fn pending_path() -> PathBuf {
    runtime_dir().join("pending-switch.json")
}

fn processed_path() -> PathBuf {
    runtime_dir().join("processed-switches.json")
}

/// 窗口与幂等判定（纯函数，便于单测）。
///
/// `now - createdAt <= PENDING_WINDOW_MS` 且 `requestId` 未在已执行列表中。
fn is_eligible(created_at: i64, now: i64, processed: &[String], request_id: &str) -> bool {
    now.saturating_sub(created_at) <= PENDING_WINDOW_MS
        && !processed.iter().any(|id| id == request_id)
}

fn read_pending() -> Option<PendingSwitchRecord> {
    let text = std::fs::read_to_string(pending_path()).ok()?;
    serde_json::from_str::<PendingSwitchRecord>(&text).ok()
}

fn read_processed() -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(processed_path()) else {
        return Vec::new();
    };
    serde_json::from_str::<ProcessedIndex>(&text)
        .ok()
        .map(|index| index.request_ids)
        .unwrap_or_default()
}

fn clear_pending() -> std::io::Result<()> {
    match std::fs::remove_file(pending_path()) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn mark_processed(request_id: &str) {
    let mut index = ProcessedIndex {
        request_ids: read_processed(),
    };
    if !index.request_ids.iter().any(|id| id == request_id) {
        index.request_ids.push(request_id.to_string());
    }
    let len = index.request_ids.len();
    if len > PROCESSED_CAP {
        index.request_ids.drain(0..len - PROCESSED_CAP);
    }
    let Ok(text) = serde_json::to_string_pretty(&index) else {
        return;
    };
    let _ = std::fs::create_dir_all(runtime_dir());
    let _ = config::atomic_write(&processed_path(), &text);
}

/// 接住 self_guard 拒绝：写待执行请求 → 放弃单例身份 → explorer 拉起新实例 → 退出旧进程。
///
/// 写盘失败 / 拉不起新实例时回滚请求文件并返回错误，由调用方把**原拒绝文案**退回前端；
/// 不在此改 core 拒绝点、不改错误文案语义。
pub(crate) fn persist_and_restart(
    app: &tauri::AppHandle,
    account_id: &str,
    restart: bool,
    copy_session_ids: &[String],
    sync_selections: &Value,
    archive_claimed: bool,
) -> Result<(), String> {
    let variant = account::find_account(account_id)
        .map(|acc| WbVariant::from_account(&acc).as_str().to_string())
        .unwrap_or_default();
    let record = PendingSwitchRecord {
        request_id: uuid::Uuid::new_v4().to_string(),
        account_id: account_id.to_string(),
        variant,
        restart,
        copy_session_ids: copy_session_ids.to_vec(),
        sync_selections: sync_selections.clone(),
        archive_claimed,
        created_at: config::now_ms(),
    };

    let pending = pending_path();
    std::fs::create_dir_all(runtime_dir()).map_err(|e| format!("创建运行时目录失败: {e}"))?;
    let text =
        serde_json::to_string_pretty(&record).map_err(|e| format!("序列化待执行切换失败: {e}"))?;
    config::atomic_write(&pending, &text).map_err(|e| format!("写入待执行切换失败: {e}"))?;

    // 先放弃单例身份（删除 socket / 释放 flock）再交棒：否则新进程可能抢锁失败、
    // 旧进程已退，应用彻底消失。与 `commands/system.rs` 的重启口径一致。
    #[cfg(desktop)]
    tauri_plugin_single_instance::destroy(app);

    let exe = std::env::current_exe().map_err(|e| format!("无法定位应用程序: {e}"))?;
    match std::process::Command::new("explorer.exe").arg(&exe).spawn() {
        Ok(_) => {
            std::process::exit(0);
        }
        Err(e) => {
            // 已经放弃单例身份：回滚请求文件，把原拒绝文案退回前端。
            let _ = clear_pending();
            Err(format!("启动新实例失败: {e}"))
        }
    }
}

/// 新实例启动时调用：有待续跑请求且在窗口内、未执行过 → 续跑一次；成功删盘，失败留盘并广播。
pub(crate) fn resume_if_pending(app: &tauri::AppHandle) {
    let app = app.clone();
    let Some(record) = read_pending() else {
        return;
    };
    let now = config::now_ms();
    let processed = read_processed();
    if !is_eligible(record.created_at, now, &processed, &record.request_id) {
        // 过期记录清掉残留；已执行过的记录也一并清掉（幂等清单里已有 requestId）。
        let _ = clear_pending();
        return;
    }

    let sync_selections = match session::parse_sync_selections(Some(&record.sync_selections)) {
        Ok(selections) => selections,
        Err(error) => {
            let detail = format!(
                "待续跑切换的同步选择解析失败: {error}（requestId {}）",
                record.request_id
            );
            error_log::record("backend", "自动重启切号未完成", &detail);
            let _ = app.emit(
                "pending-switch-failed",
                serde_json::json!({ "message": format!("上次自动重启的切号未完成：{error}") }),
            );
            return;
        }
    };

    let progress_app = app.clone();
    let progress: switch::ProgressFn = Box::new(move |message| {
        let _ = progress_app.emit("switch-progress", serde_json::json!({ "message": message }));
    });

    match switch::switch_account(
        Some(&progress),
        &record.account_id,
        record.restart,
        false,
        &record.copy_session_ids,
        &sync_selections,
        Some(record.archive_claimed),
        false,
    ) {
        Ok(_) => {
            let _ = clear_pending();
            mark_processed(&record.request_id);
        }
        Err(error) => {
            // 失败保留请求文件：本轮启动不再重试，等下一轮启动按窗口判定；同时落日志 + 广播。
            let detail = format!("{error}（requestId {}）", record.request_id);
            error_log::record("backend", "自动重启切号未完成", &detail);
            let _ = app.emit(
                "pending-switch-failed",
                serde_json::json!({ "message": format!("上次自动重启的切号未完成：{error}") }),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 窗口内且未执行过 → 可续跑。
    #[test]
    fn eligible_when_fresh_and_unprocessed() {
        assert!(is_eligible(1_000, 60_000, &[], "req-1"));
    }

    /// 超过 2 分钟窗口 → 不执行。
    #[test]
    fn ineligible_when_stale() {
        assert!(!is_eligible(1_000, 121_001, &[], "req-1"));
    }

    /// 同一 requestId 已执行过 → 不重复执行（幂等）。
    #[test]
    fn ineligible_when_already_processed() {
        assert!(!is_eligible(1_000, 5_000, &["req-1".to_string()], "req-1"));
        assert!(is_eligible(
            1_000,
            5_000,
            &["req-other".to_string()],
            "req-1"
        ));
    }
}

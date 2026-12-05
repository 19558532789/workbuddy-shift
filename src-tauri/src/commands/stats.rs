//! 积分、Token 统计与 token 刷新。
//!
//! 唯一 Tauri IPC 边界的一部分；只做参数解析、边界校验与错误字符串化，业务逻辑在 wb-shift-core。

use serde_json::Value;
use wb_shift_core::modules::variant::WbVariant;
use wb_shift_core::modules::{account, credit_usage, credits, refresh, token_stats};

/// POST /api/credits —— 查询单账号积分资源及到期时间。
#[tauri::command]
pub async fn get_credit_expiry(account_id: String) -> Result<Value, String> {
    let acc = account::find_account(&account_id).ok_or("账号不存在")?;
    Ok(credits::get_credit_expiry(&acc).await)
}

/// GET /api/credits/stats —— 本地快照与官方请求用量统计。
/// `refresh = true` 时才重新请求官方用量；默认读缓存。
/// `range`：`30d`（默认）/ `90d` / `all`（走本地账本）。
#[tauri::command]
pub async fn get_credit_statistics(refresh: Option<bool>, range: Option<String>) -> Value {
    credit_usage::get_statistics(refresh.unwrap_or(false), range.as_deref()).await
}

/// POST /api/refresh-official-usage —— 只采集官方用量（单飞 + 内存/磁盘缓存）。
#[tauri::command]
pub async fn refresh_official_usage() -> Result<Value, String> {
    let accounts = account::load_accounts();
    Ok(wb_shift_core::modules::official_usage::refresh_official_usage(&accounts).await)
}

#[tauri::command]
pub async fn get_token_statistics(days: Option<i64>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || token_stats::get_statistics(days))
        .await
        .map_err(|error| format!("扫描 Token 统计失败: {error}"))
}

/// GET /api/token-history/config —— 「已删除会话的统计」开关 + 历史库概况。
///
/// 回包 = `{keepDeleted, defaults:{keepDeleted}, status:{sessions,deletedSessions,bytes}}`，
/// 与 HTTP 端逐字段同形（DTO 见 `wb-shift-server` 的同名 handler）。
/// 走 `spawn_blocking`：要读 SQLite 计数，不该占用 async 线程。
#[tauri::command]
pub async fn get_token_history_config() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(token_stats::get_token_history_config)
        .await
        .map_err(|error| format!("读取已删除会话统计设置失败: {error}"))
}

/// POST /api/token-history/config —— 保存开关，回包与读取同形。
#[tauri::command]
pub async fn save_token_history_config(config: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || token_stats::save_token_history_config(&config))
        .await
        .map_err(|error| format!("保存已删除会话统计设置失败: {error}"))?
}

/// POST /api/token-history/clear —— 清空已删除历史（只删 `deleted_at` 非空的会话）。
///
/// 回包 = 最新设置项 + `removed`（本次删掉的会话条数）。
#[tauri::command]
pub async fn clear_deleted_token_history() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(token_stats::clear_deleted_token_history)
        .await
        .map_err(|error| format!("清空已删除会话历史失败: {error}"))?
}

/// POST /api/refresh-token —— 单账号刷新 token。
///
/// 响应投影由 core 的 `refresh::refresh_result_meta` 统一提供（与 HTTP 端逐字段同形）：
/// 抢不到凭据写入锁时额外带 `refreshSkipped` / `refreshSkippedReason`（issue #202）。
#[tauri::command]
pub async fn refresh_account_token(account_id: String) -> Result<Value, String> {
    let acc = account::find_account(&account_id).ok_or("账号不存在")?;
    let fresh = refresh::refresh_account_token(acc).await;
    Ok(refresh::refresh_result_meta(&fresh))
}

/// POST /api/keepalive/run —— 手动串行续期可处理账号。
///
/// `variant` 是**可选作用范围**（Q19）：
/// - 不传（`None`）= 全量账号库，与改造前逐字一致，旧调用方与后台轮次都走这条；
/// - 传 `cn` / `ai` = 只续该档位，供账号页「续期当前档位（N）」使用 —— 手动续期是
///   界面动作，范围必须与用户看得见的列表一致（后台 `run_keepalive_cycle` 仍全量）。
///
/// 非法取值返回 `Err(String)`（前端行内展示），**不**静默回落国内版：回落会让
/// 「以为全刷了 / 以为刷了国际版」变成一次真实的漏刷。
///
/// 返回值是 core `refresh::run_keepalive_now` 的 **JSON 原样透传**（本层不投影、不裁剪），
/// 因此 Q7 新增的 `reason` / `runningSinceMs` / `runningForMs` / `lockError` 与 HTTP
/// `POST /api/keepalive/run` 逐字段同形 —— 加字段不需要改这一层，也不会漏掉某个宿主。
#[tauri::command]
pub async fn run_keepalive_now(
    app: tauri::AppHandle,
    variant: Option<String>,
) -> Result<Value, String> {
    let scope = keepalive_scope(variant.as_deref())?;
    crate::notify_codebuddy_cli_updated(&app);
    let summary = refresh::run_keepalive_now(scope).await;
    #[cfg(desktop)]
    crate::tray::notify_keepalive_overdue(&app, &summary);
    crate::notify_codebuddy_cli_updated(&app);
    Ok(summary)
}

/// 把 IPC 传来的档位字符串解析成 core 的作用范围。
///
/// 缺省 / 空串 → `None`（全量）。文案与 HTTP 侧 `keepalive_scope` **逐字一致**，
/// 措辞同 `WbVariant::parse_submitted`（`variant.rs`）：同一个非法输入在两个宿主
/// 必须报同一句话。
fn keepalive_scope(raw: Option<&str>) -> Result<Option<WbVariant>, String> {
    match raw.map(str::trim) {
        None | Some("") => Ok(None),
        Some(value) => WbVariant::parse_strict(value)
            .map(Some)
            .ok_or_else(|| format!("未知的档位：{value}（只接受 cn / ai）")),
    }
}

// ---------------------------------------------------------------------------
// 阶段 4：自动更新
// ---------------------------------------------------------------------------

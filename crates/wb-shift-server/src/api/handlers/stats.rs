//! stats 域的 HTTP handler。

use axum::extract::rejection::JsonRejection;
use axum::extract::RawQuery;
use axum::http::StatusCode;
use axum::response::Response;
use axum::Json;

use crate::api::*;
use serde_json::Value;
use wb_shift_core::modules::variant::WbVariant;
use wb_shift_core::modules::*;

pub(crate) async fn api_credits(Json(body): Json<Value>) -> Response {
    let id = body.get("accountId").and_then(|v| v.as_str()).unwrap_or("");
    let Some(acc) = account::find_account(id) else {
        return json_err("账号不存在".to_string(), StatusCode::BAD_REQUEST);
    };
    json_ok(credits::get_credit_expiry(&acc).await)
}

pub(crate) async fn api_credit_statistics(RawQuery(query): RawQuery) -> Response {
    let raw = query.as_deref();
    let refresh = query_flag_enabled(raw, "refresh");
    let range = query_param(raw, "range");
    json_ok(credit_usage::get_statistics(refresh, range.as_deref()).await)
}

/// POST /api/refresh-official-usage —— 只采集官方用量（单飞 + 内存/磁盘缓存）。
pub(crate) async fn api_refresh_official_usage(
    payload: Result<Json<RefreshOfficialUsageRequest>, JsonRejection>,
) -> Response {
    if let Err(rejection) = parse_body(payload) {
        return invalid_body(rejection);
    }
    let accounts = account::load_accounts();
    let value = wb_shift_core::modules::official_usage::refresh_official_usage(&accounts).await;
    json_ok(value)
}

/// POST /api/save-text-file —— 把 CSV 文本写到用户选定的路径（只允许 .csv、≤16 MiB）。
pub(crate) async fn api_save_text_file(
    payload: Result<Json<SaveTextFileRequest>, JsonRejection>,
) -> Response {
    let request = match parse_body(payload) {
        Ok(request) => request,
        Err(rejection) => return invalid_body(rejection),
    };
    let result = tokio::task::spawn_blocking(move || {
        wb_shift_core::modules::export_file::save_text_file(&request.path, &request.content)
    })
    .await;
    match result {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err(error, StatusCode::BAD_REQUEST),
        Err(error) => json_err(error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

pub(crate) async fn api_token_statistics(RawQuery(query): RawQuery) -> Response {
    let days = query.as_deref().and_then(|value| {
        value
            .split('&')
            .find_map(|part| part.strip_prefix("days=")?.parse::<i64>().ok())
    });
    match tokio::task::spawn_blocking(move || token_stats::get_statistics(days)).await {
        Ok(statistics) => json_ok(statistics),
        Err(error) => json_err(
            format!("扫描 Token 统计失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

// ---------------------------------------------------------------------------
// R9-01：已删除会话的统计（`token_history.db` + `token_history.json`）
//
// 三个 handler 都只做转发 + 错误字符串化；配置形状、清空口径与「只删 deleted_at
// 非空行」的判定全在 core（`token_stats::get_token_history_config` 等），两个宿主同源。
// ---------------------------------------------------------------------------

/// GET /api/token-history/config —— 开关 + 出厂默认值 + 历史库概况（行数/体积）。
pub(crate) async fn api_token_history_config() -> Response {
    match tokio::task::spawn_blocking(token_stats::get_token_history_config).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err(
            format!("读取已删除会话统计设置失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// POST /api/token-history/config —— 保存开关（`{config:{keepDeleted}}`），回包同读取。
pub(crate) async fn api_save_token_history_config(
    payload: Result<Json<TokenHistoryConfigRequest>, JsonRejection>,
) -> Response {
    let request = match parse_body(payload) {
        Ok(request) => request,
        Err(rejection) => return invalid_body(rejection),
    };
    let Some(config) = request.config else {
        return json_err("缺少 config 字段".to_string(), StatusCode::BAD_REQUEST);
    };
    let result =
        tokio::task::spawn_blocking(move || token_stats::save_token_history_config(&config)).await;
    match result {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err(error, StatusCode::BAD_REQUEST),
        Err(error) => json_err(
            format!("保存已删除会话统计设置失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// POST /api/token-history/clear —— 清空已删除历史（只删 `deleted_at` 非空的会话）。
pub(crate) async fn api_clear_deleted_token_history() -> Response {
    match tokio::task::spawn_blocking(token_stats::clear_deleted_token_history).await {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err(error, StatusCode::BAD_REQUEST),
        Err(error) => json_err(
            format!("清空已删除会话历史失败: {error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// POST /api/refresh-token —— 刷新单账号 token。
///
/// 只返回 `refresh::refresh_result_meta`（= `account_meta` + 跳过标记，与桌面端
/// `refresh_account_token` 命令逐字段同形）：core 的刷新函数返回的是完整账号记录
/// （含 access_token / refresh_token），直接回给浏览器会越过「账号库元数据不含 token」
/// 的既有边界，两个宿主也会因此出现响应形态不一致。
///
/// issue #202：抢不到凭据写入锁时本次没有刷新，`refresh_result_meta` 会补
/// `refreshSkipped` / `refreshSkippedReason` 两个字段，前端据此提示「稍后重试」，
/// 而不是把未刷新的旧 meta 当成成功。
pub(crate) async fn api_refresh_token(Json(body): Json<Value>) -> Response {
    let id = body.get("accountId").and_then(|v| v.as_str()).unwrap_or("");
    let Some(acc) = account::find_account(id) else {
        return json_err("账号不存在".to_string(), StatusCode::BAD_REQUEST);
    };
    let fresh = refresh::refresh_account_token(acc).await;
    json_ok(refresh::refresh_result_meta(&fresh))
}

/// POST /api/keepalive/run —— 手动串行续期可处理账号。
///
/// `variant` 是**可选作用范围**（Q19），与 Tauri 命令 `run_keepalive_now` 参数同形：
/// - 不传 / `null` / 空串 = 全量账号库（旧调用方行为不变，后台轮次也走这条）；
/// - `cn` / `ai` = 只续该档位，供账号页「续期当前档位（N）」使用。
///
/// body 允许缺失（`Option<Json<..>>`）：改造前这个端点是**无请求体**的 POST，
/// 老客户端仍会这么调。非法档位一律 400，不静默回落国内版。
///
/// 响应体是 core `refresh::run_keepalive_now` 的 **JSON 原样透传**（不投影、不裁剪）：
/// Q7 的 `reason` / `runningSinceMs` / `runningForMs` / `lockError` 与 Tauri 命令
/// `run_keepalive_now` 逐字段同形，加字段不需要动这一层。
pub(crate) async fn api_run_keepalive_now(body: Option<Json<KeepaliveRunRequest>>) -> Response {
    let scope = match keepalive_scope(
        body.as_ref()
            .and_then(|Json(request)| request.variant.as_deref()),
    ) {
        Ok(scope) => scope,
        Err(error) => return json_err(error, StatusCode::BAD_REQUEST),
    };
    // 浏览器断开也继续落盘，避免在上游已轮换、账号库尚未更新时取消刷新。
    match tokio::spawn(refresh::run_keepalive_now(scope)).await {
        Ok(summary) => json_ok(summary),
        Err(error) => json_err(
            format!("续期任务中断：{error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

/// 把请求体里的档位字符串解析成 core 的作用范围。
///
/// 缺省 / 空串 → `None`（全量）。文案与 Tauri 侧 `keepalive_scope`
/// （`src-tauri/src/commands/stats.rs`）**逐字一致**，措辞同 `WbVariant::parse_submitted`。
fn keepalive_scope(raw: Option<&str>) -> Result<Option<WbVariant>, String> {
    match raw.map(str::trim) {
        None | Some("") => Ok(None),
        Some(value) => WbVariant::parse_strict(value)
            .map(Some)
            .ok_or_else(|| format!("未知的档位：{value}（只接受 cn / ai）")),
    }
}

// ---------------------------------------------------------------------------
// 自动轮换（CodeBuddy CLI）
// ---------------------------------------------------------------------------

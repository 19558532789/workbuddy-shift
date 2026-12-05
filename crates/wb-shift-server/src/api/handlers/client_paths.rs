//! 客户端安装位置（issue #74 / T12）的 HTTP handler。
//!
//! 与桌面端三个 Tauri 命令一一对应（`node scripts/check-command-routes.mjs` 校验），
//! 业务逻辑全在 core：宿主只做 DTO 解析、slot 校验与错误字符串化。

use axum::http::StatusCode;
use axum::response::Response;
use axum::Json;


use crate::api::*;
use wb_shift_core::modules::config::ClientSlot;
use wb_shift_core::modules::process;

/// 解析用户提交的 slot：非法值变成 400，而不是悄悄当成国内版。
fn parse_slot(raw: &str) -> Result<ClientSlot, String> {
    ClientSlot::parse(raw).ok_or_else(|| {
        format!("未知的客户端：{raw}（只接受 workbuddyCn / workbuddyAi / codebuddyIde / codebuddyIdeCn）")
    })
}

/// GET /api/client-paths —— 四类客户端的手动路径、手动状态与当前实际解析结果。
pub(crate) async fn api_client_paths() -> Response {
    json_ok(process::client_paths_overview())
}

/// POST /api/client-paths —— 保存一个手动路径（文件名不匹配时回 `needsConfirm`，不写盘）。
pub(crate) async fn api_save_client_path(Json(body): Json<SaveClientPathRequest>) -> Response {
    let slot = match parse_slot(&body.slot) {
        Ok(slot) => slot,
        Err(error) => return json_err(error, StatusCode::BAD_REQUEST),
    };
    match process::set_client_path(slot, &body.path, body.force) {
        Ok(value) => json_ok(value),
        Err(error) => json_err(error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/client-paths/reset —— 恢复自动检测。
pub(crate) async fn api_reset_client_path(Json(body): Json<ResetClientPathRequest>) -> Response {
    let slot = match parse_slot(&body.slot) {
        Ok(slot) => slot,
        Err(error) => return json_err(error, StatusCode::BAD_REQUEST),
    };
    match process::reset_client_path(slot) {
        Ok(value) => json_ok(value),
        Err(error) => json_err(error, StatusCode::BAD_REQUEST),
    }
}

//! 总览页「最近一次手动 / 后台续期」：`GET /api/refresh-activity`（R14 T01）。
//!
//! # 只读
//!
//! 只读 `refresh-audit.jsonl` 与 `accounts.json`，不建目录、不写盘、不发网络请求。
//! 审计文件缺失 / 损坏 / 为空时回 `{ accounts: [] }`（前端显示「无记录」），**不报错**：
//! 一个刚装好的用户不该在总览页看到红色错误。
//!
//! # 契约
//!
//! 路径 = 前端 ROUTES 的 `get_refresh_activity` = 桌面端 `#[tauri::command] get_refresh_activity`；
//! 回包形状由 core 的 `refresh_activity::RefreshActivitySnapshot` 唯一决定。

use axum::http::StatusCode;
use axum::response::Response;
use wb_shift_core::modules::refresh_activity;

use crate::api::*;

/// GET /api/refresh-activity —— 每个账号最近一次手动 / 后台续期（**只读**）。
pub(crate) async fn api_refresh_activity() -> Response {
    match serde_json::to_value(refresh_activity::get_refresh_activity()) {
        Ok(body) => json_ok(body),
        // 结构里只有字符串、整数与 Option，序列化理论上不可能失败；仍按宿主层零 unwrap
        // 返回标准错误信封。
        Err(error) => json_err(
            format!("续期记录序列化失败：{error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

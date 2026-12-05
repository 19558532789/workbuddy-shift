//! 后台保活状态（Q15）：`GET /api/keepalive/state`。
//!
//! # 为什么单独一个文件
//!
//! 与 `stats.rs` 里的 `api_run_keepalive_now` 是**相反**的两件事：那一支会真的发请求、
//! 写账号库；这一支只读一份状态文件，且会被设置页按 60 秒轮询。放在一起最容易发生的
//! 事故就是「顺手复用一下 run 的逻辑」，于是轮询变成每 60 秒触发一轮保活。
//!
//! # 契约
//!
//! 路径 `GET /api/keepalive/state` = 前端 `ROUTES` 的 `get_keepalive_state` = 桌面端
//! `#[tauri::command] get_keepalive_state`。三处同源，回包形状由 core 的
//! `refresh::KeepaliveStateSnapshot` 唯一决定（两个宿主回同一个结构，不在宿主各写一份映射）。
//!
//! # 请求体
//!
//! 没有：GET、无查询参数、无 body。因此也不涉及「DTO ↔ Tauri 参数」比对
//! （`node scripts/check-api-contract.mjs` 只校验 POST 的请求体）。

use axum::http::StatusCode;
use axum::response::Response;
use wb_shift_core::modules::refresh;

use crate::api::*;

/// GET /api/keepalive/state —— 后台保活状态（**只读**：不触发轮次、不发请求、不写盘）。
///
/// `lastCycle = null` 是正常情况（老版本 / 从未跑过 / 状态文件被删）：回 `200` 由前端
/// 显示「暂无轮次记录」，**不**报错 —— 一个从未跑过保活的用户不该在设置页看到红色错误。
pub(crate) async fn api_keepalive_state() -> Response {
    match serde_json::to_value(refresh::get_keepalive_state()) {
        Ok(body) => json_ok(body),
        // 结构里只有整数、布尔与 Option，序列化理论上不可能失败；仍按「宿主层零 unwrap」
        // 返回标准错误信封，而不是 panic。
        Err(error) => json_err(
            format!("保活状态序列化失败：{error}"),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    }
}

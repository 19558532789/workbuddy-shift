//! 客户端安装位置（issue #74 / T12）：四个客户端的手动指定与解析结果。
//!
//! 只做参数解析与错误字符串化，业务逻辑在 `wb_shift_core::modules::process`
//! （解析链）与 `wb_shift_core::modules::config`（存储 + 校验）。
//!
//! 三个命令与 HTTP 路由一一对应（`node scripts/check-command-routes.mjs` 校验）：
//! - `get_client_paths` → `GET /api/client-paths`
//! - `save_client_path` → `POST /api/client-paths`
//! - `reset_client_path` → `POST /api/client-paths/reset`

use serde_json::Value;
use wb_shift_core::modules::config::ClientSlot;
use wb_shift_core::modules::process;

/// 解析用户提交的 slot：非法值必须报错，不能悄悄当成国内版。
fn parse_slot(raw: &str) -> Result<ClientSlot, String> {
    ClientSlot::parse(raw).ok_or_else(|| {
        format!("未知的客户端：{raw}（只接受 workbuddyCn / workbuddyAi / codebuddyIde / codebuddyIdeCn）")
    })
}

/// GET /api/client-paths —— 四类客户端的手动路径、手动状态与当前实际解析结果。
///
/// 解析链会探测文件系统与默认安装位置（阻塞 IO），必须进 `spawn_blocking`（A1）。
#[tauri::command]
pub async fn get_client_paths() -> Value {
    tauri::async_runtime::spawn_blocking(process::client_paths_overview)
        .await
        .unwrap_or(Value::Null)
}

/// POST /api/client-paths —— 保存一个手动路径。
///
/// `force = false` 时，文件名不像该客户端程序的路径**不写盘**，返回
/// `{ saved: false, needsConfirm: true, message }`，由前端弹二次确认后再带 `force` 重发。
#[tauri::command]
pub async fn save_client_path(
    slot: String,
    path: String,
    force: Option<bool>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let slot = parse_slot(&slot)?;
        process::set_client_path(slot, &path, force.unwrap_or(false))
    })
    .await
    .map_err(|error| error.to_string())?
}

/// POST /api/client-paths/reset —— 恢复自动检测（删掉该客户端的手动路径）。
#[tauri::command]
pub async fn reset_client_path(slot: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let slot = parse_slot(&slot)?;
        process::reset_client_path(slot)
    })
    .await
    .map_err(|error| error.to_string())?
}

//! 续期主机 / 只读副机与每账号凭据所有权（T08/T09/T10 的桌面宿主包装）。
//!
//! 契约：CONTRACT-V2-FROZEN.md 第 4 节。四个命令名 = 前端 ROUTES key = HTTP 路径
//! （`get_renewal_policy` / `save_renewal_policy` / `get_renewal_ownership` /
//! `claim_renewal_handoff`），由 `scripts/check-command-routes.mjs` 与
//! `scripts/check-api-contract.mjs` 门禁。
//!
//! # 边界纪律
//!
//! 闸门与状态迁移全部在 `wb_shift_core::modules::credential_owner`：
//! - 读命令只回 core 的只读读模型（角色 / 所有权快照），宿主不拼字段、不猜 owner；
//! - `save` 只把白名单键 `role` 交给 core（`save_renewal_role` 内部再校验）；
//! - `claim` 只把账号 id 转给 core，错误原样作为可展示的中文恢复步骤返回。
//!
//! 四个命令都碰磁盘（读三件文件 / 原子写角色文件），必须 `async` + `spawn_blocking`，
//! 不得占用 Tauri 主线程（见 AGENTS.md 第 4 节「主线程预算」）。

use serde_json::Value;
use wb_shift_core::modules::credential_owner;

/// 读取本机设备角色（主机 / 只读副机）+ 客户端默认值与契约边界。
#[tauri::command]
pub async fn get_renewal_policy() -> Value {
    tauri::async_runtime::spawn_blocking(credential_owner::load_renewal_role_with_defaults)
        .await
        .unwrap_or(Value::Null)
}

/// 保存本机设备角色并回读。
///
/// 只接受 `role` 一个白名单键（契约 1.1）；非法值由 core 以 `InvalidInput` 拒绝，
/// 宿主把它字符串化为可展示错误。回包就是保存后的回读值，前端必须采用它。
#[tauri::command(rename_all = "camelCase")]
pub async fn save_renewal_policy(role: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let patch = serde_json::json!({ "role": role });
        credential_owner::save_renewal_role(&patch)
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

/// 读取设备角色 + 全部账号所有权/代次的只读快照。
#[tauri::command]
pub async fn get_renewal_ownership() -> Value {
    tauri::async_runtime::spawn_blocking(credential_owner::renewal_ownership_snapshot)
        .await
        .unwrap_or(Value::Null)
}

/// 对指定账号执行一次安全交接（官方客户端已退出且 live 明文可验证时 adopt 新一代）。
///
/// 失败时 core 返回可直接展示的中文恢复步骤（只读设备 / 官方客户端仍在运行 /
/// 信封无法验证 => 提示 OAuth 重新授权），宿主原样透传，不另写一套文案。
#[tauri::command(rename_all = "camelCase")]
pub async fn claim_renewal_handoff(account_id: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || credential_owner::claim_shift_handoff(&account_id))
        .await
        .map_err(|error| error.to_string())?
}

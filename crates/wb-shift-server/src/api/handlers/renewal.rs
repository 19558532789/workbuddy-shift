//! 续期主机 / 只读副机与每账号凭据所有权（T08/T09/T10 的 WebUI 宿主包装）。
//!
//! 与桌面端四个 Tauri 命令同源：两边都只拆参数、调 `credential_owner` 的同一个函数，
//! 不存在「WebUI 与桌面行为不同」的可能。路由：
//!
//! - `GET  /api/renewal-policy`            = `get_renewal_policy`
//! - `POST /api/renewal-policy`            = `save_renewal_policy`（请求体只接受 role）
//! - `GET  /api/renewal-ownership`         = `get_renewal_ownership`
//! - `POST /api/renewal-ownership/claim`   = `claim_renewal_handoff`
//!
//! 三个读/写命令都碰磁盘（读三件所有权文件 / 原子写角色文件），一律 `spawn_blocking`，
//! 不得在 axum 的 async 线程里同步阻塞。
//!
//! 安全交接失败（只读设备 / 官方客户端仍在运行 / 无法验证代次）返回 409 +
//! `{ ok: false, error }`，`error` 是 core 给出的可直接展示的中文恢复步骤。

use axum::http::StatusCode;
use axum::response::Response;
use axum::Json;

use crate::api::*;
use wb_shift_core::modules::credential_owner;

/// `GET /api/renewal-policy` —— 设备角色 + 出厂默认值 + 契约边界（只读）。
pub(crate) async fn api_renewal_policy() -> Response {
    match tokio::task::spawn_blocking(credential_owner::load_renewal_role_with_defaults).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err(error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// `POST /api/renewal-policy` —— 保存设备角色并回读（只接受白名单键 `role`）。
///
/// 非法 role 由 core 以 `InvalidInput` 拒绝（400）；IO 失败（500）。
/// 回包是保存后的回读值，前端必须以它为准（不能用本地选中值冒充已生效值）。
pub(crate) async fn api_save_renewal_policy(
    Json(body): Json<SaveRenewalPolicyRequest>,
) -> Response {
    let saved = tokio::task::spawn_blocking(move || {
        let patch = serde_json::json!({ "role": body.role });
        credential_owner::save_renewal_role(&patch)
    })
    .await;
    match saved {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err(error.to_string(), StatusCode::BAD_REQUEST),
        Err(error) => json_err(error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// `GET /api/renewal-ownership` —— 设备角色 + 全部账号所有权/代次快照（只读）。
///
/// 快照里的 `accounts[].allowed` 是后端闸门结论：前端按钮禁用只认它，不自行推断。
pub(crate) async fn api_renewal_ownership() -> Response {
    match tokio::task::spawn_blocking(credential_owner::renewal_ownership_snapshot).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err(error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// `POST /api/renewal-ownership/claim` —— 对一个账号执行安全交接。
///
/// 只允许续期主机；官方客户端仍在运行 / 信封无法验证 => 409 + core 的中文恢复步骤
/// （提示先退出官方客户端或 OAuth 重新授权）。
pub(crate) async fn api_claim_renewal_handoff(
    Json(body): Json<ClaimRenewalHandoffRequest>,
) -> Response {
    let claimed = tokio::task::spawn_blocking(move || {
        credential_owner::claim_shift_handoff(&body.account_id)
    })
    .await;
    match claimed {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err(error, StatusCode::CONFLICT),
        Err(error) => json_err(error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

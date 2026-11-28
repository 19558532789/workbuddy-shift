//! credential（R6-06 按需解密开关）域的 HTTP handler。
//!
//! 与桌面端 `commands::get_credential_config` / `save_credential_config` 同源：两边都只
//! 拆参数、调 core 的同一个函数（保存 + 可选探测都是 `at_rest::save_switches_and_probe`），
//! 不存在「WebUI 与桌面行为不同」的可能。
//!
//! 回包里**只有**开关与探测结论：没有令牌、没有密钥、没有认证文件路径。

use axum::http::StatusCode;
use axum::response::Response;
use axum::Json;

use crate::api::*;
use serde_json::json;
use wb_shift_core::modules::at_rest;
use wb_shift_core::modules::config;
use wb_shift_core::modules::variant::WbVariant;

impl CredentialSwitches {
    /// 转成 core 认的 JSON 形状；**只**放三个白名单键，其余一律不透传。
    fn to_value(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        if let Some(value) = self.decrypt_read_only {
            map.insert("decryptReadOnly".to_string(), json!(value));
        }
        if let Some(value) = self.decrypt_write {
            map.insert("decryptWrite".to_string(), json!(value));
        }
        if let Some(value) = self.first_prompt_shown {
            map.insert("firstPromptShown".to_string(), json!(value));
        }
        serde_json::Value::Object(map)
    }
}

/// `GET /api/credential-config` —— 只读 / 写开关 + 探测结论 + 出厂默认值。
pub(crate) async fn api_credential_config() -> Response {
    json_ok(config::load_credential_config_with_defaults())
}

/// `POST /api/credential-config` —— 保存三个开关位（可选顺带探测一次），返回回读值。
///
/// 桌面端 Tauri 按参数名注入 config；WebUI 的 `call()` 会包成 `{config, probeNow, variant}`。
/// 平台探测结论不接受外部提交（DTO 里就没有这个字段），所以这里不需要额外校验。
///
/// `variant` 是**用户提交的参数**，非法值必须 400（`WbVariant::parse_submitted`），
/// 不能像历史数据那样回落国内版 —— 否则用户在国际版机器上点「立即检测」，探测的是
/// 另一个客户端，回一个与眼前界面无关的结论。
pub(crate) async fn api_save_credential_config(
    Json(body): Json<SaveCredentialConfigRequest>,
) -> Response {
    let variant: WbVariant = match WbVariant::parse_submitted(body.variant.as_deref()) {
        Ok(variant) => variant,
        Err(error) => return json_err(error, StatusCode::BAD_REQUEST),
    };
    let patch = body.config.to_value();
    let probe_now = body.probe_now.unwrap_or(false);
    // 探测可能拉起客户端取密钥（macOS / Linux），不能在 async 线程里同步阻塞。
    let saved = tokio::task::spawn_blocking(move || {
        at_rest::save_switches_and_probe(&patch, probe_now, variant)
    })
    .await;
    match saved {
        Ok(Ok(value)) => json_ok(value),
        Ok(Err(error)) => json_err(error.to_string(), StatusCode::BAD_REQUEST),
        Err(error) => json_err(error.to_string(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

//! 凭据（R6-06 按需解密）设置：只读 / 写开关与首次说明标记。
//!
//! 唯一 Tauri IPC 边界的一部分；只做参数解析与错误字符串化，业务逻辑在 wb-shift-core。
//!
//! # 边界纪律（安全红线的最后一道）
//!
//! 这**两个**命令就是解密能力的全部外在接口：签名里没有 token、没有路径、没有
//! 「decrypt」动词，只读写三个布尔位（save 另可要求「探测一次」）。任何
//! 「帮我解一下这个信封」的需求都必须走 `wb_shift_core::modules::at_rest` 的内部
//! 调用，不得新增命令。
//!
//! # R9-05：save 可选触发**一次**平台探测
//!
//! 「立即检测」没有新增命令，而是给 save 加两个可选参数（`probeNow` / `variant`）：
//!
//! - 命令数量不变，第 7 条不改；参数从「三个布尔位」扩成「三个布尔位 + 一次探测开关」；
//! - 探测结论仍然只由 core 写盘，回包里只有 `ok` / `failed` + 客户端版本，
//!   **不回任何令牌**、也不提供「用这个结论解密看看」的入口；
//! - `probeNow` 缺省 false：旧的调用方（老前端、脚本）行为逐字不变。

use serde_json::Value;
use wb_shift_core::modules::at_rest;
use wb_shift_core::modules::variant::WbVariant;

/// 读取凭据设置（含 `defaults` 出厂值，设置页「恢复默认」直接用它）。
///
/// 回包只有开关与探测结论，不含任何令牌、密钥或文件路径。
#[tauri::command]
pub async fn get_credential_config() -> Value {
    tauri::async_runtime::spawn_blocking(
        wb_shift_core::modules::config::load_credential_config_with_defaults,
    )
    .await
    .unwrap_or(Value::Null)
}

/// 保存凭据设置：**只接受** `decryptReadOnly` / `decryptWrite` / `firstPromptShown`。
///
/// 平台探测结论（`platformProbe` / `platformProbeVersion`）由闸门自己写，提交里带了
/// 也会被忽略（见 `config::save_credential_switches`）；只读关闭时写开关一并失效。
///
/// `probeNow = true` 时在保存之后**立刻**探测一次本机客户端的解密能力（R9-05
/// 「立即检测」），结论由 core 落盘并随回读值返回。探测失败**不影响**保存结果：
/// 开关已经落盘，界面靠回包的 `platformProbe` 展示「可用 / 不可用」。
///
/// `variant` 决定探测**哪个**客户端（国内版 / 国际版的可执行文件与认证文件不同）。
/// 缺省 → 国内版，保持旧调用方行为；非法值直接报错，不猜。
///
/// 探测可能要拉起客户端取密钥（macOS / Linux），因此放进 `spawn_blocking`：不能占住
/// Tauri 的异步运行时线程。
#[tauri::command(rename_all = "camelCase")]
pub async fn save_credential_config(
    config: Value,
    probe_now: Option<bool>,
    variant: Option<String>,
) -> Result<Value, String> {
    let variant: WbVariant = WbVariant::parse_submitted(variant.as_deref())?;
    let probe_now = probe_now.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        at_rest::save_switches_and_probe(&config, probe_now, variant)
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

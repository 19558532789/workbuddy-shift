//! 「已删除会话的统计」设置项的回包（R9-01）：开关 + 出厂默认值 + 历史库概况。
//!
//! 两个宿主（Tauri command / axum handler）都只是转发这三个函数，响应形状只有这一份。
//! 单独成文件是因为它属于**设置面**，而 `history.rs` 属于**存储面**：前者随设置页
//! 演进（还会加体积提示、清空确认文案），后者随扫描/落盘规则演进。

use serde_json::{json, Value};
use std::path::Path;

use crate::modules::config::{
    home_dir, load_token_history_config_with_defaults_at, save_token_history_config_at,
    token_history_config_file_at,
};

use super::history::{clear_deleted_at, status_at};

/// 「已删除会话的统计」设置项：开关 + 出厂默认值 + 历史库概况。
///
/// 注入家目录版本：沙箱（`WB_SHIFT_HOME`）与单测都不碰真实用户数据。
/// `status` 只有计数与体积，不含任何会话内容。
pub fn settings_at(home: &Path) -> Value {
    let mut value = load_token_history_config_with_defaults_at(&token_history_config_file_at(home));
    value["status"] = status_at(home);
    value
}

/// 生产入口：家目录由 core 统一解析（认 `WB_SHIFT_HOME`）。
pub fn settings() -> Value {
    settings_at(&home_dir())
}

/// 保存开关，回包与 [`settings`] 同形（设置页保存后直接用新值刷新卡片）。
///
/// 只写白名单字段（`keepDeleted`）：未知键由 `resolve_token_history_config` 丢弃，
/// 前端多传字段不会污染盘上文件。
pub fn save_settings(cfg: &Value) -> Result<Value, String> {
    let home = home_dir();
    save_token_history_config_at(&token_history_config_file_at(&home), cfg)
        .map_err(|error| format!("保存已删除会话统计开关失败：{error}"))?;
    Ok(settings_at(&home))
}

/// 清空已删除历史，回包里带 `removed`（本次删掉的会话条数）与最新概况。
pub fn clear_deleted() -> Result<Value, String> {
    let home = home_dir();
    let removed = clear_deleted_at(&home)?;
    let mut value = settings_at(&home);
    value["removed"] = json!(removed);
    Ok(value)
}

//! 托盘的一次性提示标记（`~/.workbuddy-shift/tray-hints.json`）。
//!
//! 为什么落盘而不是放 localStorage：托盘在窗口被销毁（轻量模式）后仍要工作，
//! 判定「这条说明是否已弹过」不能依赖前端存储。

use super::*;

/// 首次开启轻量模式的一次性说明（只弹一次）。
const LIGHTWEIGHT_HINT_TITLE: &str = "轻量模式已开启";
/// 一次性说明正文。
const LIGHTWEIGHT_HINT_BODY: &str =
    "主界面已从内存释放（约 548 MB）。托盘「打开主界面」可随时恢复，恢复后不影响任何数据。";
/// 一次性标记在 `tray-hints.json` 里的键。
const LIGHTWEIGHT_HINT_KEY: &str = "lightweightHintShown";

// ---------------------------------------------------------------------------
// 一次性提示（`~/.workbuddy-shift/tray-hints.json`）
// ---------------------------------------------------------------------------

/// 一次性提示标记文件（与签到日志同目录；**不放** localStorage——托盘必须能独立判断）。
fn tray_hints_path() -> PathBuf {
    crate::modules::config::store_dir().join("tray-hints.json")
}

/// 读取标记文件；缺失 / 损坏 / 非对象一律按空对象处理（提示再弹一次无害）。
pub(crate) fn read_hints(raw: Option<&str>) -> Value {
    raw.and_then(|text| serde_json::from_str::<Value>(text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}))
}

/// 在既有标记上打一个 `true`（保留其它键，避免两次提示互相覆盖）。
pub(crate) fn with_hint_marked(current: &Value, key: &str) -> Value {
    let mut next = current.clone();
    if !next.is_object() {
        next = serde_json::json!({});
    }
    if let Some(map) = next.as_object_mut() {
        map.insert(key.to_string(), Value::Bool(true));
    }
    next
}

/// 该一次性提示是否已经展示过。
fn hint_shown(path: &Path, key: &str) -> bool {
    let raw = std::fs::read_to_string(path).ok();
    read_hints(raw.as_deref()).get(key).and_then(Value::as_bool) == Some(true)
}

/// 写入标记（失败只记日志：提示标记丢一次最多再弹一次）。
fn mark_hint_shown(path: &Path, key: &str) {
    let raw = std::fs::read_to_string(path).ok();
    let next = with_hint_marked(&read_hints(raw.as_deref()), key);
    if let Some(parent) = path.parent() {
        if let Err(error) = std::fs::create_dir_all(parent) {
            error_log::record("tray", "创建托盘提示目录失败", &error.to_string());
            return;
        }
    }
    if let Err(error) = std::fs::write(path, next.to_string()) {
        error_log::record("tray", "写入托盘提示标记失败", &error.to_string());
    }
}

/// 首次进入轻量模式弹一次说明，并落一次性标记。
pub(crate) fn hint_lightweight_once<R: Runtime>(app: &AppHandle<R>) {
    let path = tray_hints_path();
    if hint_shown(&path, LIGHTWEIGHT_HINT_KEY) {
        return;
    }
    notify_user(app, LIGHTWEIGHT_HINT_TITLE, LIGHTWEIGHT_HINT_BODY);
    mark_hint_shown(&path, LIGHTWEIGHT_HINT_KEY);
}

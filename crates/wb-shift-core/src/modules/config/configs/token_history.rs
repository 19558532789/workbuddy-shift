//! 「已删除会话的统计」开关：`<store_root>/token_history.json`。
//!
//! ```json
//! {"keepDeleted":true}
//! ```
//!
//! 语义（R9-01）：
//! - `keepDeleted` 默认 **开启**：会话从磁盘消失后，Token 统计仍显示它的历史用量（标「已删除（历史）」）；
//! - 关闭后**不再新增**「未出现」会话的历史记录，已写入的历史**保留**到用户点「清空已删除历史」；
//! - 关闭期间历史行不参与合并（页面看不到），重新打开即恢复（若尚未清空）。
//!
//! 这份配置描述的是**本机**是否留档，不进设置包导出：换机后按默认值重新开启，
//! 历史库本身也不随设置包迁移（里面是会话标题与账号归属）。

use crate::modules::config::token_history_config_file;

use super::*;

/// 出厂默认值：保留已删除会话的历史。
pub fn default_token_history_config() -> Value {
    json!({ "keepDeleted": true })
}

/// 开关取值：缺字段 / 类型不对都按**开启**处理（默认行为，宁可多留档也不静默丢历史）。
pub fn keep_deleted_enabled(cfg: &Value) -> bool {
    cfg.get("keepDeleted")
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

/// 归一：只认 `keepDeleted` 这一个已知字段，未知键丢弃。
pub(crate) fn resolve_token_history_config(input: Option<&Value>) -> Value {
    let mut cfg = default_token_history_config();
    if let Some(value) = input
        .and_then(Value::as_object)
        .and_then(|map| map.get("keepDeleted"))
        .and_then(Value::as_bool)
    {
        cfg["keepDeleted"] = json!(value);
    }
    cfg
}

/// 读取开关（含出厂默认值字段，供设置页展示）。
pub fn load_token_history_config() -> Value {
    load_token_history_config_at(&token_history_config_file())
}

/// 设置页回包：配置 + 出厂默认值（`defaults`，与其它配置同构）。
pub fn load_token_history_config_with_defaults() -> Value {
    load_token_history_config_with_defaults_at(&token_history_config_file())
}

/// 可注入路径版本（沙箱 / 单测）。
pub(crate) fn load_token_history_config_with_defaults_at(path: &Path) -> Value {
    with_defaults(
        load_token_history_config_at(path),
        default_token_history_config(),
    )
}

/// 可注入路径的读取实现（单测用临时文件）。
pub(crate) fn load_token_history_config_at(path: &Path) -> Value {
    let input = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    resolve_token_history_config(input.as_ref())
}

/// 保存开关：只写白名单字段 + 原子替换。
pub fn save_token_history_config(cfg: &Value) -> std::io::Result<()> {
    save_token_history_config_at(&token_history_config_file(), cfg)
}

/// 可注入路径的保存实现（单测用临时文件）。
pub(crate) fn save_token_history_config_at(path: &Path, cfg: &Value) -> std::io::Result<()> {
    let merged = resolve_token_history_config(Some(cfg));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let content = serde_json::to_string_pretty(&merged).unwrap_or_default();
    atomic_write(path, &content)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "wb-shift-token-history-config-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|value| value.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn default_is_keep_deleted() {
        assert!(keep_deleted_enabled(&default_token_history_config()));
        // 文件不存在 / 非法 JSON / 键缺失 → 一律按开启处理。
        assert!(keep_deleted_enabled(&resolve_token_history_config(None)));
        assert!(keep_deleted_enabled(&json!({})));
        assert!(keep_deleted_enabled(&json!({ "keepDeleted": "no" })));
    }

    #[test]
    fn round_trip_only_writes_known_keys() {
        let path = temp_dir("round-trip").join("token_history.json");
        save_token_history_config_at(&path, &json!({ "keepDeleted": false, "junk": 1 }))
            .expect("save config");
        let loaded = load_token_history_config_at(&path);
        assert_eq!(loaded, json!({ "keepDeleted": false }));
        assert!(!keep_deleted_enabled(&loaded));
    }

    #[test]
    fn defaults_field_is_appended_not_replacing_config() {
        let path = temp_dir("defaults").join("token_history.json");
        save_token_history_config_at(&path, &json!({ "keepDeleted": false })).expect("save");
        let with_defaults = with_defaults(
            load_token_history_config_at(&path),
            default_token_history_config(),
        );
        assert_eq!(with_defaults["keepDeleted"], json!(false));
        assert_eq!(with_defaults["defaults"]["keepDeleted"], json!(true));
    }
}

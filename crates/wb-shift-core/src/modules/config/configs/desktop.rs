//! 桌面端本机偏好（`<store_root>/desktop_preferences.json`）。
//!
//! ```json
//! {"closeToTray":false}
//! ```
//!
//! 语义（Q2，0.9.0 关闭无效问题）：
//! - `closeToTray` 默认 **关闭**：点窗口 ✕ = 退出应用（保活 / 签到 / 切换随之停止）；
//! - 开启后点 ✕ 才把窗口收进托盘，应用常驻后台。
//!
//! 这份配置描述的是**本机桌面宿主**的窗口行为，不进设置包导出 / 导入，也不上云：
//! 浏览器 WebUI 没有「关闭窗口收进托盘」这件事，换机后按默认值重新选择即可。

use crate::modules::config::desktop_preferences_file;
use serde::{Deserialize, Serialize};

use super::*;

/// `desktop_preferences.json` 的内容。
///
/// `Default` 由 derive 生成：`close_to_tray` 默认 `false`（关闭窗口 = 退出应用，
/// 产品已拍板，不能反过来默认常驻托盘），因此不手写 `impl Default`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DesktopPreferences {
    /// 关闭窗口时是否最小化到托盘；`false` = 关闭即退出。
    pub close_to_tray: bool,
}

/// 读 `desktop_preferences.json`；文件缺失 / IO 失败 / JSON 损坏 / 字段类型不符 → 默认值。
///
/// 读配置不该让应用起不来：配置坏了一律回落默认（关闭即退出），不在启动路径上报错。
pub fn load_desktop_preferences() -> DesktopPreferences {
    load_desktop_preferences_at(&desktop_preferences_file())
}

/// 写 `desktop_preferences.json`（原子写，复用 `config::store::atomic_write`）。
///
/// 写盘失败必须把错误交回宿主：设置页要据此回滚开关并提示用户，不能静默当成成功。
pub fn save_desktop_preferences(prefs: &DesktopPreferences) -> Result<(), String> {
    save_desktop_preferences_at(&desktop_preferences_file(), prefs)
}

/// 单测 / 宿主注入用的显式路径版本（与 token_history / credential 的 `_at` 同风格）。
pub fn load_desktop_preferences_at(path: &Path) -> DesktopPreferences {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(_) => return DesktopPreferences::default(),
    };
    serde_json::from_str::<DesktopPreferences>(&text).unwrap_or_default()
}

/// 单测 / 宿主注入用的显式路径保存版本（原子替换）。
pub fn save_desktop_preferences_at(path: &Path, prefs: &DesktopPreferences) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建偏好配置目录失败：{e}"))?;
    }
    let content =
        serde_json::to_string_pretty(prefs).map_err(|e| format!("序列化偏好配置失败：{e}"))?;
    atomic_write(path, &content).map_err(|e| format!("写入桌面偏好配置失败：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "wb-shift-desktop-prefs-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir.join("desktop_preferences.json")
    }

    /// 1. 文件不存在 → 默认 `false`。
    #[test]
    fn missing_file_returns_default_false() {
        let path = temp_path("missing");
        let prefs = load_desktop_preferences_at(&path);
        assert!(!prefs.close_to_tray);
        assert!(!path.exists(), "读取不得写盘");
        let _ = std::fs::remove_file(&path);
    }

    /// 2. 坏 JSON（`{`）→ 默认 `false`。
    #[test]
    fn broken_json_returns_default_false() {
        let path = temp_path("broken");
        std::fs::write(&path, "{").expect("write broken json");
        let prefs = load_desktop_preferences_at(&path);
        assert!(!prefs.close_to_tray);
        let _ = std::fs::remove_file(&path);
    }

    /// 3. 字段类型不符（字符串 `"yes"`）→ 默认 `false`。
    #[test]
    fn wrong_field_type_returns_default_false() {
        let path = temp_path("wrong-type");
        std::fs::write(&path, r#"{"closeToTray":"yes"}"#).expect("write json");
        let prefs = load_desktop_preferences_at(&path);
        assert!(!prefs.close_to_tray);
        let _ = std::fs::remove_file(&path);
    }

    /// 4. round-trip：`save_at(true)` 读回 `true`；再 `save_at(false)` 读回 `false`。
    #[test]
    fn save_then_load_roundtrip() {
        let path = temp_path("roundtrip");
        save_desktop_preferences_at(
            &path,
            &DesktopPreferences {
                close_to_tray: true,
            },
        )
        .expect("save true");
        assert!(load_desktop_preferences_at(&path).close_to_tray);

        save_desktop_preferences_at(
            &path,
            &DesktopPreferences {
                close_to_tray: false,
            },
        )
        .expect("save false");
        assert!(!load_desktop_preferences_at(&path).close_to_tray);
        let _ = std::fs::remove_file(&path);
    }

    /// 5. 空对象 `{}` → 默认 `false`（容器级 `#[serde(default)]` 覆盖缺字段）。
    #[test]
    fn empty_object_returns_default_false() {
        let path = temp_path("empty-object");
        std::fs::write(&path, "{}").expect("write empty object");
        let prefs = load_desktop_preferences_at(&path);
        assert!(!prefs.close_to_tray);
        let _ = std::fs::remove_file(&path);
    }

    /// 6. 落盘字节里真的出现 `"closeToTray"` 键（防 camelCase 漏写）。
    #[test]
    fn on_disk_key_is_camel_case() {
        let path = temp_path("key-name");
        save_desktop_preferences_at(
            &path,
            &DesktopPreferences {
                close_to_tray: true,
            },
        )
        .expect("save");
        let bytes = std::fs::read_to_string(&path).expect("read back bytes");
        assert!(
            bytes.contains("\"closeToTray\""),
            "落盘 JSON 键名必须是 closeToTray，实际：{bytes}"
        );
        let _ = std::fs::remove_file(&path);
    }

    /// 7. 未知字段不应让读取失败（serde 忽略未知键）。
    #[test]
    fn unknown_field_is_ignored() {
        let path = temp_path("unknown-field");
        std::fs::write(&path, r#"{"closeToTray":true,"x":1}"#).expect("write json");
        let prefs = load_desktop_preferences_at(&path);
        assert!(prefs.close_to_tray);
        let _ = std::fs::remove_file(&path);
    }
}

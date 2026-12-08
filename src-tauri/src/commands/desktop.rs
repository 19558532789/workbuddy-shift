//! 桌面端本机偏好（closeToTray 等）：不进设置包、不上云。
//!
//! 与开机自启命令同级，是 **desktop-only**：WebUI 没有「关闭窗口收进托盘」这件事，
//! 因此不配 HTTP 路由（见 `scripts/check-command-routes.mjs` 的 desktop-only 清单）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tauri::{AppHandle, Manager, Runtime, State};
use wb_shift_core::modules::config::{
    load_desktop_preferences, save_desktop_preferences, DesktopPreferences,
};

/// 关闭窗口是否收进托盘的进程内权威值：启动时从磁盘读一次，设置命令写盘成功后再回写。
///
/// `CloseRequested` 只读这个原子值，不在主线程碰磁盘。
pub struct CloseToTrayState(pub Arc<AtomicBool>);

impl CloseToTrayState {
    /// 启动时读一次 `desktop_preferences.json`；缺失 / 损坏按默认值（关闭即退出）。
    pub fn from_disk() -> Self {
        let prefs = load_desktop_preferences();
        Self(Arc::new(AtomicBool::new(prefs.close_to_tray)))
    }

    /// 读取当前开关（Relaxed 加载）。
    pub fn enabled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// 回写内存权威值。调用方必须保证磁盘已写成功（见 `set_close_to_tray_enabled`）。
    pub fn store(&self, enabled: bool) {
        self.0.store(enabled, Ordering::Relaxed);
    }
}

/// 供托盘事件路径读取当前开关：主线程只读原子值，不碰磁盘。
pub fn close_to_tray_enabled<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.state::<CloseToTrayState>().enabled()
}

/// 读取「关闭窗口时最小化到托盘」开关。
#[tauri::command]
pub async fn get_close_to_tray_enabled(state: State<'_, CloseToTrayState>) -> Result<bool, String> {
    // `State` 借用不能跨 `spawn_blocking`：先 clone 出内部 Arc 再进阻塞闭包。
    let inner = state.inner().0.clone();
    tauri::async_runtime::spawn_blocking(move || Ok::<bool, String>(inner.load(Ordering::Relaxed)))
        .await
        .map_err(|error| error.to_string())?
}

/// 写入「关闭窗口时最小化到托盘」开关。
///
/// **先写盘成功、再更新内存原子值**；写盘失败返回 `Err`，内存值保持旧值
/// （下一次关闭仍按旧值执行）。返回后端回读的权威值 `enabled`。
#[tauri::command]
pub async fn set_close_to_tray_enabled(
    state: State<'_, CloseToTrayState>,
    enabled: bool,
) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        save_desktop_preferences(&DesktopPreferences {
            close_to_tray: enabled,
        })
    })
    .await
    .map_err(|error| error.to_string())??;
    // 写盘成功后才回写内存权威值；失败时上面已返回 Err，内存值保持旧值。
    state.inner().store(enabled);
    Ok(enabled)
}

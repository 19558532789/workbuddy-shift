//! Desktop tray: menu-bar icon, dock visibility, lightweight mode, and check-in.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;
use tauri::menu::{CheckMenuItem, Menu, MenuBuilder, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, Listener, Manager, RunEvent, Runtime, WebviewWindowBuilder, Window,
    WindowEvent,
};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;
use wb_shift_core::modules::{checkin, diagnostics, error_log, locks, storage, update};

use crate::update_service::{UpdatePhase, UpdateSnapshot};

mod actions;
mod hints;
mod icons;
mod maintenance;
mod menu;
mod platform;
mod spec;

pub(crate) use actions::*;
pub(crate) use hints::*;
pub(crate) use icons::*;
pub(crate) use maintenance::*;
pub(crate) use menu::*;
pub(crate) use platform::*;
pub(crate) use spec::*;

#[cfg(test)]
mod tests;
#[cfg_attr(
    not(any(target_os = "macos", target_os = "windows")),
    allow(unused_variables)
)]
const TRAY_ID: &str = "main-menu-bar";

const MAIN_WINDOW_LABEL: &str = "main";

const DEFAULT_TOOLTIP: &str = "WorkBuddy Shift";

/// 托盘 → 前端「跳到设置某一节」事件名（payload 是设置节的 id）。
///
/// 唯一消费方是前端根部的 `useNavigateSettingsFromTray`（`src/hooks/use-navigate-settings.ts`），
/// 两侧共用同一个字符串常量语义：改这里必须同步改那边。
const NAVIGATE_SETTINGS_EVENT: &str = "navigate-settings";

/// 「更多 → 关于」跳转的目标节 id（`src/pages/settings/sections.ts` 的 `settings-about`）。
const ABOUT_SECTION_ID: &str = "settings-about";

const CHECKIN_TOOLTIP_RESTORE_SECS: u64 = 8;

/// 系统自启注册的启动参数：仅携带该精确参数的启动进入静默托盘模式。
pub const SILENT_STARTUP_ARG: &str = "--hidden";

/// 轻量模式的权威状态（`true` = 主界面已释放）。
///
/// 由**真正改变窗口存在性**的代码直接落账（[`apply_lightweight_active`]：
/// 销毁成功后写 `true`，重建成功后写 `false`），失败分支由
/// [`sync_lightweight_state`] 按事实表纠偏。
///
/// 菜单勾选取「事实表 ∨ 本标志」（[`menu_lightweight_active`]）：`destroy()` 之后
/// tauri 要等事件循环下一轮处理 `WindowEvent::Destroyed` 才把窗口从 manager 的表里
/// 摘掉，那一轮里事实表仍是旧值——只读表会把勾选写回 false（R7-09 缺陷根因）。
static LIGHTWEIGHT_MODE: AtomicBool = AtomicBool::new(false);

static CHECKIN_BUSY: AtomicBool = AtomicBool::new(false);

static TOOLTIP_GENERATION: AtomicU64 = AtomicU64::new(0);

/// 切换进度租约（ms）：`> now` 表示「切换进行中」。见 [`mark_switch_busy`]。
static SWITCH_BUSY_UNTIL_MS: AtomicI64 = AtomicI64::new(0);

/// 切换进度代际：只有最新一条进度的清理任务可以解禁退出项。
static SWITCH_BUSY_GENERATION: AtomicU64 = AtomicU64::new(0);

/// 可原地更新的菜单项句柄（随每次菜单重建整体覆盖）。
static TRAY_SETTERS: Mutex<Option<TraySetters>> = Mutex::new(None);

#[cfg(target_os = "macos")]
static DOCK_ICON_GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn setup(app: &mut tauri::App) -> tauri::Result<()> {
    // 先按当前事实算一份状态，再用它建菜单（结构单一来源，见 `tray_menu_rows`）。
    let state = current_menu_state(app.handle());
    let menu = build_tray_menu(app, &state)?;

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(tray_icon())
        // 模板图标（系统按明暗自适应着色）是 macOS 独有的语义；
        // Windows/Linux 会忽略该标记并直接贴原始像素，用单色剪影会显示成纯白方块。
        .icon_as_template(cfg!(target_os = "macos"))
        .tooltip(DEFAULT_TOOLTIP)
        .menu(&menu)
        // 左键弹菜单只保留在 macOS：菜单栏图标的惯例本就是左键展开菜单。
        // Windows 的惯例相反——左键唤起主界面、右键出菜单，见 on_tray_icon_event。
        .show_menu_on_left_click(cfg!(target_os = "macos"))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button,
                button_state,
                ..
            } = event
            {
                if should_wake_main_window(button, button_state) {
                    show_main_window(tray.app_handle());
                }
            }
        })
        // 菜单 id 契约（R7-10）：全部 id 只在这里的 match 中使用。
        .on_menu_event(|app, event| match event.id().as_ref() {
            ID_OPEN_MAIN => show_main_window(app),
            ID_CHECKIN => start_checkin_all(app),
            ID_UPDATE_CHECK => start_update_check(app),
            ID_UPDATE_DOWNLOAD => start_update_download(app),
            ID_UPDATE_RESTART => start_update_restart(app),
            ID_LIGHTWEIGHT => toggle_lightweight(app),
            ID_COMPANION_TOGGLE => crate::companion::toggle_rail(app),
            ID_COMPANION_SETTINGS => crate::companion::open_settings_from_tray(app),
            // D3：托盘直接提供复位（不要求用户先打开设置页）。
            ID_COMPANION_RESET => {
                let handle = app.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    if let Err(error) = companion_desktop::reset_rail_position(&handle) {
                        error_log::record("tray", "重置悬浮栏位置失败", &error);
                        let _ = handle
                            .notification()
                            .builder()
                            .title("重置悬浮栏位置失败")
                            .body(&error)
                            .show();
                    }
                });
            }
            ID_MORE_DATA_DIR => open_data_dir(app),
            ID_MORE_LOGS => open_logs(app),
            ID_MORE_DIAGNOSTICS => copy_diagnostics(app),
            ID_OPEN_GITHUB => open_github(app),
            // R10-04：「更多 → 关于」= 打开主界面 + 跳到设置「关于」节。
            // 前端在 App 根部监听这个事件（`use-navigate-settings.ts`），不依赖当前页面。
            ID_MORE_ABOUT => {
                show_main_window(app);
                let _ = app.emit(NAVIGATE_SETTINGS_EVENT, ABOUT_SECTION_ID);
            }
            ID_QUIT => quit_app(app),
            ID_FORCE_QUIT => force_quit_app(app),
            // 未知 id：不响应。
            _ => {}
        })
        .build(app)?;

    // 切换进行中要禁用「退出应用」：订阅宿主既有的 switch-progress 事件。
    watch_switch_progress(app.handle());

    #[cfg(windows)]
    watch_taskbar_theme(app.handle().clone());

    Ok(())
}

pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if window.label() != MAIN_WINDOW_LABEL {
        return;
    }
    if let WindowEvent::CloseRequested { api, .. } = event {
        api.prevent_close();
        let close_to_tray = crate::commands::close_to_tray_enabled(window.app_handle());
        let busy = current_busy() != TrayBusy::None;
        match close_action(close_to_tray, busy) {
            CloseAction::Exit => {
                // 必须显式 exit：`on_run_event` 的托盘保活只放行 `code == Some(_)` 的显式退出，
                // 只 hide 会留下「窗口消失、进程驻留」的僵尸实例（Q2 现象根因）。
                window.app_handle().exit(0);
            }
            CloseAction::AskThenExit => {
                show_busy_quit_dialog(
                    window.app_handle(),
                    current_busy().reason().unwrap_or("任务进行中"),
                );
            }
            CloseAction::MinimizeToTray => {
                let _ = window.hide();
                apply_dock_visible(window.app_handle(), false);
                emit_main_window_visible(window.app_handle(), false);
                // 首次提示只在收进托盘时出现；退出 / 忙态确认路径不再弹「仍在后台运行」。
                hint_close_to_tray_once(window.app_handle());
            }
        }
    }
}

/// 关闭窗口时的处置动作（纯策略，不碰句柄与磁盘，便于单测）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAction {
    /// 空闲且未开启收托盘：直接退出进程。
    Exit,
    /// 未开启收托盘但后台有任务：二次确认后退出。
    AskThenExit,
    /// 开启收托盘：隐藏窗口、进程常驻。
    MinimizeToTray,
}

/// 由「是否开启收进托盘 × 当前是否忙态」推导关闭动作。
///
/// 四组合：
/// - `(false, false)` → [`CloseAction::Exit`]
/// - `(false, true)` → [`CloseAction::AskThenExit`]
/// - `(true, false)` → [`CloseAction::MinimizeToTray`]
/// - `(true, true)` → [`CloseAction::MinimizeToTray`]
pub fn close_action(close_to_tray: bool, busy: bool) -> CloseAction {
    match (close_to_tray, busy) {
        (false, false) => CloseAction::Exit,
        (false, true) => CloseAction::AskThenExit,
        (true, _) => CloseAction::MinimizeToTray,
    }
}

/// 首次「点 ✕ 收进托盘」提示的标记文件（进程重启后仍只提示一次）。
const CLOSE_HINT_MARKER: &str = "tray-close-hint-v1";

/// 首次点 ✕ 时投递一条系统通知；之后只收窗口，不再打扰。
///
/// 为什么不加「关闭即退出」：后台保活 / 切换 / 签到都依赖进程常驻，关窗口即退出会把
/// 进行中的切号中断（D1 的边界就是「只做提示」）。标记文件写失败时最多重复提示一次，
/// 不影响任何业务流程。
fn hint_close_to_tray_once<R: Runtime>(app: &AppHandle<R>) {
    let marker = wb_shift_core::modules::config::store_dir().join(CLOSE_HINT_MARKER);
    if marker.is_file() {
        return;
    }
    if let Some(parent) = marker.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&marker, b"1").is_err() {
        return;
    }
    let _ = app
        .notification()
        .builder()
        .title("WorkBuddy Shift 仍在后台运行")
        .body("窗口已收进系统托盘：切号、签到与保活继续。右键托盘图标可退出应用。")
        .show();
}

/// 判断本次启动是否携带精确的 `--hidden` 参数（系统自启触发）。
///
/// 必须整参相等，禁止子串匹配，避免 `--hidden-x`、`x--hidden` 等误入静默模式。
pub fn is_silent_startup(args: impl IntoIterator<Item = impl AsRef<str>>) -> bool {
    args.into_iter()
        .any(|arg| arg.as_ref() == SILENT_STARTUP_ARG)
}

/// 第二次启动是否需要把既有实例唤醒到前台。
///
/// 静默启动（精确 `--hidden`，自启重复触发）不打扰用户：不显示窗口、不改 Dock 状态。
pub fn should_activate_on_second_launch(args: impl IntoIterator<Item = impl AsRef<str>>) -> bool {
    !is_silent_startup(args)
}

/// 单实例插件回调：已有实例时后启动进程已退出，这里处理既有实例的反应。
///
/// 参数由插件回传，**含 argv[0]**；精确 `--hidden` 判定与自启路径一致。
/// 回调运行在 tokio worker 线程，而 `show_main_window` 会经 `apply_dock_visible`
/// 直接操作 AppKit（`MainThreadMarker::new_unchecked`），必须跳回主线程执行。
pub fn on_second_instance<R: Runtime>(app: &AppHandle<R>, args: Vec<String>) {
    if !should_activate_on_second_launch(&args) {
        return;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || show_main_window(&handle));
}

/// 在事件循环呈现应用前决定首次启动的主窗口可见性。
///
/// `main` 窗口由 `tauri.conf.json` 配置创建为不可见，此处做出第一次
/// show / hide 决策，静默启动不会先闪出主窗口：
///
/// - 普通启动（无 `--hidden`）：走既有 `show_main_window` 路径，
///   先恢复 Regular / Dock，再 show / unminimize / focus。
/// - 静默启动（`--hidden`）：窗口保持隐藏，隐藏 Dock / 任务栏入口，
///   只保留托盘；不进入轻量模式（WebView 仍然存在）。
///
/// 之后从托盘「打开主界面」仍走 `show_main_window`，与隐藏窗口完全一致。
pub fn setup_startup_visibility<R: Runtime>(app: &AppHandle<R>, silent: bool) {
    if silent {
        apply_dock_visible(app, false);
        emit_main_window_visible(app, false);
    } else {
        show_main_window(app);
    }
}

/// Keep the tray process alive when the last window is destroyed (lightweight mode).
///
/// `code == None` is Tauri's runtime exit after zero windows remain.
/// `code == Some(_)` is an explicit `app.exit()` / restart — let those through.
pub fn on_run_event(event: RunEvent) {
    if let RunEvent::ExitRequested { api, code, .. } = event {
        if should_keep_tray_alive(code) {
            api.prevent_exit();
        }
    }
}

/// 投递 core 组装好的自动轮换推迟提示（`rotate::run_rotate_cycle` 返回体里的 `notify`）。
///
/// 走系统通知而不是托盘 tooltip：轮换是后台行为，用户此时多半没看着窗口。
/// 标题与正文都取自 core（文案唯一构造点在 `rotate`），宿主不自造措辞；
/// 无头 server 不投递，只保留日志与返回字段。
pub fn notify_rotate_deferred<R: Runtime>(app: &AppHandle<R>, notify: &Value) {
    let title = notify
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("WorkBuddy Shift");
    let Some(body) = notify.get("body").and_then(Value::as_str) else {
        return;
    };
    if body.is_empty() {
        return;
    }
    let _ = app.notification().builder().title(title).body(body).show();
}

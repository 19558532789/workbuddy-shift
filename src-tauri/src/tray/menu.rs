//! 托盘菜单：结构单一来源、菜单 id 契约与刷新动作映射。

use super::*;
use tauri::menu::Submenu;

// ---------------------------------------------------------------------------
// 菜单 id 契约（清单第 5.4 节，E 轨道内部契约，不跨端）
//
// 只在 `tray/mod.rs` 的 `on_menu_event` match 与 `tray/menu.rs` 的构建里使用；
// 前端 / HTTP 侧没有任何引用（已 grep 确认），因此重组只动托盘内部。
// ---------------------------------------------------------------------------

/// 打开主界面（不变）。
pub(crate) const ID_OPEN_MAIN: &str = "open-main-window";
/// 一键签到 / 今日签到进度（不变）。
pub(crate) const ID_CHECKIN: &str = "checkin-all";
/// 轻量模式勾选项（不变）。
pub(crate) const ID_LIGHTWEIGHT: &str = "lightweight-mode";
/// 退出应用（不变）。
pub(crate) const ID_QUIT: &str = "quit-app";
/// 强制退出：绕过忙态闸门，二次确认后退出（Q2 兜底入口）。
pub(crate) const ID_FORCE_QUIT: &str = "force-quit-app";
/// 会话悬浮窗：显示 / 隐藏（R7-10 移入子菜单，id 不变）。
pub(crate) const ID_COMPANION_TOGGLE: &str = "companion-toggle";
/// 会话悬浮窗：设置（R7-10 移入子菜单，id 不变）。
pub(crate) const ID_COMPANION_SETTINGS: &str = "companion-settings";
/// 会话悬浮窗：重置位置（D3，新增）。
pub(crate) const ID_COMPANION_RESET: &str = "companion-reset-position";
/// 更多：打开数据目录（新增）。
pub(crate) const ID_MORE_DATA_DIR: &str = "more-data-dir";
/// 更多：打开日志（新增）。
pub(crate) const ID_MORE_LOGS: &str = "more-logs";
/// 更多：复制诊断信息（新增）。
pub(crate) const ID_MORE_DIAGNOSTICS: &str = "more-diagnostics";
/// 更多：打开 GitHub（R7-10 移入 more，id 不变）。
pub(crate) const ID_OPEN_GITHUB: &str = "open-github";
/// 更多：关于（R10-04 从菜单根部的禁用版本号改为可点项，跳到设置「关于」节）。
pub(crate) const ID_MORE_ABOUT: &str = "more-about";
/// 更新入口三种阶段各自的 id（沿用 update_menu_spec 的动作映射）。
pub(crate) const ID_UPDATE_CHECK: &str = "check-update";
/// 更新入口：下载 / 重试下载。
pub(crate) const ID_UPDATE_DOWNLOAD: &str = "update-now";
/// 更新入口：重启以完成升级。
pub(crate) const ID_UPDATE_RESTART: &str = "update-restart";

/// 读当前状态（构建 / 刷新菜单的唯一事实入口）。
pub(crate) fn current_menu_state<R: Runtime>(app: &AppHandle<R>) -> TrayMenuState {
    // 档位区分在 core 判定：无签到活动的档位（国际版）不参与「待签到」集合。
    let progress = checkin::all_accounts_checked_in_today();
    let (update_action, update_label, update_enabled) =
        update_menu_spec(&crate::update_service::snapshot());
    TrayMenuState {
        checkin: CheckinMenuItem {
            checked: progress.checked,
            total: progress.total,
            accounts: progress.accounts,
            latest_clock: progress
                .latest_at
                .and_then(|ms| format_clock(ms, diagnostics::local_offset_seconds())),
            busy: CHECKIN_BUSY.load(Ordering::Acquire),
        },
        update: UpdateMenuItem {
            action: update_action,
            label: update_label,
            enabled: update_enabled,
        },
        // 勾选口径见 `menu_lightweight_active`：事实表 ∨ 权威缓存。不能只读事实表——
        // 销毁窗口后的那一轮派发里表还是旧值，任何一次重建都会把勾选改回未激活。
        lightweight: menu_lightweight_active(
            lightweight_fact(app),
            LIGHTWEIGHT_MODE.load(Ordering::Acquire),
        ),
        companion_enabled: !crate::is_screenshot_demo() && companion_desktop::is_enabled(app),
        busy: current_busy(),
    }
}

/// 原地更新「文案 + 是否可点」的菜单项句柄。
pub(crate) type LabelSetter = Box<dyn Fn(&str, bool) + Send + Sync>;

/// 原地更新勾选状态的菜单项句柄。
pub(crate) type CheckedSetter = Box<dyn Fn(bool) + Send + Sync>;

/// 回读勾选状态（自检用：`None` = 读不到）。
pub(crate) type CheckedReader = Box<dyn Fn() -> Option<bool> + Send + Sync>;

/// 可原地更新的菜单项句柄集合。
///
/// 与菜单同生共死：每次 `build_tray_menu` 整体重建一次（句柄随新菜单一起换掉）。
/// 之所以要存句柄，是因为勾选（R7-09）与「正在签到…」这类瞬时状态不能在**菜单正在
/// 展示时**用 `set_menu` 换掉整张菜单——那会在用户眼前闪一下（见 `refresh_tray_menu`
/// 的注释）。原地 `set_text` / `set_enabled` / `set_checked` 没有这个问题。
pub(crate) struct TraySetters {
    /// 签到项：`(文案, 是否可点)`。
    pub(crate) checkin: LabelSetter,
    /// 轻量模式勾选。
    pub(crate) lightweight: CheckedSetter,
    /// 轻量模式勾选的**回读**（验证原生后端是否接受了 `set_checked`）。
    pub(crate) lightweight_checked: CheckedReader,
    /// 退出项：`(文案, 是否可点)`。
    pub(crate) quit: LabelSetter,
}

/// 原地更新菜单项；句柄尚未登记（首次构建前）时什么也不做。
///
/// `locks::recover` 而非 `guard`：这是一份**可重建缓存**，中毒后取回旧值最多让
/// 一次原地更新落到上一张已废弃的菜单句柄上，下一次 `refresh_tray_menu` 会整体覆盖，
/// 不影响业务数据。
pub(crate) fn with_setters<T>(apply: impl FnOnce(&TraySetters) -> T) -> Option<T> {
    let guard = locks::recover(&TRAY_SETTERS);
    guard.as_ref().map(apply)
}

/// 按**事实表**同步缓存与菜单勾选（纠偏用），返回事实值（`true` = 主界面已释放）。
///
/// **调用时机有讲究**：它在 `destroy()` 之后立刻回读事实表会读到旧值（tauri 要等
/// 事件循环下一轮才注销窗口，见 [`menu_lightweight_active`]），因此「刚销毁 / 刚建出
/// 窗口」的路径不要用它，改用 [`apply_lightweight_active`]。这里留给**失败分支**
/// （没有任何窗口被销毁或建出来的那些路径）以及「按事实纠偏」的场合。
pub(crate) fn sync_lightweight_state<R: Runtime>(app: &AppHandle<R>) -> bool {
    let window_exists = app.get_webview_window(MAIN_WINDOW_LABEL).is_some();
    let state = lightweight_state(window_exists, LIGHTWEIGHT_MODE.load(Ordering::Acquire));
    LIGHTWEIGHT_MODE.store(state.active, Ordering::Release);
    with_setters(|setters| (setters.lightweight)(state.active));
    state.active
}

/// 原地刷新签到项与退出项（签到开始 / 结束时调用，不重建整张菜单）。
pub(crate) fn sync_checkin_items<R: Runtime>(app: &AppHandle<R>) {
    let state = current_menu_state(app);
    let (label, enabled) = checkin_item_spec(&state.checkin);
    with_setters(|setters| (setters.checkin)(&label, enabled));
    let (quit_label, quit_enabled) = quit_item_spec(state.busy);
    with_setters(|setters| (setters.quit)(&quit_label, quit_enabled));
}

/// 构建托盘菜单，并把可原地更新的句柄登记到 [`TRAY_SETTERS`]。
///
/// 结构完全来自 [`tray_menu_rows`]：改结构只需要改那一个纯函数，测试也断言同一份数据。
pub(crate) fn build_tray_menu<R: Runtime, M: Manager<R>>(
    app: &M,
    state: &TrayMenuState,
) -> tauri::Result<Menu<R>> {
    let mut builder = MenuBuilder::new(app);
    let mut checkin: Option<MenuItem<R>> = None;
    let mut lightweight: Option<CheckMenuItem<R>> = None;
    let mut quit: Option<MenuItem<R>> = None;

    for row in tray_menu_rows(state) {
        match row {
            MenuRow::Separator => {
                builder = builder.separator();
            }
            MenuRow::Item(spec) => match build_item(app, &spec)? {
                BuiltItem::Normal(item) => {
                    // `MenuBuilder::item` 只借用一次，随后可以把句柄移进登记表。
                    builder = builder.item(&item);
                    match spec.id {
                        ID_CHECKIN => checkin = Some(item),
                        ID_QUIT => quit = Some(item),
                        _ => {}
                    }
                }
                BuiltItem::Check(item) => {
                    builder = builder.item(&item);
                    if spec.id == ID_LIGHTWEIGHT {
                        lightweight = Some(item);
                    }
                }
            },
            MenuRow::Submenu {
                label,
                enabled,
                children,
            } => {
                let mut built: Vec<BuiltItem<R>> = Vec::with_capacity(children.len());
                for spec in &children {
                    built.push(build_item(app, spec)?);
                }
                let refs: Vec<&dyn tauri::menu::IsMenuItem<R>> =
                    built.iter().map(|item| item.as_menu_item()).collect();
                let submenu = Submenu::with_items(app, label, enabled, &refs)?;
                builder = builder.item(&submenu);
            }
        }
    }

    let menu = builder.build()?;
    install_setters(checkin, lightweight, quit);
    Ok(menu)
}

/// 重建托盘菜单（更新服务在阶段切换 / 下载跨 10% 时调用）。
///
/// 注意：不要在指针进入 / 点击回调里重建——菜单正在展示时 `set_menu` 会让它闪掉。
/// 勾选（轻量模式）与签到瞬时态因此走 [`with_setters`] 原地更新，不走这里。
pub(crate) fn refresh_tray_menu<R: Runtime>(app: &AppHandle<R>) {
    let state = current_menu_state(app);
    let Ok(menu) = build_tray_menu(app, &state) else {
        return;
    };
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_menu(Some(menu));
    }
}

/// 构建结果：普通项 / 勾选项（两者是不同的原生类型）。
enum BuiltItem<R: Runtime> {
    Normal(MenuItem<R>),
    Check(CheckMenuItem<R>),
}

impl<R: Runtime> BuiltItem<R> {
    fn as_menu_item(&self) -> &dyn tauri::menu::IsMenuItem<R> {
        match self {
            Self::Normal(item) => item,
            Self::Check(item) => item,
        }
    }
}

/// 按规格构造一项（`checked` 为 `Some` 时是勾选项）。
fn build_item<R: Runtime, M: Manager<R>>(
    app: &M,
    spec: &MenuItemSpec,
) -> tauri::Result<BuiltItem<R>> {
    match spec.checked {
        Some(checked) => Ok(BuiltItem::Check(CheckMenuItem::with_id(
            app,
            spec.id,
            &spec.label,
            spec.enabled,
            checked,
            None::<&str>,
        )?)),
        None => Ok(BuiltItem::Normal(MenuItem::with_id(
            app,
            spec.id,
            &spec.label,
            spec.enabled,
            None::<&str>,
        )?)),
    }
}

/// 登记需要原地更新的句柄（其余项不需要）。
///
/// 更新入口的阶段变化仍走整张重建（菜单 id 会随阶段变），所以不登记它的句柄。
fn install_setters<R: Runtime>(
    checkin: Option<MenuItem<R>>,
    lightweight: Option<CheckMenuItem<R>>,
    quit: Option<MenuItem<R>>,
) {
    let (Some(checkin), Some(quit), Some(lightweight)) = (checkin, quit, lightweight) else {
        return;
    };
    // `CheckMenuItem` 内部是 `Arc`，clone 出来的句柄指向同一个原生项：
    // 一个用于写入，一个用于回读自检。
    let lightweight_readback = lightweight.clone();
    let setters = TraySetters {
        checkin: Box::new(move |label: &str, enabled: bool| {
            let _ = checkin.set_text(label);
            let _ = checkin.set_enabled(enabled);
        }),
        quit: Box::new(move |label: &str, enabled: bool| {
            let _ = quit.set_text(label);
            let _ = quit.set_enabled(enabled);
        }),
        lightweight: Box::new(move |checked: bool| {
            let _ = lightweight.set_checked(checked);
        }),
        lightweight_checked: Box::new(move || lightweight_readback.is_checked().ok()),
    };
    *locks::recover(&TRAY_SETTERS) = Some(setters);
}

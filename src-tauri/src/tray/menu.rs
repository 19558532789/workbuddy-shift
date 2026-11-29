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
/// 会话悬浮窗：显示 / 隐藏（R7-10 移入子菜单，id 不变）。
pub(crate) const ID_COMPANION_TOGGLE: &str = "companion-toggle";
/// 会话悬浮窗：设置（R7-10 移入子菜单，id 不变）。
pub(crate) const ID_COMPANION_SETTINGS: &str = "companion-settings";
/// 更多：打开数据目录（新增）。
pub(crate) const ID_MORE_DATA_DIR: &str = "more-data-dir";
/// 更多：打开日志（新增）。
pub(crate) const ID_MORE_LOGS: &str = "more-logs";
/// 更多：复制诊断信息（新增）。
pub(crate) const ID_MORE_DIAGNOSTICS: &str = "more-diagnostics";
/// 更多：打开 GitHub（R7-10 移入 more，id 不变）。
pub(crate) const ID_OPEN_GITHUB: &str = "open-github";
/// 底部版本号（新增，禁用态灰字）。
pub(crate) const ID_VERSION: &str = "tray-version";
/// 更新入口三种阶段各自的 id（沿用 update_menu_spec 的动作映射）。
pub(crate) const ID_UPDATE_CHECK: &str = "check-update";
/// 更新入口：下载 / 重试下载。
pub(crate) const ID_UPDATE_DOWNLOAD: &str = "update-now";
/// 更新入口：重启以完成升级。
pub(crate) const ID_UPDATE_RESTART: &str = "update-restart";

/// 子菜单标题：会话悬浮窗。
const SUBMENU_COMPANION: &str = "会话悬浮窗";
/// 子菜单标题：更多（排障入口）。
const SUBMENU_MORE: &str = "更多";

/// 签到项文案里「今日已签到」的前缀。
const CHECKIN_DONE_PREFIX: &str = "今日已签到";
/// 签到项可点时的前缀（括号里补剩余数量）。
const CHECKIN_PENDING_PREFIX: &str = "一键签到";
/// 签到进行中的文案。
const CHECKIN_BUSY_LABEL: &str = "正在签到…";
/// 有账号但今天不需要签到的文案（旧「已签到」的等价表述）。
const CHECKIN_NOT_NEEDED_LABEL: &str = "今日无需签到";

/// 更新入口三种动作（菜单项 id 即对外契约）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum UpdateMenuAction {
    /// 检查更新。
    Check,
    /// 下载 / 重试下载。
    Download,
    /// 安装并重启。
    Restart,
}

impl UpdateMenuAction {
    /// 该动作对应的菜单 id（三种 id 与阶段一一对应，回归口径不变）。
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Check => ID_UPDATE_CHECK,
            Self::Download => ID_UPDATE_DOWNLOAD,
            Self::Restart => ID_UPDATE_RESTART,
        }
    }
}

/// 更新菜单项的阶段映射：`(动作, 文案, 是否可点)`。
///
/// 菜单与前端弹窗读同一份快照，因此同一时刻两处显示的是同一阶段。
/// `Error` 按是否已知目标版本区分两种重试文案：已知版本 → 重试下载；未知 → 重试检查。
pub(crate) fn update_menu_spec(snapshot: &UpdateSnapshot) -> (UpdateMenuAction, String, bool) {
    match snapshot.phase {
        UpdatePhase::Idle | UpdatePhase::UpToDate => {
            (UpdateMenuAction::Check, "检查更新".to_string(), true)
        }
        UpdatePhase::Checking => (UpdateMenuAction::Check, "正在检查…".to_string(), false),
        UpdatePhase::Available => (
            UpdateMenuAction::Download,
            match snapshot.latest.as_deref() {
                Some(latest) => format!("升级到 v{latest}"),
                None => "升级到新版本".to_string(),
            },
            true,
        ),
        UpdatePhase::Downloading => (
            UpdateMenuAction::Download,
            match snapshot.percent {
                Some(percent) => format!("正在下载更新 {percent}%"),
                None => "正在下载更新…".to_string(),
            },
            false,
        ),
        UpdatePhase::ReadyToRestart => (
            UpdateMenuAction::Restart,
            "重启以完成升级".to_string(),
            true,
        ),
        UpdatePhase::Error => {
            if snapshot.latest.is_some() {
                (
                    UpdateMenuAction::Download,
                    "更新失败，点击重试".to_string(),
                    true,
                )
            } else {
                (
                    UpdateMenuAction::Check,
                    "检查更新失败，点击重试".to_string(),
                    true,
                )
            }
        }
    }
}

/// 托盘「忙」的三种真实来源（决定「退出应用」是否可点）。
///
/// 只收录宿主能**观测到**的运行态：
/// - [`TrayBusy::Switch`]：`switch-progress` 事件（`commands/switch.rs` 已在推）；
/// - [`TrayBusy::Checkin`]：托盘自己的 `CHECKIN_BUSY`；
/// - [`TrayBusy::Update`]：更新快照处于下载阶段。
///
/// 存储清理（`storage_clean`）当前没有任何进度事件或公开运行标志，
/// 因此**不在此枚举内**——宁可少拦一项，也不在没有事实来源时假装知道。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TrayBusy {
    /// 空闲：可以退出。
    None,
    /// 账号切换进行中（关进程 / 复制会话可能持续数分钟）。
    Switch,
    /// 一键签到进行中。
    Checkin,
    /// 更新包下载中。
    Update,
}

impl TrayBusy {
    /// 忙碌原因（用于「退出应用」文案）；空闲返回 `None`。
    pub(crate) fn reason(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Switch => Some("正在切换账号"),
            Self::Checkin => Some("正在签到"),
            Self::Update => Some("正在下载更新"),
        }
    }
}

/// 签到项的输入（菜单文案的唯一数据来源）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CheckinMenuItem {
    /// 今日已签到的应签账号数。
    pub(crate) checked: usize,
    /// 参与今日判定的账号总数。
    pub(crate) total: usize,
    /// 账号库条目数（区分「没有账号」与「有账号但都不需要签到」）。
    pub(crate) accounts: usize,
    /// 今日最近一次签到的本地时刻（`HH:MM`），无记录为 `None`。
    pub(crate) latest_clock: Option<String>,
    /// 签到任务是否正在跑。
    pub(crate) busy: bool,
}

/// 更新项的输入（由 [`update_menu_spec`] 算出，独立成字段便于快照测试）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UpdateMenuItem {
    /// 点击后应执行的动作。
    pub(crate) action: UpdateMenuAction,
    /// 文案。
    pub(crate) label: String,
    /// 是否可点。
    pub(crate) enabled: bool,
}

/// 构建整张菜单所需的全部状态（纯数据，不含任何句柄）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TrayMenuState {
    /// 签到项。
    pub(crate) checkin: CheckinMenuItem,
    /// 更新项。
    pub(crate) update: UpdateMenuItem,
    /// 轻量模式勾选（事实：主界面是否已释放）。
    pub(crate) lightweight: bool,
    /// 会话悬浮窗是否可用（关闭 / 演示模式下两个子项都禁用）。
    pub(crate) companion_enabled: bool,
    /// 当前忙碌来源。
    pub(crate) busy: TrayBusy,
}

/// 单个菜单项的呈现规格（"给定状态 → 文案 / 是否可点 / 是否勾选"）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MenuItemSpec {
    /// 菜单 id（见本模块顶部的契约常量）。
    pub(crate) id: &'static str,
    /// 展示文案。
    pub(crate) label: String,
    /// 是否可点。
    pub(crate) enabled: bool,
    /// `Some` 表示勾选项（`CheckMenuItem`）；`None` 为普通项。
    pub(crate) checked: Option<bool>,
}

/// 菜单的一行：普通项 / 分隔符 / 子菜单。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MenuRow {
    /// 普通项（或勾选项，见 `checked`）。
    Item(MenuItemSpec),
    /// 分隔线。
    Separator,
    /// 子菜单。
    Submenu {
        /// 子菜单标题。
        label: &'static str,
        /// 是否可点（禁用时整组变灰）。
        enabled: bool,
        /// 子项。
        children: Vec<MenuItemSpec>,
    },
}

/// 签到项文案：`(文案, 是否可点)`。
///
/// 五种状态：
/// - 进行中 → 「正在签到…」（禁用，避免重复触发）；
/// - 账号库为空 → 「一键签到」（可点，保留入口）；
/// - 有账号但没有应签账号（只装了国际版 / 全部关闭自动签到）→ 「今日无需签到」（禁用）；
/// - 已全部签到 → 「今日已签到 x/y · HH:MM」（禁用，纯信息）；
/// - 还有剩余 → 「一键签到（剩 N 个）」（可点）。
pub(crate) fn checkin_item_spec(item: &CheckinMenuItem) -> (String, bool) {
    if item.busy {
        return (CHECKIN_BUSY_LABEL.to_string(), false);
    }
    if item.accounts == 0 {
        return (CHECKIN_PENDING_PREFIX.to_string(), true);
    }
    if item.total == 0 {
        return (CHECKIN_NOT_NEEDED_LABEL.to_string(), false);
    }
    if item.checked >= item.total {
        let label = match item.latest_clock.as_deref() {
            Some(clock) => format!(
                "{CHECKIN_DONE_PREFIX} {checked}/{total} · {clock}",
                checked = item.checked,
                total = item.total
            ),
            None => format!(
                "{CHECKIN_DONE_PREFIX} {checked}/{total}",
                checked = item.checked,
                total = item.total
            ),
        };
        return (label, false);
    }
    (
        format!(
            "{CHECKIN_PENDING_PREFIX}（剩 {pending} 个）",
            pending = item.total - item.checked
        ),
        true,
    )
}

/// 退出项文案：忙碌时隔断并说明原因，空闲时保持原文案。
pub(crate) fn quit_item_spec(busy: TrayBusy) -> (String, bool) {
    match busy.reason() {
        Some(reason) => (format!("退出应用（{reason}，请稍候）"), false),
        None => ("退出应用".to_string(), true),
    }
}

/// 底部版本号文案（禁用灰字）。
pub(crate) fn version_label() -> String {
    format!("v{}", update::APP_VERSION)
}

/// 从 `YYYY-MM-DD HH:MM:SS +08:00` 里截出本地时刻 `HH:MM`。
///
/// 无法识别的形态（如 core 在时间戳越界时返回的 `1234ms`）返回 `None`，
/// 由调用方降级成不带时刻的文案，绝不显示半截乱码。
pub(crate) fn clock_hh_mm(stamp: &str) -> Option<String> {
    let time = stamp.get(11..16)?;
    let bytes = time.as_bytes();
    if bytes.len() == 5
        && bytes[2] == b':'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 2 || byte.is_ascii_digit())
    {
        return Some(time.to_string());
    }
    None
}

/// 毫秒时间戳 → 本地 `HH:MM`（纯函数，时区偏移由调用方给出，便于单测）。
pub(crate) fn format_clock(ms: i64, offset_seconds: i32) -> Option<String> {
    clock_hh_mm(&diagnostics::format_timestamp_with_offset(
        ms,
        offset_seconds,
    ))
}

/// 整张菜单的结构（**单一来源**：`build_tray_menu` 只负责把这份数据变成原生菜单）。
pub(crate) fn tray_menu_rows(state: &TrayMenuState) -> Vec<MenuRow> {
    let (checkin_label, checkin_enabled) = checkin_item_spec(&state.checkin);
    let (quit_label, quit_enabled) = quit_item_spec(state.busy);
    vec![
        MenuRow::Item(MenuItemSpec {
            id: ID_OPEN_MAIN,
            label: "打开主界面".to_string(),
            enabled: true,
            checked: None,
        }),
        MenuRow::Item(MenuItemSpec {
            id: ID_CHECKIN,
            label: checkin_label,
            enabled: checkin_enabled,
            checked: None,
        }),
        MenuRow::Item(MenuItemSpec {
            id: state.update.action.id(),
            label: state.update.label.clone(),
            enabled: state.update.enabled,
            checked: None,
        }),
        MenuRow::Separator,
        MenuRow::Submenu {
            label: SUBMENU_COMPANION,
            enabled: state.companion_enabled,
            children: vec![
                MenuItemSpec {
                    id: ID_COMPANION_TOGGLE,
                    label: "显示 / 隐藏悬浮窗".to_string(),
                    enabled: state.companion_enabled,
                    checked: None,
                },
                MenuItemSpec {
                    id: ID_COMPANION_SETTINGS,
                    label: "悬浮窗设置".to_string(),
                    enabled: state.companion_enabled,
                    checked: None,
                },
            ],
        },
        MenuRow::Item(MenuItemSpec {
            id: ID_LIGHTWEIGHT,
            label: "轻量模式（释放主界面内存）".to_string(),
            enabled: true,
            checked: Some(state.lightweight),
        }),
        MenuRow::Separator,
        MenuRow::Submenu {
            label: SUBMENU_MORE,
            enabled: true,
            children: vec![
                MenuItemSpec {
                    id: ID_MORE_DATA_DIR,
                    label: "打开数据目录".to_string(),
                    enabled: true,
                    checked: None,
                },
                MenuItemSpec {
                    id: ID_MORE_LOGS,
                    label: "打开日志".to_string(),
                    enabled: true,
                    checked: None,
                },
                MenuItemSpec {
                    id: ID_MORE_DIAGNOSTICS,
                    label: "复制诊断信息".to_string(),
                    enabled: true,
                    checked: None,
                },
                MenuItemSpec {
                    id: ID_OPEN_GITHUB,
                    label: "打开 GitHub".to_string(),
                    enabled: true,
                    checked: None,
                },
            ],
        },
        MenuRow::Separator,
        MenuRow::Item(MenuItemSpec {
            id: ID_QUIT,
            label: quit_label,
            enabled: quit_enabled,
            checked: None,
        }),
        MenuRow::Item(MenuItemSpec {
            id: ID_VERSION,
            label: version_label(),
            enabled: false,
            checked: None,
        }),
    ]
}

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
        lightweight: lightweight_fact(app),
        companion_enabled: !crate::is_screenshot_demo() && companion_desktop::is_enabled(app),
        busy: current_busy(),
    }
}

/// 原地更新「文案 + 是否可点」的菜单项句柄。
pub(crate) type LabelSetter = Box<dyn Fn(&str, bool) + Send + Sync>;

/// 原地更新勾选状态的菜单项句柄。
pub(crate) type CheckedSetter = Box<dyn Fn(bool) + Send + Sync>;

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

/// 把「主界面是否存在」这个事实同步到缓存与菜单勾选。
///
/// R7-09 的核心：勾选只跟着事实走，缓存（`LIGHTWEIGHT_MODE`）降级为派生缓存。
/// 返回事实值（`true` = 主界面已释放）。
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
    };
    *locks::recover(&TRAY_SETTERS) = Some(setters);
}

//! 托盘菜单的**纯数据规格**：给定状态 → 每项文案 / 是否可点 / 是否勾选。
//!
//! 这里只有纯数据与纯函数，不碰菜单句柄、不碰 `AppHandle`，因此单测可以逐字断言
//! 「未签 / 已签 / 签到忙 / 切换中 / 清理中」下菜单长什么样。
//! 原生菜单由 `menu.rs` 按 [`tray_menu_rows`] 的输出构造，结构只有这一份定义。

use super::*;

// 子菜单标题与签到项文案（菜单里所有逐字文案的唯一出处）。
/// 子菜单标题：会话悬浮窗。
const SUBMENU_COMPANION: &str = "会话悬浮窗";
/// 子菜单标题：更多（排障入口）。
const SUBMENU_MORE: &str = "更多";

/// 签到项文案前缀：已全部签到（菜单宽度由最长项决定，这里刻意不用「今日」）。
const CHECKIN_DONE_PREFIX: &str = "已签到";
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

/// 托盘「忙」的真实来源（决定「退出应用」是否可点）。
///
/// 只收录宿主能**观测到**的运行态：
/// - [`TrayBusy::Switch`]：`switch-progress` 事件（`commands/switch.rs` 已在推）；
/// - [`TrayBusy::Checkin`]：托盘自己的 `CHECKIN_BUSY`；
/// - [`TrayBusy::Clean`]：`commands::clean_in_flight()`（清理请求的在飞计数）；
/// - [`TrayBusy::Update`]：更新快照处于下载阶段。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TrayBusy {
    /// 空闲：可以退出。
    None,
    /// 账号切换进行中（关进程 / 复制会话可能持续数分钟）。
    Switch,
    /// 一键签到进行中。
    Checkin,
    /// 存储清理进行中（移动文件 + 写库，中途退出会留下半完成的库）。
    Clean,
    /// 更新包下载中。
    Update,
}

impl TrayBusy {
    /// 忙碌原因（用于「退出应用」文案）；空闲返回 `None`。
    ///
    /// 文案尽量短：原生菜单宽度由最长项决定，`退出应用（原因）` 会直接撑宽整张菜单。
    pub(crate) fn reason(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Switch => Some("切换中"),
            Self::Checkin => Some("签到中"),
            Self::Clean => Some("清理中"),
            Self::Update => Some("下载更新中"),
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
/// - 已全部签到 → 「已签到 x/y · HH:MM」（禁用，纯信息）；
/// - 还有剩余 → 「一键签到（剩 N）」（可点）。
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
            "{CHECKIN_PENDING_PREFIX}（剩 {pending}）",
            pending = item.total - item.checked
        ),
        true,
    )
}

/// 退出项文案：忙碌时隔断并说明原因，空闲时保持原文案。
pub(crate) fn quit_item_spec(busy: TrayBusy) -> (String, bool) {
    match busy.reason() {
        Some(reason) => (format!("退出应用（{reason}）"), false),
        None => ("退出应用".to_string(), true),
    }
}

/// 版本号文案（菜单里只出现在「更多 → 关于」这一项）。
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
                MenuItemSpec {
                    // D3：拖到屏幕外/被 DPI 变化挤掉后的兜底复位。
                    id: ID_COMPANION_RESET,
                    label: "重置悬浮栏位置".to_string(),
                    enabled: state.companion_enabled,
                    checked: None,
                },
            ],
        },
        MenuRow::Item(MenuItemSpec {
            id: ID_LIGHTWEIGHT,
            label: "轻量模式".to_string(),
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
                // R10-04：版本号从菜单根部收进「更多」，并且从禁用灰字改成可点——
                // 点它打开主界面并跳到设置「关于」节（`#settings-about`）。
                // 菜单根部因此以「退出应用」收尾（通用桌面软件的惯例）。
                MenuItemSpec {
                    id: ID_MORE_ABOUT,
                    label: format!("关于 WorkBuddy Shift {}", version_label()),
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
        // 强制退出始终可用：不随忙态灰掉，作为窗口 / 托盘无响应时的兜底退出入口。
        MenuRow::Item(MenuItemSpec {
            id: ID_FORCE_QUIT,
            label: "强制退出（可能中断未完成写入）".to_string(),
            enabled: true,
            checked: None,
        }),
    ]
}

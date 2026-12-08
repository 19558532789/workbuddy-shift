//! R7-10：菜单结构与 id 契约（给定状态 → 每项文案 / 是否可点 / 是否勾选）。

fn menu_state(
    checkin: super::super::CheckinMenuItem,
    busy: super::super::TrayBusy,
    update: super::super::UpdateMenuItem,
) -> super::super::TrayMenuState {
    super::super::TrayMenuState {
        checkin,
        update,
        lightweight: false,
        companion_enabled: true,
        busy,
    }
}

fn idle_update() -> super::super::UpdateMenuItem {
    super::super::UpdateMenuItem {
        action: super::super::UpdateMenuAction::Check,
        label: "检查更新".to_string(),
        enabled: true,
    }
}

/// 把菜单结构拍平成便于断言的字符串序列（子项写成 `子菜单 > 子项`）。
fn flatten(rows: &[super::super::MenuRow]) -> Vec<String> {
    let mut out = Vec::new();
    for row in rows {
        match row {
            super::super::MenuRow::Separator => out.push("----".to_string()),
            super::super::MenuRow::Item(item) => out.push(format!(
                "[{}] {} (enabled={}, checked={:?})",
                item.id, item.label, item.enabled, item.checked
            )),
            super::super::MenuRow::Submenu {
                label,
                enabled,
                children,
            } => {
                out.push(format!("▸ {label} (enabled={enabled})"));
                for child in children {
                    out.push(format!(
                        "  [{}] {} (enabled={})",
                        child.id, child.label, child.enabled
                    ));
                }
            }
        }
    }
    out
}

/// 未签到：签到项带剩余数量并可点；结构符合清单目标（含「更多」子菜单，
/// 根部以「退出应用 + 强制退出」收尾，版本号收在「更多 → 关于」——R10-04 / Q2）。
#[test]
fn tray_menu_structure_when_pending() {
    let state = menu_state(
        super::super::CheckinMenuItem {
            checked: 2,
            total: 4,
            accounts: 4,
            latest_clock: Some("09:12".to_string()),
            busy: false,
        },
        super::super::TrayBusy::None,
        idle_update(),
    );
    let rows = super::super::tray_menu_rows(&state);
    let version = format!("v{}", wb_shift_core::modules::update::APP_VERSION);
    assert_eq!(
        flatten(&rows),
        vec![
            "[open-main-window] 打开主界面 (enabled=true, checked=None)".to_string(),
            "[checkin-all] 一键签到（剩 2） (enabled=true, checked=None)".to_string(),
            "[check-update] 检查更新 (enabled=true, checked=None)".to_string(),
            "----".to_string(),
            "▸ 会话悬浮窗 (enabled=true)".to_string(),
            "  [companion-toggle] 显示 / 隐藏悬浮窗 (enabled=true)".to_string(),
            "  [companion-settings] 悬浮窗设置 (enabled=true)".to_string(),
            "  [companion-reset-position] 重置悬浮栏位置 (enabled=true)".to_string(),
            "[lightweight-mode] 轻量模式 (enabled=true, checked=Some(false))".to_string(),
            "----".to_string(),
            "▸ 更多 (enabled=true)".to_string(),
            "  [more-data-dir] 打开数据目录 (enabled=true)".to_string(),
            "  [more-logs] 打开日志 (enabled=true)".to_string(),
            "  [more-diagnostics] 复制诊断信息 (enabled=true)".to_string(),
            "  [open-github] 打开 GitHub (enabled=true)".to_string(),
            format!("  [more-about] 关于 WorkBuddy Shift {version} (enabled=true)"),
            "----".to_string(),
            "[quit-app] 退出应用 (enabled=true, checked=None)".to_string(),
            "[force-quit-app] 强制退出（可能中断未完成写入） (enabled=true, checked=None)"
                .to_string(),
        ]
    );
}

/// R10-04 + Q2：版本号不占菜单根部的位置，退出项之后只剩「强制退出」兜底。
///
/// 三条硬约束（用户反馈的原文诉求是「最底下应该是退出，不是版本号」）：
/// 1. 根部倒数第二行是「退出应用」——正常退出仍是首选；
/// 2. 最后一行是始终可用的「强制退出」——窗口 / 托盘无响应时的兜底，不随忙态灰掉；
/// 3. 「更多 → 关于 WorkBuddy Shift vX」可点且带版本号（版本号只取 crate 版本，不写死）。
#[test]
fn tray_menu_ends_with_force_quit_and_more_holds_about() {
    let state = menu_state(
        super::super::CheckinMenuItem {
            checked: 2,
            total: 4,
            accounts: 4,
            latest_clock: Some("09:12".to_string()),
            busy: false,
        },
        super::super::TrayBusy::None,
        idle_update(),
    );
    let rows = super::super::tray_menu_rows(&state);

    // 1. 根部（跳过子菜单内部）最后两个普通项：先「退出应用」，再「强制退出」。
    let mut root_items = rows.iter().rev().filter_map(|row| match row {
        super::super::MenuRow::Item(item) => Some(item),
        _ => None,
    });
    let force_quit = root_items.next().expect("菜单里必须有根部普通项");
    let quit = root_items.next().expect("退出项必须紧挨在强制退出之前");
    assert_eq!(
        force_quit.id, "force-quit-app",
        "菜单根部必须以「强制退出」兜底收尾"
    );
    assert!(force_quit.enabled, "强制退出必须始终可点");
    assert_eq!(quit.id, "quit-app", "强制退出之前应是正常「退出应用」");
    assert_eq!(quit.label, "退出应用");

    // 2. 版本号只出现在「更多」子菜单里，且是可点项（不再有禁用灰字的 tray-version）。
    let more = rows
        .iter()
        .find_map(|row| match row {
            super::super::MenuRow::Submenu {
                label, children, ..
            } if *label == "更多" => Some(children),
            _ => None,
        })
        .expect("菜单里必须有「更多」子菜单");
    let about = more
        .last()
        .expect("「更多」子菜单不能为空（末尾应是关于项）");
    assert_eq!(about.id, "more-about");
    assert!(about.enabled, "关于项必须可点");
    assert_eq!(
        about.label,
        format!(
            "关于 WorkBuddy Shift v{}",
            wb_shift_core::modules::update::APP_VERSION
        )
    );
    assert!(about
        .label
        .contains(wb_shift_core::modules::update::APP_VERSION));
    assert_eq!(about.checked, None, "关于项是普通项，不是勾选项");

    // 根部任何位置都不该再有版本号项（R10-04 删掉了 `ID_VERSION`）。
    assert!(
        !rows.iter().any(|row| matches!(
            row,
            super::super::MenuRow::Item(item) if item.id == "tray-version"
        )),
        "菜单根部不得保留 tray-version"
    );
}

/// 轻量模式已激活：勾选项 `checked = Some(true)`，文案与 id 都不变。
///
/// 单一结构来源的守卫：勾选态只由 `MenuItemSpec.checked` 表达，
/// 不允许为了「让它看得见」去改文案（行首加 ✓）或改 id。
#[test]
fn tray_menu_structure_when_lightweight_active() {
    let state = super::super::TrayMenuState {
        checkin: super::super::CheckinMenuItem {
            checked: 4,
            total: 4,
            accounts: 4,
            latest_clock: Some("13:08".to_string()),
            busy: false,
        },
        update: idle_update(),
        lightweight: true,
        companion_enabled: true,
        busy: super::super::TrayBusy::None,
    };
    let rows = super::super::tray_menu_rows(&state);

    let lightweight = rows
        .iter()
        .find_map(|row| match row {
            super::super::MenuRow::Item(item) if item.id == "lightweight-mode" => {
                Some(item.clone())
            }
            _ => None,
        })
        .expect("菜单里必须有轻量模式项");
    assert_eq!(lightweight.id, "lightweight-mode", "菜单 id 是契约，不得变");
    assert_eq!(
        lightweight.label, "轻量模式",
        "勾选只走原生 checked，文案不带任何记号"
    );
    assert_eq!(lightweight.checked, Some(true));
    assert!(lightweight.enabled);

    // 全菜单只有一个勾选项（勾选态不会被误用到别的行）。
    let checked_rows: Vec<&str> = rows
        .iter()
        .filter_map(|row| match row {
            super::super::MenuRow::Item(item) if item.checked.is_some() => Some(item.id),
            _ => None,
        })
        .collect();
    assert_eq!(checked_rows, vec!["lightweight-mode"]);
}

/// 已签到：文案带「x/y · 时间」且不可点（纯信息项）。
#[test]
fn tray_menu_structure_when_all_checked_in() {
    let state = menu_state(
        super::super::CheckinMenuItem {
            checked: 4,
            total: 4,
            accounts: 4,
            latest_clock: Some("09:12".to_string()),
            busy: false,
        },
        super::super::TrayBusy::None,
        idle_update(),
    );
    let rows = super::super::tray_menu_rows(&state);
    let checkin = rows
        .iter()
        .find_map(|row| match row {
            super::super::MenuRow::Item(item) if item.id == "checkin-all" => Some(item.clone()),
            _ => None,
        })
        .expect("菜单里必须有签到项");
    assert_eq!(checkin.label, "已签到 4/4 · 09:12");
    assert!(!checkin.enabled, "已签到不应再可点");
}

/// 签到忙：文案「正在签到…」且禁用，避免重复触发。
#[test]
fn tray_menu_structure_when_checkin_busy() {
    let state = menu_state(
        super::super::CheckinMenuItem {
            checked: 1,
            total: 4,
            accounts: 4,
            latest_clock: Some("09:12".to_string()),
            busy: true,
        },
        super::super::TrayBusy::Checkin,
        idle_update(),
    );
    let (label, enabled) = super::super::checkin_item_spec(&state.checkin);
    assert_eq!(label, "正在签到…");
    assert!(!enabled);
    let (quit_label, quit_enabled) = super::super::quit_item_spec(state.busy);
    assert_eq!(quit_label, "退出应用（签到中）");
    assert!(!quit_enabled, "签到中退出会打断流程");
}

/// 切换中：退出项禁用并给出原因，其它项保持可用。
#[test]
fn tray_menu_structure_when_switching_blocks_quit() {
    let state = menu_state(
        super::super::CheckinMenuItem {
            checked: 0,
            total: 2,
            accounts: 2,
            latest_clock: None,
            busy: false,
        },
        super::super::TrayBusy::Switch,
        idle_update(),
    );
    let rows = super::super::tray_menu_rows(&state);
    let quit = rows
        .iter()
        .find_map(|row| match row {
            super::super::MenuRow::Item(item) if item.id == "quit-app" => Some(item.clone()),
            _ => None,
        })
        .expect("菜单里必须有退出项");
    assert_eq!(quit.label, "退出应用（切换中）");
    assert!(!quit.enabled);

    // 同一状态下签到项不受影响。
    let checkin = rows
        .iter()
        .find_map(|row| match row {
            super::super::MenuRow::Item(item) if item.id == "checkin-all" => Some(item.clone()),
            _ => None,
        })
        .expect("菜单里必须有签到项");
    assert_eq!(checkin.label, "一键签到（剩 2）");
    assert!(checkin.enabled);
}

/// 清理中：退出项禁用且文案说清原因（清理是「移动文件 + 写库」，中途退出会留半成品）。
#[test]
fn tray_menu_structure_when_clean_in_flight_blocks_quit() {
    let state = menu_state(
        super::super::CheckinMenuItem {
            checked: 0,
            total: 2,
            accounts: 2,
            latest_clock: None,
            busy: false,
        },
        super::super::TrayBusy::Clean,
        idle_update(),
    );
    let rows = super::super::tray_menu_rows(&state);
    let quit = rows
        .iter()
        .find_map(|row| match row {
            super::super::MenuRow::Item(item) if item.id == "quit-app" => Some(item.clone()),
            _ => None,
        })
        .expect("菜单里必须有退出项");
    assert_eq!(quit.label, "退出应用（清理中）");
    assert!(quit.label.contains("清理中"));
    assert!(!quit.enabled, "清理中退出会中断写库");
}

/// 每一种忙态都要给出原因，且只有空闲时可点（退出保护的完整矩阵）。
#[test]
fn quit_item_spec_covers_every_busy_source() {
    use super::super::{quit_item_spec, TrayBusy};

    assert_eq!(
        quit_item_spec(TrayBusy::None),
        ("退出应用".to_string(), true)
    );
    for (busy, reason) in [
        (TrayBusy::Switch, "切换中"),
        (TrayBusy::Checkin, "签到中"),
        (TrayBusy::Clean, "清理中"),
        (TrayBusy::Update, "下载更新中"),
    ] {
        let (label, enabled) = quit_item_spec(busy);
        assert!(!enabled, "{busy:?} 期间不应允许退出");
        assert_eq!(label, format!("退出应用（{reason}）"));
    }
}

/// 没有应签账号（账号库为空 / 全是国际版）：保留「一键签到」入口。
#[test]
fn checkin_item_spec_without_accounts_keeps_entry() {
    let item = super::super::CheckinMenuItem {
        checked: 0,
        total: 0,
        accounts: 0,
        latest_clock: None,
        busy: false,
    };
    assert_eq!(
        super::super::checkin_item_spec(&item),
        ("一键签到".to_string(), true)
    );
}

/// 有账号但今天没有应签账号（只有国际版 / 全部关闭自动签到）：纯信息项。
#[test]
fn checkin_item_spec_when_no_account_needs_checkin() {
    let item = super::super::CheckinMenuItem {
        checked: 0,
        total: 0,
        accounts: 2,
        latest_clock: None,
        busy: false,
    };
    assert_eq!(
        super::super::checkin_item_spec(&item),
        ("今日无需签到".to_string(), false)
    );
}

/// 已签到但没有时间戳（历史日志缺 ts）时不显示半截时间。
#[test]
fn checkin_item_spec_omits_clock_when_unknown() {
    let item = super::super::CheckinMenuItem {
        checked: 3,
        total: 3,
        accounts: 3,
        latest_clock: None,
        busy: false,
    };
    assert_eq!(
        super::super::checkin_item_spec(&item),
        ("已签到 3/3".to_string(), false)
    );
}

/// 时刻截取：只接受 `YYYY-MM-DD HH:MM:SS ...` 形态，其余一律 `None`。
#[test]
fn clock_hh_mm_accepts_only_full_timestamps() {
    use super::super::{clock_hh_mm, format_clock};

    assert_eq!(
        clock_hh_mm("2026-11-29 09:12:33 +08:00"),
        Some("09:12".to_string())
    );
    assert_eq!(
        clock_hh_mm("2026-11-29 23:59:00 -05:00"),
        Some("23:59".to_string())
    );
    // core 在时间戳越界时会返回 `1234ms` 这种降级形态。
    assert_eq!(clock_hh_mm("1234ms"), None);
    assert_eq!(clock_hh_mm(""), None);
    assert_eq!(clock_hh_mm("2026-11-29"), None);

    // 固定 offset 的纯函数版本（不读本机时区）：UTC 00:00 在 +08:00 是 08:00。
    assert_eq!(
        format_clock(1_785_801_600_000, 8 * 3600),
        Some("08:00".to_string())
    );
}

/// 版本项文案只取 crate 版本，不允许写死。
#[test]
fn version_label_uses_crate_version() {
    assert_eq!(
        super::super::version_label(),
        format!("v{}", wb_shift_core::modules::update::APP_VERSION)
    );
}

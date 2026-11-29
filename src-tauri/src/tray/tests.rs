use super::{
    format_checkin_tooltip, is_silent_startup, should_activate_on_second_launch,
    should_keep_tray_alive, should_wake_main_window, tray_icon_variant, MouseButton,
    MouseButtonState, TrayIconVariant,
};
// 平台专属依赖按「真正用到它的用例所在平台」导入，避免在另一平台上成为
// unused import（CI 的 `-D warnings` 会把 unused 直接判错）：
// - `tray_icon()` 只被 macOS 与非 Windows 的素材用例调用；
// - `taskbar_uses_light_theme()` 只被 Windows 的真机自检用例调用，其定义本身也是
//   `#[cfg(windows)]`，无条件导入会让非 Windows 目标直接找不到该名字。
#[cfg(windows)]
use super::taskbar_uses_light_theme;
#[cfg(not(windows))]
use super::tray_icon;
use serde_json::json;

#[test]
fn runtime_exit_with_no_code_keeps_tray() {
    assert!(should_keep_tray_alive(None));
    assert!(!should_keep_tray_alive(Some(0)));
}

#[cfg(target_os = "macos")]
#[test]
fn tray_icon_has_transparency_and_antialiasing() {
    let icon = tray_icon();
    assert_eq!((icon.width(), icon.height()), (36, 36));
    assert!(icon
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| pixel[3] == 0));
    assert!(icon
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| (1..=254).contains(&pixel[3])));
}

/// Linux：托盘素材必须是**彩色透明底**，避免退化成白块 / 白底方图。
#[cfg(not(any(target_os = "macos", windows)))]
#[test]
fn tray_icon_is_colored_on_transparent_background() {
    let icon = tray_icon();
    assert_eq!((icon.width(), icon.height()), (32, 32));
    let px: Vec<&[u8]> = icon.rgba().chunks_exact(4).collect();
    assert!(px.iter().any(|p| p[3] == 255), "应存在不透明像素");
    assert!(
        px.iter().any(|p| p[3] == 0),
        "背景必须透明：满幅不透明方图会在深色任务栏上显示为白底方块"
    );
    let colored = px.iter().filter(|p| p[3] > 200).any(|p| {
        (p[0] as i32 - p[1] as i32).abs() > 12
            || (p[1] as i32 - p[2] as i32).abs() > 12
            || (p[0] as i32 - p[2] as i32).abs() > 12
    });
    assert!(
        colored,
        "托盘图标必须是彩色的（Windows 不支持模板图标语义）"
    );
}

/// 单色素材本身的性质：透明底、单一墨色，且黑猫确实比白猫暗。
///
/// 这里直接读文件而不是走 `tray_icon()`，让 Windows 之外也能校验素材。
#[test]
fn mono_icons_are_transparent_single_ink() {
    let black: &[u8] = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/icons/tray-icon-mono-black.rgba"
    ));
    let white: &[u8] = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/icons/tray-icon-mono-white.rgba"
    ));
    for (name, bytes) in [("黑猫", black), ("白猫", white)] {
        assert_eq!(bytes.len(), 32 * 32 * 4, "{name}素材尺寸应为 32×32");
        let px: Vec<&[u8]> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p.as_slice())
            .collect();
        assert!(px.iter().any(|p| p[3] == 0), "{name}背景必须透明");
        assert!(px.iter().any(|p| p[3] == 255), "{name}应存在不透明像素");
        let inks: std::collections::HashSet<&[u8]> =
            px.iter().filter(|p| p[3] > 0).map(|p| &p[..3]).collect();
        assert_eq!(
            inks.len(),
            1,
            "{name}必须是单一墨色（模板剪影不该有彩色边缘）"
        );
    }
    let ink = |bytes: &[u8]| {
        let p = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .find(|p| p[3] == 255)
            .unwrap()
            .as_slice();
        p[0] as u32 + p[1] as u32 + p[2] as u32
    };
    assert!(ink(black) < ink(white), "黑猫必须比白猫暗");
}

/// 主题 → 素材的映射：浅色任务栏配黑猫，深色配白猫，读不到则退回彩色。
#[test]
fn tray_icon_variant_follows_taskbar_theme() {
    assert_eq!(
        tray_icon_variant(Some(true)),
        TrayIconVariant::MonoBlack,
        "浅色任务栏下白猫会隐形，必须用深色猫"
    );
    assert_eq!(
        tray_icon_variant(Some(false)),
        TrayIconVariant::MonoWhite,
        "深色任务栏下黑猫会隐形，必须用浅色猫"
    );
    assert_eq!(
        tray_icon_variant(None),
        TrayIconVariant::Color,
        "读不到主题时退回彩色素材，不能盲猜黑白"
    );
}

/// 真机自检：Windows 上必须读得到「Windows 模式」。
///
/// 这条断言同时是「自适应方案在真实机器上到底行不行」的答案：读得到就按主题切换，
/// 读不到则生产代码会退回彩色素材（不会显示异常，但自适应形同虚设）。
/// 只在 Windows 上跑。
#[cfg(windows)]
#[test]
fn taskbar_theme_is_readable_on_windows() {
    assert!(
        taskbar_uses_light_theme().is_some(),
        "读不到 SystemUsesLightTheme：自适应不可用，应改为固定素材"
    );
}

/// 左键「抬起」才唤窗；右键、按下都不唤窗。
///
/// macOS 例外：左键要留给菜单，唤窗判定必须为 false。
#[test]
fn tray_left_click_release_wakes_main_window_only_off_macos() {
    assert_eq!(
        should_wake_main_window(MouseButton::Left, MouseButtonState::Up),
        !cfg!(target_os = "macos")
    );
    assert!(!should_wake_main_window(
        MouseButton::Left,
        MouseButtonState::Down
    ));
    assert!(!should_wake_main_window(
        MouseButton::Right,
        MouseButtonState::Up
    ));
    assert!(!should_wake_main_window(
        MouseButton::Middle,
        MouseButtonState::Up
    ));
}
#[test]
fn silent_startup_matches_exact_hidden_arg() {
    assert!(is_silent_startup(["--hidden"]));
    assert!(is_silent_startup(["workbuddy-shift-desktop", "--hidden"]));
    assert!(is_silent_startup([
        "workbuddy-shift-desktop",
        "--hidden",
        "--debug"
    ]));
}

#[test]
fn silent_startup_rejects_unrelated_and_substring_args() {
    assert!(!is_silent_startup(Vec::<&str>::new()));
    assert!(!is_silent_startup(["workbuddy-shift-desktop"]));
    assert!(!is_silent_startup(["workbuddy-shift-desktop", "--debug"]));
    assert!(!is_silent_startup([
        "workbuddy-shift-desktop",
        "--hidden=true"
    ]));
    assert!(!is_silent_startup(["workbuddy-shift-desktop", "-hidden"]));
    assert!(!is_silent_startup([
        "workbuddy-shift-desktop",
        "--hidden-x"
    ]));
    assert!(!is_silent_startup(["workbuddy-shift-desktop", "x--hidden"]));
}

#[test]
fn second_launch_with_exact_hidden_arg_does_not_activate() {
    // 插件回传的 args 含 argv[0]，静默判定必须整参相等。
    assert!(!should_activate_on_second_launch([
        "workbuddy-shift-desktop",
        "--hidden"
    ]));
}

#[test]
fn second_launch_activates_unless_exact_hidden_arg() {
    assert!(should_activate_on_second_launch(Vec::<&str>::new()));
    assert!(should_activate_on_second_launch([
        "workbuddy-shift-desktop"
    ]));
    assert!(should_activate_on_second_launch([
        "workbuddy-shift-desktop",
        "--debug"
    ]));
    assert!(should_activate_on_second_launch([
        "workbuddy-shift-desktop",
        "--hidden-x"
    ]));
    assert!(should_activate_on_second_launch([
        "workbuddy-shift-desktop",
        "x--hidden"
    ]));
}

#[test]
fn tooltip_when_no_accounts() {
    assert_eq!(
        format_checkin_tooltip(&json!({"accounts": []})),
        "没有可签到的账号"
    );
}

#[test]
fn tooltip_when_accounts_missing() {
    assert_eq!(format_checkin_tooltip(&json!({})), "没有可签到的账号");
}

#[test]
fn tooltip_reports_overlapping_checkin_as_busy() {
    assert_eq!(
        format_checkin_tooltip(&json!({
            "accounts": [],
            "status": "skipped",
            "reason": "already_running"
        })),
        "签到任务正在进行，请稍后再试"
    );
}

#[test]
fn tooltip_summarizes_success_already_error() {
    let payload = json!({
        "accounts": [
            {"result": "success"},
            {"result": "success"},
            {"result": "already"},
            {"result": "error"},
            {"result": "error"},
            {"result": "error"}
        ]
    });
    assert_eq!(
        format_checkin_tooltip(&payload),
        "签到完成：成功 2，已签 1，失败 3"
    );
}

/// 国际版账号签到结果为 inactive：单列「未开放」，不计入失败。
#[test]
fn tooltip_separates_inactive_variant_results() {
    let payload = json!({
        "accounts": [
            {"result": "success", "variant": "cn"},
            {"result": "inactive", "inactive": true, "variant": "ai"}
        ]
    });
    assert_eq!(
        format_checkin_tooltip(&payload),
        "签到完成：成功 1，已签 0，失败 0，未开放 1"
    );
}

#[test]
fn checkin_succeeded_requires_all_ok() {
    use super::checkin_succeeded;
    assert!(!checkin_succeeded(&json!({})));
    assert!(!checkin_succeeded(&json!({"accounts": []})));
    assert!(checkin_succeeded(&json!({
        "accounts": [{"result": "success"}, {"result": "already"}]
    })));
    assert!(!checkin_succeeded(&json!({
        "accounts": [{"result": "success"}, {"result": "error"}]
    })));
    // inactive 不是失败：仍弹通知，但绝不伪造成成功。
    assert!(checkin_succeeded(&json!({
        "accounts": [{"result": "success"}, {"result": "inactive"}]
    })));
    assert!(!checkin_succeeded(&json!({
        "accounts": [{"result": "inactive"}, {"result": "error"}]
    })));
}

#[test]
fn app_bundle_path_from_packaged_exe() {
    use std::path::Path;
    let exe = Path::new("/Applications/workbuddy-shift.app/Contents/MacOS/workbuddy-shift-desktop");
    assert_eq!(
        super::app_bundle_path_from_exe(exe),
        Some(Path::new("/Applications/workbuddy-shift.app"))
    );
}

#[test]
fn app_bundle_path_none_outside_app_bundle() {
    use std::path::Path;
    assert!(super::app_bundle_path_from_exe(Path::new("/tmp/exec")).is_none());
    assert!(super::app_bundle_path_from_exe(Path::new(
        "/Users/x/target/debug/workbuddy-shift-desktop"
    ))
    .is_none());
    assert!(super::app_bundle_path_from_exe(Path::new(
        "/Applications/workbuddy-shift.app/Contents/Resources/icon.icns"
    ))
    .is_none());
}

#[test]
fn tooltip_ignores_unknown_results() {
    let payload = json!({
        "accounts": [
            {"result": "success"},
            {"result": "skipped"},
            {"result": null}
        ]
    });
    assert_eq!(
        format_checkin_tooltip(&payload),
        "签到完成：成功 1，已签 0，失败 0"
    );
}

/// 托盘更新入口的阶段映射（文案见 design §6，菜单与前端弹窗共用同一快照）。
#[test]
fn update_menu_spec_maps_each_phase_to_its_entry() {
    use super::{update_menu_spec, UpdateMenuAction, UpdatePhase, UpdateSnapshot};

    let snapshot = |phase: UpdatePhase, latest: Option<&str>, percent: Option<u8>| UpdateSnapshot {
        phase,
        latest: latest.map(str::to_string),
        percent,
        message: None,
        // 说明与发布日期只影响前端卡片，托盘菜单文案不看这两个字段。
        notes: None,
        published_at: None,
        checked_at: None,
        busy_kind: None,
        busy_since: None,
        manual_install_required: false,
    };

    assert_eq!(
        update_menu_spec(&snapshot(UpdatePhase::Idle, None, None)),
        (UpdateMenuAction::Check, "检查更新".to_string(), true)
    );
    assert_eq!(
        update_menu_spec(&snapshot(UpdatePhase::UpToDate, None, None)),
        (UpdateMenuAction::Check, "检查更新".to_string(), true)
    );
    assert_eq!(
        update_menu_spec(&snapshot(UpdatePhase::Checking, None, None)),
        (UpdateMenuAction::Check, "正在检查…".to_string(), false),
        "检查中不可重复点击"
    );
    assert_eq!(
        update_menu_spec(&snapshot(UpdatePhase::Available, Some("0.1.48"), None)),
        (
            UpdateMenuAction::Download,
            "升级到 v0.1.48".to_string(),
            true
        )
    );
    assert_eq!(
        update_menu_spec(&snapshot(
            UpdatePhase::Downloading,
            Some("0.1.48"),
            Some(42)
        )),
        (
            UpdateMenuAction::Download,
            "正在下载更新 42%".to_string(),
            false
        )
    );
    assert_eq!(
        update_menu_spec(&snapshot(UpdatePhase::Downloading, Some("0.1.48"), None)),
        (
            UpdateMenuAction::Download,
            "正在下载更新…".to_string(),
            false
        ),
        "总量未知时只显示进行中，不显示假百分比"
    );
    assert_eq!(
        update_menu_spec(&snapshot(UpdatePhase::ReadyToRestart, Some("0.1.48"), None)),
        (
            UpdateMenuAction::Restart,
            "重启以完成升级".to_string(),
            true
        ),
        "重启时机由用户决定，不自动重启"
    );
    assert_eq!(
        update_menu_spec(&snapshot(UpdatePhase::Error, Some("0.1.48"), None)),
        (
            UpdateMenuAction::Download,
            "更新失败，点击重试".to_string(),
            true
        ),
        "已知目标版本 → 重试的是下载"
    );
    assert_eq!(
        update_menu_spec(&snapshot(UpdatePhase::Error, None, None)),
        (
            UpdateMenuAction::Check,
            "检查更新失败，点击重试".to_string(),
            true
        ),
        "未知版本 → 重试的是检查"
    );
}

// ---------------------------------------------------------------------------
// R7-09：轻量模式状态机
// ---------------------------------------------------------------------------

/// 四象限：勾选只跟事实走，缓存与事实不一致时必须被发现（随后回写缓存）。
#[test]
fn lightweight_state_follows_window_fact_in_all_four_quadrants() {
    use super::lightweight_state;

    // 窗口在、缓存 false：都已释放为假，缓存一致。
    assert_eq!(
        lightweight_state(true, false),
        super::LightweightState {
            active: false,
            cache_stale: false
        }
    );
    // 窗口在、缓存 true：缓存谎报「已释放」，必须标记陈旧。
    assert_eq!(
        lightweight_state(true, true),
        super::LightweightState {
            active: false,
            cache_stale: true
        },
        "窗口还在就不能显示 ✓"
    );
    // 窗口不在、缓存 false：真实已释放但缓存没跟上。
    assert_eq!(
        lightweight_state(false, false),
        super::LightweightState {
            active: true,
            cache_stale: true
        }
    );
    // 窗口不在、缓存 true：一致。
    assert_eq!(
        lightweight_state(false, true),
        super::LightweightState {
            active: true,
            cache_stale: false
        }
    );
}

/// 失败分支的用户文案必须带固定前缀（通知与 error.log 用同一份措辞）。
///
/// 这里只断言**纯函数**：宿主侧 `AppHandle` 无法在单测里构造（tauri 的 `test`
/// feature 未启用），所以不断言「通知被调用」这种无法落地的事实。
#[test]
fn lightweight_failure_message_keeps_prefix_and_detail() {
    use super::lightweight_failure_message;

    assert_eq!(
        lightweight_failure_message("窗口正在被销毁"),
        "轻量模式切换失败：窗口正在被销毁"
    );
    assert_eq!(
        super::REBUILD_FAILED_BODY,
        "主界面重建失败，请退出应用后重开"
    );
}

/// 一次性提示标记：损坏 → 空对象；打标记保留既有键（两个提示互不覆盖）。
#[test]
fn hint_marker_merges_without_dropping_existing_keys() {
    use super::{read_hints, with_hint_marked};

    assert_eq!(read_hints(None), json!({}));
    assert_eq!(read_hints(Some("not json")), json!({}));
    assert_eq!(read_hints(Some("[]")), json!({}), "非对象一律按空处理");

    let existing = json!({ "otherHint": true });
    let merged = with_hint_marked(&existing, "lightweightHintShown");
    assert_eq!(
        merged,
        json!({ "otherHint": true, "lightweightHintShown": true })
    );
    // 重复打同一个键是幂等的。
    assert_eq!(with_hint_marked(&merged, "lightweightHintShown"), merged);
    // 输入不是对象时也要能落盘成对象。
    assert_eq!(
        with_hint_marked(&json!("oops"), "lightweightHintShown"),
        json!({ "lightweightHintShown": true })
    );
}

// ---------------------------------------------------------------------------
// R7-10：菜单结构（给定状态 → 文案 / 是否可点）
// ---------------------------------------------------------------------------

fn menu_state(
    checkin: super::CheckinMenuItem,
    busy: super::TrayBusy,
    update: super::UpdateMenuItem,
) -> super::TrayMenuState {
    super::TrayMenuState {
        checkin,
        update,
        lightweight: false,
        companion_enabled: true,
        busy,
    }
}

fn idle_update() -> super::UpdateMenuItem {
    super::UpdateMenuItem {
        action: super::UpdateMenuAction::Check,
        label: "检查更新".to_string(),
        enabled: true,
    }
}

/// 把菜单结构拍平成便于断言的字符串序列（子项写成 `子菜单 > 子项`）。
fn flatten(rows: &[super::MenuRow]) -> Vec<String> {
    let mut out = Vec::new();
    for row in rows {
        match row {
            super::MenuRow::Separator => out.push("----".to_string()),
            super::MenuRow::Item(item) => out.push(format!(
                "[{}] {} (enabled={}, checked={:?})",
                item.id, item.label, item.enabled, item.checked
            )),
            super::MenuRow::Submenu {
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

/// 未签到：签到项带剩余数量并可点；结构符合清单目标（含「更多」子菜单与底部版本号）。
#[test]
fn tray_menu_structure_when_pending() {
    let state = menu_state(
        super::CheckinMenuItem {
            checked: 2,
            total: 4,
            accounts: 4,
            latest_clock: Some("09:12".to_string()),
            busy: false,
        },
        super::TrayBusy::None,
        idle_update(),
    );
    let rows = super::tray_menu_rows(&state);
    let version = format!("v{}", wb_shift_core::modules::update::APP_VERSION);
    assert_eq!(
        flatten(&rows),
        vec![
            "[open-main-window] 打开主界面 (enabled=true, checked=None)".to_string(),
            "[checkin-all] 一键签到（剩 2 个） (enabled=true, checked=None)".to_string(),
            "[check-update] 检查更新 (enabled=true, checked=None)".to_string(),
            "----".to_string(),
            "▸ 会话悬浮窗 (enabled=true)".to_string(),
            "  [companion-toggle] 显示 / 隐藏悬浮窗 (enabled=true)".to_string(),
            "  [companion-settings] 悬浮窗设置 (enabled=true)".to_string(),
            "[lightweight-mode] 轻量模式（释放主界面内存） (enabled=true, checked=Some(false))"
                .to_string(),
            "----".to_string(),
            "▸ 更多 (enabled=true)".to_string(),
            "  [more-data-dir] 打开数据目录 (enabled=true)".to_string(),
            "  [more-logs] 打开日志 (enabled=true)".to_string(),
            "  [more-diagnostics] 复制诊断信息 (enabled=true)".to_string(),
            "  [open-github] 打开 GitHub (enabled=true)".to_string(),
            "----".to_string(),
            "[quit-app] 退出应用 (enabled=true, checked=None)".to_string(),
            format!("[tray-version] {version} (enabled=false, checked=None)"),
        ]
    );
}

/// 已签到：文案带「x/y · 时间」且不可点（纯信息项）。
#[test]
fn tray_menu_structure_when_all_checked_in() {
    let state = menu_state(
        super::CheckinMenuItem {
            checked: 4,
            total: 4,
            accounts: 4,
            latest_clock: Some("09:12".to_string()),
            busy: false,
        },
        super::TrayBusy::None,
        idle_update(),
    );
    let rows = super::tray_menu_rows(&state);
    let checkin = rows
        .iter()
        .find_map(|row| match row {
            super::MenuRow::Item(item) if item.id == "checkin-all" => Some(item.clone()),
            _ => None,
        })
        .expect("菜单里必须有签到项");
    assert_eq!(checkin.label, "今日已签到 4/4 · 09:12");
    assert!(!checkin.enabled, "已签到不应再可点");
}

/// 签到忙：文案「正在签到…」且禁用，避免重复触发。
#[test]
fn tray_menu_structure_when_checkin_busy() {
    let state = menu_state(
        super::CheckinMenuItem {
            checked: 1,
            total: 4,
            accounts: 4,
            latest_clock: Some("09:12".to_string()),
            busy: true,
        },
        super::TrayBusy::Checkin,
        idle_update(),
    );
    let (label, enabled) = super::checkin_item_spec(&state.checkin);
    assert_eq!(label, "正在签到…");
    assert!(!enabled);
    let (quit_label, quit_enabled) = super::quit_item_spec(state.busy);
    assert_eq!(quit_label, "退出应用（正在签到，请稍候）");
    assert!(!quit_enabled, "签到中退出会打断流程");
}

/// 切换中：退出项禁用并给出原因，其它项保持可用。
#[test]
fn tray_menu_structure_when_switching_blocks_quit() {
    let state = menu_state(
        super::CheckinMenuItem {
            checked: 0,
            total: 2,
            accounts: 2,
            latest_clock: None,
            busy: false,
        },
        super::TrayBusy::Switch,
        idle_update(),
    );
    let rows = super::tray_menu_rows(&state);
    let quit = rows
        .iter()
        .find_map(|row| match row {
            super::MenuRow::Item(item) if item.id == "quit-app" => Some(item.clone()),
            _ => None,
        })
        .expect("菜单里必须有退出项");
    assert_eq!(quit.label, "退出应用（正在切换账号，请稍候）");
    assert!(!quit.enabled);

    // 同一状态下签到项不受影响。
    let checkin = rows
        .iter()
        .find_map(|row| match row {
            super::MenuRow::Item(item) if item.id == "checkin-all" => Some(item.clone()),
            _ => None,
        })
        .expect("菜单里必须有签到项");
    assert_eq!(checkin.label, "一键签到（剩 2 个）");
    assert!(checkin.enabled);
}

/// 没有应签账号（账号库为空 / 全是国际版）：保留「一键签到」入口。
#[test]
fn checkin_item_spec_without_accounts_keeps_entry() {
    let item = super::CheckinMenuItem {
        checked: 0,
        total: 0,
        accounts: 0,
        latest_clock: None,
        busy: false,
    };
    assert_eq!(
        super::checkin_item_spec(&item),
        ("一键签到".to_string(), true)
    );
}

/// 有账号但今天没有应签账号（只有国际版 / 全部关闭自动签到）：纯信息项。
#[test]
fn checkin_item_spec_when_no_account_needs_checkin() {
    let item = super::CheckinMenuItem {
        checked: 0,
        total: 0,
        accounts: 2,
        latest_clock: None,
        busy: false,
    };
    assert_eq!(
        super::checkin_item_spec(&item),
        ("今日无需签到".to_string(), false)
    );
}

/// 已签到但没有时间戳（历史日志缺 ts）时不显示半截时间。
#[test]
fn checkin_item_spec_omits_clock_when_unknown() {
    let item = super::CheckinMenuItem {
        checked: 3,
        total: 3,
        accounts: 3,
        latest_clock: None,
        busy: false,
    };
    assert_eq!(
        super::checkin_item_spec(&item),
        ("今日已签到 3/3".to_string(), false)
    );
}

/// 时刻截取：只接受 `YYYY-MM-DD HH:MM:SS ...` 形态，其余一律 `None`。
#[test]
fn clock_hh_mm_accepts_only_full_timestamps() {
    use super::{clock_hh_mm, format_clock};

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
        super::version_label(),
        format!("v{}", wb_shift_core::modules::update::APP_VERSION)
    );
}

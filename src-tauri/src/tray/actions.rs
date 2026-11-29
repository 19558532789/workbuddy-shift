//! 托盘点击 / 轻量模式 / 签到 / 排障入口与更新动作。

use super::*;

/// 切换进度的最长静默间隔（ms）：超过这个时间没有任何 `switch-progress` 事件，
/// 就认为这次切换已经结束或已异常中断，把「退出应用」解禁。
///
/// 切换的几个长阶段（关进程、复制会话）会安静几十秒，因此不能取得太短；
/// 取 20 秒既能覆盖阶段间隙，又不会在一次失败切换后把退出项锁住太久。
const SWITCH_BUSY_LEASE_MS: i64 = 20_000;

/// 轻量模式成功后的 tooltip（含实测释放量，见清单 R7-09）。
pub(crate) const LIGHTWEIGHT_TOOLTIP: &str = "轻量模式：已释放主界面（约 548 MB）";

/// 首次开启轻量模式的一次性说明（只弹一次）。
const LIGHTWEIGHT_HINT_TITLE: &str = "轻量模式已开启";
/// 一次性说明正文。
const LIGHTWEIGHT_HINT_BODY: &str =
    "主界面已从内存释放（约 548 MB）。托盘「打开主界面」可随时恢复，恢复后不影响任何数据。";
/// 一次性标记在 `tray-hints.json` 里的键。
const LIGHTWEIGHT_HINT_KEY: &str = "lightweightHintShown";

/// 轻量模式切换失败的通知标题。
pub(crate) const LIGHTWEIGHT_FAILED_TITLE: &str = "轻量模式切换失败";
/// 主界面重建失败的通知标题。
pub(crate) const REBUILD_FAILED_TITLE: &str = "主界面重建失败";
/// 主界面重建失败的通知正文（重试一次后仍失败才会出现）。
pub(crate) const REBUILD_FAILED_BODY: &str = "主界面重建失败，请退出应用后重开";

/// 主窗口重建的尝试次数：第一次失败后立即重试一次（WebView2 首次创建偶发失败）。
const REBUILD_ATTEMPTS: usize = 2;

// ---------------------------------------------------------------------------
// 轻量模式
// ---------------------------------------------------------------------------

/// 轻量模式的状态推导结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LightweightState {
    /// 事实：主界面是否已释放（`get_webview_window("main").is_none()`）。
    pub(crate) active: bool,
    /// 缓存是否已经与事实脱节（脱节时调用方必须回写缓存）。
    pub(crate) cache_stale: bool,
}

/// 轻量模式状态推导（**纯函数**）：窗口是否存在 × 缓存标志四象限。
///
/// R7-09 的判定口径：`active` 只看事实（窗口不在 = 已释放），
/// `cache_stale` 用于发现「缓存说的和事实不一致」——此时勾选必须跟着事实走，
/// 缓存被覆盖，而不是反过来。
pub(crate) fn lightweight_state(window_exists: bool, cached: bool) -> LightweightState {
    let active = !window_exists;
    LightweightState {
        active,
        cache_stale: active != cached,
    }
}

/// 事实来源：主窗口的 WebView 是否已经不存在。
pub(crate) fn lightweight_fact<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.get_webview_window(MAIN_WINDOW_LABEL).is_none()
}

/// 轻量模式失败时的用户文案（固定前缀 + 原始错误）。
pub(crate) fn lightweight_failure_message(detail: &str) -> String {
    format!("{LIGHTWEIGHT_FAILED_TITLE}：{detail}")
}

pub(crate) fn toggle_lightweight<R: Runtime>(app: &AppHandle<R>) {
    // 判定走事实来源，缓存只作展示；窗口被别处销毁（含上一次失败的 destroy，
    // 或用户点过 ✕）时也能得到正确方向。
    if lightweight_fact(app) {
        exit_lightweight(app);
    } else {
        enter_lightweight(app);
    }
}

/// 释放主界面：`destroy()` 掉 main 窗口，失败则回退 `hide()` 并如实报告。
pub(crate) fn enter_lightweight<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        if let Err(error) = window.destroy() {
            // 不再静默：至少把界面从屏幕上收走（hide 不会释放 WebView2），
            // 再把真实原因写进 error.log 并弹通知。
            let _ = window.hide();
            lightweight_failed(app, &error.to_string());
            return;
        }
    }
    apply_dock_visible(app, false);
    emit_main_window_visible(app, false);
    sync_lightweight_state(app);
    show_lightweight_tooltip(app);
    hint_lightweight_once(app);
}

/// 恢复主界面：按配置重建（失败重试一次），再 show / unminimize / focus。
pub(crate) fn exit_lightweight<R: Runtime>(app: &AppHandle<R>) {
    // Regular / dock 先恢复：否则 from_config 建出来的窗口可能落在 Accessory 态。
    apply_dock_visible(app, true);
    if app.get_webview_window(MAIN_WINDOW_LABEL).is_none() {
        if let Err(detail) = rebuild_main_window(app) {
            error_log::record("tray", REBUILD_FAILED_TITLE, &detail);
            notify_user(app, REBUILD_FAILED_TITLE, REBUILD_FAILED_BODY);
            // 窗口没建起来：把任务栏 / Dock 入口退回托盘形态，避免留一个点不开的空项。
            apply_dock_visible(app, false);
            sync_lightweight_state(app);
            refresh_tray_menu(app);
            return;
        }
    }
    // 窗口已存在：Windows 的 skip_taskbar 在重建前是空操作，这里再恢复一次。
    apply_dock_visible(app, true);
    if let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    emit_main_window_visible(app, true);
    sync_lightweight_state(app);
    refresh_tray_menu(app);
}

/// 按 `tauri.conf.json` 里的 `main` 配置重建主窗口；失败重试一次。
fn rebuild_main_window<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == MAIN_WINDOW_LABEL)
        .cloned()
        .ok_or_else(|| "配置里没有 label = main 的窗口定义".to_string())?;
    let mut last_error = String::new();
    for _ in 0..REBUILD_ATTEMPTS {
        match WebviewWindowBuilder::from_config(app, &config).and_then(|builder| builder.build()) {
            Ok(_) => return Ok(()),
            Err(error) => last_error = error.to_string(),
        }
    }
    Err(last_error)
}

/// 轻量模式切换失败：日志 + 通知 + 勾选回到事实。
fn lightweight_failed<R: Runtime>(app: &AppHandle<R>, detail: &str) {
    let message = lightweight_failure_message(detail);
    error_log::record("tray", LIGHTWEIGHT_FAILED_TITLE, detail);
    notify_user(app, LIGHTWEIGHT_FAILED_TITLE, &message);
    sync_lightweight_state(app);
    refresh_tray_menu(app);
}

/// 成功进入轻量模式后的 tooltip：8 秒后由 `restore_tooltip_after` 复位。
fn show_lightweight_tooltip<R: Runtime>(app: &AppHandle<R>) {
    let generation = bump_tooltip_generation();
    set_tray_tooltip(app, LIGHTWEIGHT_TOOLTIP);
    restore_tooltip_after(app.clone(), generation);
}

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
fn hint_lightweight_once<R: Runtime>(app: &AppHandle<R>) {
    let path = tray_hints_path();
    if hint_shown(&path, LIGHTWEIGHT_HINT_KEY) {
        return;
    }
    notify_user(app, LIGHTWEIGHT_HINT_TITLE, LIGHTWEIGHT_HINT_BODY);
    mark_hint_shown(&path, LIGHTWEIGHT_HINT_KEY);
}

// ---------------------------------------------------------------------------
// 忙态（「退出应用」保护）
// ---------------------------------------------------------------------------

/// 切换是否仍在进行（`switch-progress` 租约未过期）。
pub(crate) fn switch_busy() -> bool {
    let until = SWITCH_BUSY_UNTIL_MS.load(Ordering::Acquire);
    until > 0 && crate::modules::config::now_ms() < until
}

/// 当前忙态：切换 > 签到 > 更新下载（同一时刻只可能有一项真正在跑）。
pub(crate) fn current_busy() -> TrayBusy {
    if switch_busy() {
        return TrayBusy::Switch;
    }
    if CHECKIN_BUSY.load(Ordering::Acquire) {
        return TrayBusy::Checkin;
    }
    if matches!(
        crate::update_service::snapshot().phase,
        UpdatePhase::Downloading
    ) {
        return TrayBusy::Update;
    }
    TrayBusy::None
}

/// 记录一次切换进度：续租「切换进行中」，并在租约到期后解禁退出项。
///
/// 切换没有「结束」事件（`commands/switch.rs` 只推进度），因此用**租约**建模：
/// 每条进度把截止时间推到 20 秒后；到期仍无新进度就重新计算菜单。
/// 每条进度都会登记一个带代际的清理任务，被后续进度顶掉的任务直接返回，
/// 不会提前解禁。
pub(crate) fn mark_switch_busy<R: Runtime>(app: &AppHandle<R>) {
    let generation = SWITCH_BUSY_GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    let was_busy = switch_busy();
    SWITCH_BUSY_UNTIL_MS.store(
        crate::modules::config::now_ms() + SWITCH_BUSY_LEASE_MS,
        Ordering::Release,
    );
    if !was_busy {
        refresh_tray_menu(app);
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(SWITCH_BUSY_LEASE_MS as u64)).await;
        if SWITCH_BUSY_GENERATION.load(Ordering::Acquire) != generation {
            return;
        }
        SWITCH_BUSY_UNTIL_MS.store(0, Ordering::Release);
        refresh_tray_menu(&app);
    });
}

/// 订阅宿主的 `switch-progress` 事件（`commands/switch.rs` 已在推，托盘只读）。
pub(crate) fn watch_switch_progress<R: Runtime>(app: &AppHandle<R>) {
    let handle = app.clone();
    let _ = app.listen("switch-progress", move |_event| {
        mark_switch_busy(&handle);
    });
}

// ---------------------------------------------------------------------------
// 退出
// ---------------------------------------------------------------------------

/// 退出应用；忙态下不退出（菜单项已禁用，这里再兜一层并说明原因）。
pub(crate) fn quit_app<R: Runtime>(app: &AppHandle<R>) {
    if let Some(reason) = current_busy().reason() {
        // 兜底：菜单项本该是灰的，走到这里说明状态刚刚变化，顺手把菜单同步一次。
        refresh_tray_menu(app);
        let generation = bump_tooltip_generation();
        set_tray_tooltip(app, &format!("{reason}，暂不能退出"));
        restore_tooltip_after(app.clone(), generation);
        return;
    }
    app.exit(0);
}

// ---------------------------------------------------------------------------
// 排障入口（更多 ▸）
// ---------------------------------------------------------------------------

/// 「更多 ▸ 打开数据目录」：定位 `~/.workbuddy-shift`。
pub(crate) fn open_data_dir<R: Runtime>(app: &AppHandle<R>) {
    reveal_path(app, &crate::modules::config::store_dir());
}

/// 「更多 ▸ 打开日志」：定位 `~/.workbuddy-shift/error.log`（未生成时定位目录）。
pub(crate) fn open_logs<R: Runtime>(app: &AppHandle<R>) {
    reveal_path(app, &error_log::error_log_path());
}

/// 复用 core 的 `storage::reveal`（`scope=storage`，白名单内定位）。
fn reveal_path<R: Runtime>(app: &AppHandle<R>, target: &Path) {
    let roots = storage::StorageRoots::resolve();
    let mode = if target.is_file() { "select" } else { "open" };
    if let Err(detail) = storage::reveal(
        &roots,
        &target.to_string_lossy(),
        mode,
        Some(storage::SCOPE_STORAGE),
    ) {
        error_log::record("tray", "打开目录失败", &detail);
        notify_user(app, "打开失败", &detail);
    }
}

/// 「更多 ▸ 复制诊断信息」：复用既有诊断入口 `get_diagnostics_report` 生成脱敏报告，
/// 再写进系统剪贴板。
///
/// 报告生成可能耗时（客户探测有 800ms 超时），必须在后台任务里跑，不能卡住菜单线程。
pub(crate) fn copy_diagnostics<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let report = crate::commands::get_diagnostics_report(None, None).await;
        let text = report
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        match copy_to_clipboard(&text) {
            Ok(()) => {
                let generation = bump_tooltip_generation();
                set_tray_tooltip(&app, "诊断信息已复制到剪贴板");
                restore_tooltip_after(app.clone(), generation);
            }
            Err(detail) => {
                error_log::record("tray", "复制诊断信息失败", &detail);
                notify_user(&app, "复制诊断信息失败", &detail);
            }
        }
    });
}

pub(crate) fn open_github<R: Runtime>(app: &AppHandle<R>) {
    let url = format!(
        "https://github.com/{}/{}",
        update::GITHUB_OWNER,
        update::GITHUB_REPO
    );
    let _ = app.opener().open_url(url, None::<&str>);
}

// ---------------------------------------------------------------------------
// 签到 / 更新
// ---------------------------------------------------------------------------

pub(crate) struct CheckinBusyGuard<R: Runtime> {
    pub(crate) app: AppHandle<R>,
}

impl<R: Runtime> Drop for CheckinBusyGuard<R> {
    fn drop(&mut self) {
        CHECKIN_BUSY.store(false, Ordering::Release);
        // 原地改文案，不重建整张菜单：签到结束时用户很可能正开着菜单。
        sync_checkin_items(&self.app);
    }
}

pub(crate) fn start_checkin_all<R: Runtime>(app: &AppHandle<R>) {
    if crate::is_screenshot_demo() {
        set_tray_tooltip(app, "README 截图演示模式");
        return;
    }
    if CHECKIN_BUSY
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    bump_tooltip_generation();
    sync_checkin_items(app);
    set_tray_tooltip(app, "正在签到…");

    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _busy = CheckinBusyGuard { app: app.clone() };
        // 托盘「一键签到」保持立即语义，不遵守签到时间段（respect_window=false）。
        let payload = checkin::run_checkin_all(None, false).await;
        let text = format_checkin_tooltip(&payload);
        if checkin_succeeded(&payload) {
            notify_checkin(&app, &text);
        } else {
            let generation = bump_tooltip_generation();
            set_tray_tooltip(&app, &text);
            restore_tooltip_after(app, generation);
        }
    });
}

/// 托盘「检查更新」：用户主动触发，force=true 绕过 core 的 6 小时缓存。
///
/// 菜单回调和「一键签到」同在主线程，异步检查必须 spawn（见 `start_checkin_all`）。
pub(crate) fn start_update_check<R: Runtime>(app: &AppHandle<R>) {
    if crate::is_screenshot_demo() {
        set_tray_tooltip(app, "README 截图演示模式");
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = crate::update_service::check(&app, None, true).await;
    });
}

/// 托盘「升级到 vX.Y.Z」/「更新失败，点击重试」：启动后台下载。
///
/// 互斥与演示模式短路都在更新服务内（下载是长任务，托盘不持有它的生命周期）。
pub(crate) fn start_update_download<R: Runtime>(app: &AppHandle<R>) {
    if crate::is_screenshot_demo() {
        set_tray_tooltip(app, "README 截图演示模式");
        return;
    }
    let _ = crate::update_service::start_download(app, None);
}

/// 托盘「重启以完成升级」：安装已下载的包并重启。
///
/// 安装会解压整包 / 替换应用（macOS 未授权时弹系统授权框），必须离开主线程执行。
pub(crate) fn start_update_restart<R: Runtime>(app: &AppHandle<R>) {
    if crate::is_screenshot_demo() {
        set_tray_tooltip(app, "README 截图演示模式");
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = crate::update_service::restart(&app).await;
    });
}

pub(crate) fn notify_checkin<R: Runtime>(app: &AppHandle<R>, body: &str) {
    notify_user(app, "WorkBuddy Shift", body);
}

/// 投递一条系统通知（标题 + 正文）。
pub(crate) fn notify_user<R: Runtime>(app: &AppHandle<R>, title: &str, body: &str) {
    let _ = app.notification().builder().title(title).body(body).show();
}

/// 是否应弹签到完成通知。
///
/// `inactive`（该档位未开放签到活动，如国际版）不是失败：它既不算成功也不重试，
/// 因此不阻断通知；`error` 仍然算失败。
pub(crate) fn checkin_succeeded(value: &Value) -> bool {
    let Some(accounts) = value.get("accounts").and_then(Value::as_array) else {
        return false;
    };
    !accounts.is_empty()
        && accounts.iter().all(|account| {
            matches!(
                account.get("result").and_then(Value::as_str),
                Some("success" | "already" | "inactive")
            )
        })
}

pub(crate) fn restore_tooltip_after<R: Runtime>(app: AppHandle<R>, generation: u64) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(CHECKIN_TOOLTIP_RESTORE_SECS)).await;
        if TOOLTIP_GENERATION.load(Ordering::Acquire) == generation {
            set_tray_tooltip(&app, DEFAULT_TOOLTIP);
        }
    });
}

pub(crate) fn bump_tooltip_generation() -> u64 {
    TOOLTIP_GENERATION.fetch_add(1, Ordering::AcqRel) + 1
}

pub(crate) fn set_tray_tooltip<R: Runtime>(app: &AppHandle<R>, text: &str) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(text));
    }
}

/// 更新服务写入 tooltip（下载进度）。
///
/// 先 bump generation：任何迟到的签到 tooltip 恢复计时器都会因代际不符而放弃，
/// 不会把下载进度覆盖回默认文案。
pub(crate) fn set_update_tooltip<R: Runtime>(app: &AppHandle<R>, text: &str) {
    bump_tooltip_generation();
    set_tray_tooltip(app, text);
}

/// 更新流程结束（完成 / 失败）后复位 tooltip。
pub(crate) fn reset_tray_tooltip<R: Runtime>(app: &AppHandle<R>) {
    bump_tooltip_generation();
    set_tray_tooltip(app, DEFAULT_TOOLTIP);
}

pub(crate) fn format_checkin_tooltip(value: &Value) -> String {
    if value.get("status").and_then(Value::as_str) == Some("skipped")
        && value.get("reason").and_then(Value::as_str) == Some("already_running")
    {
        return "签到任务正在进行，请稍后再试".to_string();
    }
    let Some(accounts) = value.get("accounts").and_then(Value::as_array) else {
        return "没有可签到的账号".to_string();
    };
    if accounts.is_empty() {
        return "没有可签到的账号".to_string();
    }

    let mut ok = 0;
    let mut already = 0;
    let mut err = 0;
    let mut inactive = 0;
    for account in accounts {
        match account.get("result").and_then(Value::as_str) {
            Some("success") => ok += 1,
            Some("already") => already += 1,
            Some("error") => err += 1,
            Some("inactive") => inactive += 1,
            _ => {}
        }
    }
    let mut text = format!("签到完成：成功 {ok}，已签 {already}，失败 {err}");
    // 国际版无签到活动：单列「未开放」，避免被误读成失败或漏报。
    if inactive > 0 {
        text.push_str(&format!("，未开放 {inactive}"));
    }
    text
}

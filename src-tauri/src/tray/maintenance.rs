//! 「更多 ▸」排障入口：数据目录 / 日志 / 诊断信息 / GitHub。
//!
//! 全部复用既有能力：定位走 core 的 `storage::reveal`（`scope=storage`），
//! 诊断正文走既有命令 `get_diagnostics_report`，不新造命令、不新开 capability。

use super::*;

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

//! 存储管理：扫描 / 会话资产包 / 清理 / 回收站 / 定位 / 重校验。
//!
//! 只做参数解析与错误字符串化；业务规则（白名单、回收站、备份、行快照）在
//! `wb_shift_core::modules::storage`。破坏性接口默认 `dryRun: true`。

use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use wb_shift_core::modules::storage::{self, CleanContext, StorageRoots};
use wb_shift_core::modules::variant::WbVariant;

// ---------------------------------------------------------------------------
// 清理进行中的进程内计数（托盘「退出应用」据此禁用）
//
// 清理是「移动文件 + 写库」的多步写操作，中途退出会留下半完成的库与回收站。
// core 侧没有可观测的运行标志（`storage::clean` 是同步纯函数），宿主这里用
// `AtomicUsize` + RAII 计数：count > 0 即「有清理请求在飞」。
// 计数而非常量布尔：并发请求（理论上 UI 已互斥，但 HTTP 侧不保证）不会互相
// 提前清零。dryRun 也计入——它同样要读库、且用户点退出时无法区分在跑哪一种。
// ---------------------------------------------------------------------------

static CLEAN_IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

/// 清理请求的在飞守卫：构造即 +1，Drop 即 -1。
///
/// 挂在命令的 async fn 里（跨 `spawn_blocking` 的 await 存活），
/// 因此请求被取消 / 任务 panic 时也会随 future 一起释放。
///
/// 进出各刷新一次托盘菜单：原生菜单只在重建时读取忙态，不刷新的话
/// 「退出应用」永远不会在清理期间变灰（也不会在结束后恢复）。
pub(crate) struct CleanBusyGuard {
    app: tauri::AppHandle,
}

impl CleanBusyGuard {
    /// 登记一次在飞清理，并让托盘立刻反映「清理中」。
    pub(crate) fn enter(app: tauri::AppHandle) -> Self {
        CLEAN_IN_FLIGHT.fetch_add(1, Ordering::AcqRel);
        #[cfg(desktop)]
        crate::tray::refresh_tray_menu(&app);
        Self { app }
    }
}

impl Drop for CleanBusyGuard {
    fn drop(&mut self) {
        CLEAN_IN_FLIGHT.fetch_sub(1, Ordering::AcqRel);
        #[cfg(desktop)]
        crate::tray::refresh_tray_menu(&self.app);
    }
}

/// 是否有清理请求在飞（托盘菜单的唯一事实来源）。
pub(crate) fn clean_in_flight() -> bool {
    CLEAN_IN_FLIGHT.load(Ordering::Acquire) > 0
}

/// GET /api/storage/scan —— 总览与分类明细（60 秒快照）。
///
/// `refresh = true` 是「重新扫描」：作废服务端快照与受保护项体积缓存后重算。
#[tauri::command]
pub async fn storage_scan(variant: Option<String>, refresh: Option<bool>) -> Result<Value, String> {
    let variant = WbVariant::parse(variant.as_deref());
    let refresh = refresh.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let roots = StorageRoots::resolve();
        storage::scan_with(&roots, variant, refresh)
    })
    .await
    .map_err(|error| error.to_string())
}

/// POST /api/storage/sessions —— 全部会话资产包（含逐子项）。
#[tauri::command]
pub async fn storage_sessions(variant: Option<String>) -> Result<Value, String> {
    let variant = WbVariant::parse(variant.as_deref());
    tauri::async_runtime::spawn_blocking(move || {
        let roots = StorageRoots::resolve();
        storage::sessions_payload(&roots, variant, &variant.data_root())
    })
    .await
    .map_err(|error| error.to_string())
}

/// POST /api/storage/clean —— 清理（`dryRun` 缺省 true）。
#[tauri::command(rename_all = "camelCase")]
pub async fn storage_clean(
    app: tauri::AppHandle,
    variant: Option<String>,
    dry_run: Option<bool>,
    targets: Value,
) -> Result<Value, String> {
    let variant = WbVariant::parse(variant.as_deref());
    let dry_run = dry_run.unwrap_or(true);
    // 覆盖整个写请求（含 dryRun）：托盘「退出应用」在清理期间禁用并给出原因。
    let _busy = CleanBusyGuard::enter(app);
    tauri::async_runtime::spawn_blocking(move || {
        let ctx = CleanContext::for_variant(StorageRoots::resolve(), variant);
        storage::clean(&ctx, dry_run, &targets)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// GET /api/storage/trash —— 回收站条目（60 秒快照内回收站目录只走盘一次）。
#[tauri::command]
pub async fn storage_trash(variant: Option<String>) -> Result<Value, String> {
    let variant = WbVariant::parse(variant.as_deref());
    tauri::async_runtime::spawn_blocking(move || {
        storage::trash_payload(&StorageRoots::resolve(), variant, &variant.data_root())
    })
    .await
    .map_err(|error| error.to_string())
}

/// POST /api/storage/trash/restore —— 恢复一个回收站条目（文件 + DB 行）。
#[tauri::command]
pub async fn storage_trash_restore(id: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        storage::restore_entry(&StorageRoots::resolve(), &id)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// POST /api/storage/trash/purge —— 彻底删除（`id` 为空表示清空）。
#[tauri::command]
pub async fn storage_trash_purge(id: Option<String>) -> Result<Value, String> {
    let id = id.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        let id = (!id.trim().is_empty()).then_some(id.as_str());
        storage::purge(&StorageRoots::resolve(), id)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// POST /api/storage/reveal —— 在系统文件管理器中定位。
///
/// `scope` 是**新增的可选参数**（第三轮第 5 条方案 A）：`storage`（缺省，白名单内定位）
/// 或 `cwd`（只读打开任意绝对目录，用于会话「工作目录」）。命令名与旧参数不变，
/// 旧调用不传 `scope` 时行为与改造前完全一致。
#[tauri::command]
pub async fn storage_reveal(
    path: String,
    mode: Option<String>,
    scope: Option<String>,
) -> Result<Value, String> {
    let mode = mode.unwrap_or_else(|| "select".to_string());
    tauri::async_runtime::spawn_blocking(move || {
        storage::reveal(&StorageRoots::resolve(), &path, &mode, scope.as_deref())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// POST /api/storage/revalidate —— 外部删除后重校验（只接受 `kind:id`）。
#[tauri::command(rename_all = "camelCase")]
pub async fn storage_revalidate(variant: Option<String>, targets: Value) -> Result<Value, String> {
    let variant = WbVariant::parse(variant.as_deref());
    tauri::async_runtime::spawn_blocking(move || {
        let roots = StorageRoots::resolve();
        storage::revalidate(&roots, variant, &variant.data_root(), &targets)
    })
    .await
    .map_err(|error| error.to_string())?
}

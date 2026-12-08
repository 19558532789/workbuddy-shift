//! 后台保活状态（Q15）：`get_keepalive_state` 的 Tauri 侧薄包装。
//!
//! # 为什么单独一个文件
//!
//! `stats.rs` 已经 700+ 行（积分 / Token / 刷新 / 更新），而这里的语义与它们没有交集：
//! 它是一个**只读观察口**，没有参数、没有副作用、没有错误分支，唯一的要求是「别久留、
//! 别写盘」。塞进 stats.rs 只会让「这个命令为什么不能顺手跑一轮」这个约束更难被发现。
//!
//! # 契约
//!
//! 命令名 `get_keepalive_state` = 前端 `ROUTES` 的 key = `GET /api/keepalive/state`；
//! 返回形状由 core 的 `refresh::KeepaliveStateSnapshot` 唯一决定（serde camelCase），
//! HTTP 侧（`crates/wb-shift-server/src/api/handlers/keepalive.rs`）回的是**同一个结构**。
//!
//! # 只读
//!
//! 不触发轮次、不发网络请求、不写 `keepalive-state.json`：设置页会按 60 秒轮询。

use wb_shift_core::modules::{refresh, refresh_activity};

/// 后台保活状态（只读）：`{ lastCycle, retries, runningInThisProcess, scanIntervalMs }`。
///
/// `lastCycle = null` 是正常情况（老版本 / 从未跑过 / 状态文件被删），不是错误：
/// 前端显示「暂无轮次记录」，不得弹错。
#[tauri::command]
pub async fn get_keepalive_state() -> refresh::KeepaliveStateSnapshot {
    match tauri::async_runtime::spawn_blocking(refresh::get_keepalive_state).await {
        Ok(snapshot) => snapshot,
        // 阻塞任务仅在运行时关停 / 闭包 panic 时拿不到结果：兜底在当前线程再读一次，
        // 不引入 `unwrap`（宿主层有 crate 级 deny）。
        Err(_) => refresh::get_keepalive_state(),
    }
}

/// 总览页「最近一次手动 / 后台续期」（R14 T01，**只读**）。
///
/// 与 [`get_keepalive_state`] 的区别：那一支看「轮次」，这一支看「账号 × 触发方式」的
/// 最近一条审计。两者都只读 `store_dir`，不发请求、不写盘。
///
/// 命令名 `get_refresh_activity` = 前端 `ROUTES` 的 key = `GET /api/refresh-activity`。
#[tauri::command]
pub async fn get_refresh_activity() -> refresh_activity::RefreshActivitySnapshot {
    match tauri::async_runtime::spawn_blocking(refresh_activity::get_refresh_activity).await {
        Ok(snapshot) => snapshot,
        Err(_) => refresh_activity::get_refresh_activity(),
    }
}

#![cfg_attr(not(target_os = "windows"), allow(dead_code, unused_imports))]

use super::image_name_from_path_str;
use super::image_stem;
use super::is_crashpad_helper_name;
use super::is_self_image_name;
use super::run_cmd_timeout;
#[cfg(any(target_os = "windows", target_os = "macos"))]
use crate::modules::config;
use crate::modules::variant::WbVariant;
use std::path::{Path, PathBuf};
#[cfg(target_os = "windows")]
use std::time::{Duration, Instant};

/// 客户端安装位置的手动指定与解析链（issue #74 / T12）。
mod client_paths;
/// 环境自检（ISS-09）：探测路径可用性 / 数据目录可写性 / WebView2 子进程 / WMI 可用性。
mod env_check;
mod parsing;
/// 自动探测的失败负缓存（issue #73 / T14）：探测失败记 `failedAt`，60 秒内不重复探测。
/// 平台无关（纯函数 + 一份 JSON），因此不加 Windows cfg——单测在三平台都要能跑。
mod probe_cache;
mod processes;
mod registry;
mod self_guard;
/// 开始菜单 / 桌面 `.lnk` 探测（issue #74 / T11）：纯解析 + 有界目录遍历。
mod shortcuts;
/// Toolhelp32 进程枚举（issue #73 / T15）：不起子进程判运行、取完整路径。
mod toolhelp;

pub(crate) use parsing::parse_windows_display_icon;
// 仅各探测器的合成行解析单测使用；生产路径已改走 Toolhelp 快照。
#[cfg(test)]
pub(crate) use parsing::parse_windows_process_rows;
// 关进程前的自我保护（判定 + 拒绝文案 + 日志）：判定是纯函数与平台无关，
// 只有真正起 PowerShell / 问 Win32 的部分带 Windows cfg。
pub(crate) use self_guard::{
    host_name_stem, in_host_tree_message, in_target_tree_message, is_host_process_name,
    product_name, unknown_ancestors_message, SelfTreeRisk,
};
#[cfg(target_os = "windows")]
pub(crate) use self_guard::{
    inspect_self, record_in_job_degrade, record_refusal_in_host_tree,
    record_refusal_in_target_tree, record_refusal_unknown,
};
#[cfg(target_os = "windows")]
pub(crate) use toolhelp::process_command_line;
// 跨平台部分（映像名、行结构）在非 Windows 上也要参与单测；
// 真正调用系统能力的函数只在 Windows 编译，避免 Linux/macOS 出现 unresolved import。
#[cfg(target_os = "windows")]
pub(crate) use processes::{
    close_workbuddy_windows, existing_windows_drives, ps_output, snapshot_rows_for_images,
    wait_windows_pids_gone, windows_tasklist_image_rows, windows_workbuddy_running,
};
pub(crate) use processes::{windows_exe_names, WindowsProcessRow};
#[cfg(target_os = "windows")]
pub(crate) use registry::persist_workbuddy_exe;
#[cfg(target_os = "windows")]
pub use registry::{
    windows_cached_workbuddy_app_path, windows_default_app_path,
    windows_default_app_path_installed, windows_workbuddy_exe_path,
};
// 客户端安装位置（issue #74 / T12）：四个客户端的手动指定 + 解析链 + 立即生效写入。
// 两个宿主无条件调用，所以这里不按平台 cfg 收窄（非 Windows 上走各自的自动探测）。
pub use client_paths::{
    client_paths_overview, reset_client_path, set_client_path, MANUAL_STALE_MESSAGE,
    MANUAL_UNUSABLE_MESSAGE,
};
pub use registry::ClientPathSource;

pub use env_check::env_self_check;

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;

    use super::parsing::*;
    use super::processes::*;
    use super::registry::*;
    use super::self_guard::*;
    use super::shortcuts::*;
    include!("tests/parsing.rs");
    include!("tests/processes.rs");
    include!("tests/registry.rs");
    include!("tests/running.rs");
    include!("tests/self_guard.rs");
    include!("tests/shortcuts.rs");
}

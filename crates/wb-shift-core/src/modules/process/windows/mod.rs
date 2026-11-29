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

mod parsing;
mod processes;
mod registry;
mod self_guard;

pub(crate) use parsing::{parse_windows_display_icon, parse_windows_process_rows};
// 关进程前的自我保护（判定 + 拒绝文案 + 日志）：判定是纯函数与平台无关，
// 只有真正起 PowerShell / 问 Win32 的部分带 Windows cfg。
pub(crate) use self_guard::{
    in_target_tree_message, product_name, unknown_ancestors_message, SelfTreeRisk,
};
#[cfg(target_os = "windows")]
pub(crate) use self_guard::{
    inspect_self, record_in_job_degrade, record_refusal_in_target_tree, record_refusal_unknown,
};
// 跨平台部分（映像名、行结构）在非 Windows 上也要参与单测；
// 真正调用系统能力的函数只在 Windows 编译，避免 Linux/macOS 出现 unresolved import。
#[cfg(target_os = "windows")]
pub(crate) use processes::{
    close_workbuddy_windows, existing_windows_drives, ps_output, wait_windows_pids_gone,
    windows_tasklist_image_rows, windows_workbuddy_running,
};
pub(crate) use processes::{windows_exe_names, WindowsProcessRow};
#[cfg(target_os = "windows")]
pub(crate) use registry::persist_workbuddy_exe;
#[cfg(target_os = "windows")]
pub use registry::{windows_default_app_path, windows_workbuddy_exe_path};

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;

    use super::parsing::*;
    use super::processes::*;
    use super::registry::*;
    use super::self_guard::*;
    include!("tests/parsing.rs");
    include!("tests/processes.rs");
    include!("tests/registry.rs");
    include!("tests/running.rs");
    include!("tests/self_guard.rs");
}

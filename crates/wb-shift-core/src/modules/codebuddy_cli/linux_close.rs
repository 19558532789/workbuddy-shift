//! Linux CodeBuddy CLI 核实关闭编排与进程快照（仅 Linux 分支编译）。
//!
//! 判定纯逻辑在 [`super::linux_proc`]；本文件负责：祖先 / 宿主命中拒绝（零信号、零
//! 状态写入）、pid + starttime 复核后发 SIGTERM/SIGKILL、按实际终止数计数，以及
//! dry-run 用的进程核实快照。
//
// 这些函数只在 Linux 分支被调用；Windows/macOS 库构建里走不到，放行 dead_code。
#![cfg_attr(
    any(target_os = "macos", target_os = "windows"),
    allow(dead_code, unused_imports)
)]

use super::linux_proc::{
    classify_cli, plan_cli, refusal_message, CliCtx, CliVerdict, REFUSAL_PREFIX,
};
use super::switch::CloseOutcome;
use crate::modules::process::{self, ProcRow, TargetRef};
use serde_json::Value;
use std::time::{Duration, Instant};

/// Linux 核实关闭编排：预检身份 → 祖先 / 宿主命中则拒绝（零信号）→ 逐个复核后
/// SIGTERM → 超时按 pid + starttime 复核后 SIGKILL → 按实际终止数计数。
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(super) fn close_cli() -> CloseOutcome {
    let Some(ancestors) = process::proc_ancestor_pids() else {
        return CloseOutcome::Refused(refusal_message(None, None));
    };
    let ctx = CliCtx {
        self_pid: std::process::id(),
        ancestors,
    };
    let rows = match process::collect_proc_rows(ctx.self_pid) {
        Ok(rows) => rows,
        Err(error) => {
            eprintln!("[codebuddy-cli] 进程枚举失败：{error}");
            return CloseOutcome::Refused(format!("{REFUSAL_PREFIX}进程枚举失败：{error}"));
        }
    };
    let plan = plan_cli(&rows, &ctx);
    if let Some(pid) = plan.ancestor_hit {
        return CloseOutcome::Refused(refusal_message(Some(pid), None));
    }
    if let Some(host) = plan.host_hit.clone() {
        return CloseOutcome::Refused(refusal_message(None, Some(host)));
    }
    if plan.targets.is_empty() {
        return CloseOutcome::None;
    }

    let total = plan.targets.len();
    let leftover = terminate(&plan.targets, &ctx);
    let closed = total.saturating_sub(leftover.len());
    if !leftover.is_empty() {
        let leftover_pids: Vec<u32> = leftover.iter().map(|target| target.pid).collect();
        let message = process::close_timeout_error_message("CodeBuddy CLI", &leftover_pids, &[]);
        crate::modules::error_log::record("backend", "关闭 CodeBuddy CLI 超时", &message);
        eprintln!("[codebuddy-cli] close timeout: {message}");
    }
    CloseOutcome::Closed(closed)
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn still_target(row: &ProcRow, target: &TargetRef, ctx: &CliCtx) -> bool {
    row.pid == target.pid
        && row.starttime == target.starttime
        && matches!(classify_cli(row, ctx), CliVerdict::Target { .. })
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn refresh_alive(tracked: &[TargetRef], ctx: &CliCtx) -> Vec<TargetRef> {
    let Ok(rows) = process::collect_proc_rows(std::process::id()) else {
        return tracked.to_vec();
    };
    tracked
        .iter()
        .filter(|target| rows.iter().any(|row| still_target(row, target, ctx)))
        .cloned()
        .collect()
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn signal(pid: u32, sig: &str) {
    let _ = process::run_cmd_timeout("kill", &[sig, &pid.to_string()], 10);
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn terminate(targets: &[TargetRef], ctx: &CliCtx) -> Vec<TargetRef> {
    // 发 SIGTERM 前逐个复核 pid + starttime；已退出 / 被复用的直接跳过。
    let mut live: Vec<TargetRef> = Vec::new();
    for target in targets {
        match process::recheck_row(target.pid) {
            Ok(Some(row)) if still_target(&row, target, ctx) => {
                signal(target.pid, "-15");
                live.push(target.clone());
            }
            _ => {}
        }
    }

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut alive = live;
    loop {
        alive = refresh_alive(&alive, ctx);
        if alive.is_empty() || Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }

    // 升级信号前再次复核：只杀复核通过的同一进程。
    for target in &alive {
        match process::recheck_row(target.pid) {
            Ok(Some(row)) if still_target(&row, target, ctx) => {
                signal(target.pid, "-9");
            }
            _ => {}
        }
    }

    let second_deadline = Instant::now() + Duration::from_secs(2);
    loop {
        alive = refresh_alive(&alive, ctx);
        if alive.is_empty() || Instant::now() >= second_deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    alive
}

/// 进程核实快照（dry-run 展示用）：与真实关闭走同一套核实逻辑。
///
/// 字段：`count` / `pids` / `processes`（pid + 脱敏身份名）/ `selfTree`
/// （`clear` = 不在祖先/宿主树；`refused` = 命中祖先或宿主；`unknown` = 探测失败）。
/// 不含完整路径与命令行原文。
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(super) fn snapshot() -> Value {
    let Some(ancestors) = process::proc_ancestor_pids() else {
        return serde_json::json!({
            "count": 0,
            "pids": Vec::<u32>::new(),
            "processes": Vec::<Value>::new(),
            "selfTree": "unknown",
            "note": "无法读取自身祖先链",
        });
    };
    let ctx = CliCtx {
        self_pid: std::process::id(),
        ancestors,
    };
    let rows = match process::collect_proc_rows(ctx.self_pid) {
        Ok(rows) => rows,
        Err(error) => {
            return serde_json::json!({
                "count": 0,
                "pids": Vec::<u32>::new(),
                "processes": Vec::<Value>::new(),
                "selfTree": "unknown",
                "note": format!("进程枚举失败：{error}"),
            });
        }
    };
    let plan = plan_cli(&rows, &ctx);
    let self_tree = if plan.ancestor_hit.is_some() || plan.host_hit.is_some() {
        "refused"
    } else {
        "clear"
    };
    let processes = plan
        .targets
        .iter()
        .map(|target| serde_json::json!({ "pid": target.pid, "identity": target.identity }))
        .collect::<Vec<_>>();
    serde_json::json!({
        "count": plan.targets.len(),
        "pids": plan.targets.iter().map(|target| target.pid).collect::<Vec<_>>(),
        "processes": processes,
        "selfTree": self_tree,
    })
}

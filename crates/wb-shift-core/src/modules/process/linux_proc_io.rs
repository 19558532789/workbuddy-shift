//! Linux `/proc` 适配层（仅 Linux 编译）：枚举进程、读 stat/exe/cmdline、发信号。
//!
//! 身份判定与关闭编排全部在 [`super::linux_proc`] 的纯逻辑里；本文件只负责把
//! `/proc` 快照灌进 [`super::linux_proc::ProcRow`]，并把信号闭包落到 `kill` 命令。
//! 单测不经过这里（Windows 上不编译）。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::modules::config;
use crate::modules::error_log;
use crate::modules::variant::WbVariant;

use super::linux_proc::{
    ancestors_from_rows, close_verified, plan, plan_is_live, IdentityCtx, ProcRow, ProcSource,
    SignalKind, TargetRef, MAX_ANCESTOR_DEPTH,
};

/// 解析 `/proc/<pid>/stat`：返回 `(pid, ppid, starttime)`。
///
/// comm 可能含空格与括号，因此从最后一个 `)` 之后再按空白切分；starttime 是
/// 1-indexed 的第 22 字段，去掉 comm/state 后为 remainder 的第 19 项（0-indexed）。
fn parse_stat(stat: &str) -> Option<(u32, u32, u64)> {
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    if close <= open {
        return None;
    }
    let pid: u32 = stat[..open].trim().parse().ok()?;
    let rest = stat[close + 1..].trim();
    let fields: Vec<&str> = rest.split_whitespace().collect();
    let ppid: u32 = fields.get(1)?.parse().ok()?;
    let starttime: u64 = fields.get(19)?.parse().ok()?;
    Some((pid, ppid, starttime))
}

/// 读 `/proc/<pid>/cmdline`：返回 `(argv[0], 完整 argv)`；读不到给空。
fn read_cmdline(pid: u32) -> (Option<String>, Vec<String>) {
    let Ok(bytes) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
        return (None, Vec::new());
    };
    let argv: Vec<String> = bytes
        .split(|byte| *byte == 0)
        .filter(|item| !item.is_empty())
        .map(|item| String::from_utf8_lossy(item).into_owned())
        .collect();
    let argv0 = argv.first().cloned();
    (argv0, argv)
}

/// 采集本进程祖先链（父 → 祖父 → …，不含自身）；探测失败返回 `None`。
///
/// 只负责从 `/proc/self` 起沿 ppid 读取各行的 `(pid, ppid)`；上溯、环检测、深度上限
/// 与终止条件都在纯函数 [`ancestors_from_rows`] 里，便于注入行表单测。
pub(crate) fn proc_ancestor_pids() -> Option<Vec<u32>> {
    let self_stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let (self_pid, self_ppid, _) = parse_stat(&self_stat)?;
    let mut rows = vec![(self_pid, self_ppid)];
    let mut cursor = self_pid;
    for _ in 0..MAX_ANCESTOR_DEPTH {
        let Some(ppid) = rows
            .iter()
            .find(|(p, _)| *p == cursor)
            .map(|(_, ppid)| *ppid)
        else {
            break;
        };
        if ppid == 0 || rows.iter().any(|(p, _)| *p == ppid) {
            break;
        }
        // 某层 stat 读不到：安全停止，不跳过这一层继续向上。
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{ppid}/stat")) else {
            break;
        };
        let Some((pid, next_ppid, _)) = parse_stat(&stat) else {
            break;
        };
        rows.push((pid, next_ppid));
        cursor = pid;
    }
    Some(ancestors_from_rows(self_pid, &rows))
}

/// 枚举 `/proc` 全部进程行。`read_dir` 失败是可读错误，不得当成「没有进程」。
///
/// 通用采集器：WorkBuddy 与 CodeBuddy CLI 两条关闭路径共用同一份 `/proc` 读取口径，
/// 身份判定各自在自己的纯决策模块里完成。
pub(crate) fn collect_proc_rows(self_pid: u32) -> Result<Vec<ProcRow>, String> {
    let entries = std::fs::read_dir("/proc").map_err(|e| format!("无法枚举 /proc：{e}"))?;
    let mut rows = Vec::new();
    for entry in entries.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        if pid == self_pid {
            continue;
        }
        let stat = match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(stat) => stat,
            // 进程刚退出 / 权限不足：读不到就不纳入本次计划，不据此判定「没有目标」。
            Err(_) => continue,
        };
        let Some((_, ppid, starttime)) = parse_stat(&stat) else {
            return Err(format!("无法解析 /proc/{pid}/stat"));
        };
        let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok();
        let (argv0, argv) = read_cmdline(pid);
        let comm = std::fs::read_to_string(format!("/proc/{pid}/comm"))
            .ok()
            .map(|value| value.trim().to_string());
        rows.push(ProcRow {
            pid,
            ppid,
            starttime,
            exe,
            argv0,
            argv,
            comm,
        });
    }
    Ok(rows)
}

/// 复核单个 pid 的当前行；进程已退出返回 `None`，stat 解析失败返回可读错误。
pub(crate) fn recheck_row(pid: u32) -> Result<Option<ProcRow>, String> {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return Ok(None);
    };
    let Some((_, ppid, starttime)) = parse_stat(&stat) else {
        return Err(format!("无法解析 /proc/{pid}/stat"));
    };
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok();
    let (argv0, argv) = read_cmdline(pid);
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm"))
        .ok()
        .map(|value| value.trim().to_string());
    Ok(Some(ProcRow {
        pid,
        ppid,
        starttime,
        exe,
        argv0,
        argv,
        comm,
    }))
}

/// 真实进程来源：每次都重新读 `/proc`，不缓存旧快照。
struct RealSource;

impl ProcSource for RealSource {
    fn snapshot(&self, ctx: &IdentityCtx) -> Result<Vec<ProcRow>, String> {
        collect_proc_rows(ctx.self_pid)
    }

    fn recheck(&self, pid: u32) -> Result<Option<ProcRow>, String> {
        recheck_row(pid)
    }
}

fn canonical_if_exists(path: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(path).ok().filter(|p| p.exists())
}

fn build_ctx(variant: WbVariant) -> Result<IdentityCtx, String> {
    let ancestors = proc_ancestor_pids().unwrap_or_default();
    let mut target_paths = Vec::new();
    if let Some(path) = canonical_if_exists(&variant.linux_app_path()) {
        target_paths.push(path);
    }
    if let Some(manual) = config::manual_workbuddy_path(variant) {
        if let Some(path) = canonical_if_exists(&manual) {
            target_paths.push(path);
        }
    }
    Ok(IdentityCtx {
        variant,
        self_pid: std::process::id(),
        ancestors,
        target_paths,
    })
}

fn send_signal(pid: u32, kind: SignalKind) -> Result<(), String> {
    let sig = match kind {
        SignalKind::Term => "-15",
        SignalKind::Kill => "-9",
    };
    match super::run_cmd_timeout("kill", &[sig, &pid.to_string()], 10) {
        Some(out) if out.status.success() => Ok(()),
        Some(out) => Err(format!(
            "kill -{sig} PID {pid} 失败: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )),
        None => Err(format!("kill -{sig} PID {pid} 超时")),
    }
}

/// WorkBuddy 是否在运行（核实口径；Unknown 候选按「可能在运行」处理）。
pub(crate) fn linux_is_running(variant: WbVariant) -> Result<bool, String> {
    let ctx = build_ctx(variant)?;
    let rows = collect_proc_rows(ctx.self_pid)?;
    Ok(plan_is_live(&plan(&rows, &ctx)))
}

/// 轮询等待 WorkBuddy 退出；探测失败保守按「仍在运行」处理，避免漏判后启动第二个实例。
pub(crate) fn linux_wait_gone(variant: WbVariant, timeout_secs: f64) -> bool {
    let deadline = Instant::now() + Duration::from_secs_f64(timeout_secs);
    loop {
        match linux_is_running(variant) {
            Ok(false) => return true,
            Ok(true) => {}
            Err(error) => eprintln!("[process] 等待退出时探测失败：{error}"),
        }
        if Instant::now() >= deadline {
            return linux_is_running(variant).unwrap_or(true);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// 关闭 WorkBuddy：已核实目标逐个复核后优雅退出 → 超时强杀 → 确认消失。
pub(crate) fn linux_close_workbuddy(variant: WbVariant, timeout_secs: i64) -> Result<(), String> {
    let ctx = build_ctx(variant)?;
    let outcome = close_verified(
        &RealSource,
        &ctx,
        timeout_secs,
        &mut send_signal,
        &mut std::thread::sleep,
    );

    match outcome {
        Ok(outcome) if outcome.leftover.is_empty() => {
            error_log::record(
                "backend",
                "关闭 WorkBuddy（Linux）",
                &format!(
                    "variant={}；已关闭 {} 个进程；未残留已核实目标",
                    variant.as_str(),
                    outcome.closed
                ),
            );
            Ok(())
        }
        Ok(outcome) => {
            let pids = outcome
                .leftover
                .iter()
                .map(|TargetRef { pid, .. }| pid.to_string())
                .collect::<Vec<String>>()
                .join(", ");
            let message = format!(
                "WorkBuddy 进程无法关闭（残留 PID: {pids}）。请手动结束这些进程，处理完可重试。"
            );
            error_log::record("backend", "关闭 WorkBuddy 超时（Linux）", &message);
            Err(message)
        }
        Err(error) => {
            error_log::record(
                "backend",
                "关闭 WorkBuddy 被拒绝（Linux，身份无法确认）",
                &format!("variant={}；{error}", variant.as_str()),
            );
            Err(error)
        }
    }
}

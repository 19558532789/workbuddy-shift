//! 已核实目标的关闭编排（纯逻辑：进程来源、信号发送、等待睡眠均可注入）。
//!
//! 从 [`super::linux_proc`] 的身份判定结果出发：预检计划 → Unknown 候选零信号拒绝 →
//! 逐个复核 pid + starttime 后 SIGTERM → 轮询复核 → 超时只对同一进程 SIGKILL → 二次等待。
//! 本文件不读 `/proc`、不发真实信号，单测在 Windows 上直接覆盖。

use std::time::{Duration, Instant};

use super::{plan, still_target, IdentityCtx, ProcRow, TargetRef};

/// 进程来源（IO 层读 `/proc` 实现；测试用内存表实现，绝不碰外部进程）。
pub(crate) trait ProcSource {
    /// 重新枚举当前全部进程行。
    fn snapshot(&self, ctx: &IdentityCtx) -> Result<Vec<ProcRow>, String>;
    /// 复核单个 pid：返回当前行；进程已退出返回 `None`；探测失败返回 `Err`。
    fn recheck(&self, pid: u32) -> Result<Option<ProcRow>, String>;
}

/// 信号种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SignalKind {
    Term,
    Kill,
}

/// 关闭结果：实际成功终止的数量 + 最终残留的已核实目标。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CloseOutcome {
    pub closed: usize,
    pub leftover: Vec<TargetRef>,
}

/// 无法确认候选存在时的拒绝文案：点名 PID + 原因，明确「未发任何信号」。
pub(crate) fn unknown_refusal_message(unknowns: &[(u32, String)]) -> String {
    let pids = unknowns
        .iter()
        .map(|(pid, _)| pid.to_string())
        .collect::<Vec<String>>()
        .join(", ");
    format!(
        "发现 {} 个无法确认身份的进程（PID: {pids}）。为避免误关其它程序，本次未发送任何终止信号；请人工确认这些进程后重试。",
        unknowns.len()
    )
}

fn alive_now<S: ProcSource>(
    source: &S,
    ctx: &IdentityCtx,
    tracked: &[TargetRef],
) -> Result<Vec<TargetRef>, String> {
    let rows = source.snapshot(ctx)?;
    Ok(tracked
        .iter()
        .filter(|target| rows.iter().any(|row| still_target(row, target, ctx)))
        .cloned()
        .collect())
}

/// 发信号返回 `Err` 后的复核兜底：进程已退出或 PID 被复用（starttime 已变）视为已完成，
/// 继续处理下一个目标；仍是同一已核实目标才上报「信号发不出去」；复核本身失败必须连同
/// 信号错误一起可见，不得吞掉探测失败。
fn signal_after_recheck<S: ProcSource>(
    source: &S,
    ctx: &IdentityCtx,
    target: &TargetRef,
    signal_err: String,
) -> Result<(), String> {
    match source.recheck(target.pid) {
        Ok(None) => Ok(()),
        Ok(Some(row)) if !still_target(&row, target, ctx) => Ok(()),
        Ok(Some(_)) => Err(format!(
            "{signal_err}；PID {} 仍是同一已核实目标，信号发送失败",
            target.pid
        )),
        Err(recheck_err) => Err(format!("{signal_err}；复核探测失败：{recheck_err}")),
    }
}

/// 已核实目标的关闭编排。
///
/// 顺序：预检计划 → 有 Unknown 候选则零信号拒绝 → 逐个复核后 SIGTERM →
/// 每 500ms 重新枚举复核 → 超时后只对复核通过的同一进程 SIGKILL → 二次等待。
///
/// `timeout_secs` 沿用旧语义：第一阶段最多 `min(timeout_secs, 5)` 秒，KILL 后再按
/// `timeout_secs` 等待。
pub(crate) fn close_verified<S: ProcSource>(
    source: &S,
    ctx: &IdentityCtx,
    timeout_secs: i64,
    sink: &mut dyn FnMut(u32, SignalKind) -> Result<(), String>,
    sleep: &mut dyn FnMut(Duration),
) -> Result<CloseOutcome, String> {
    let rows = source.snapshot(ctx)?;
    let plan = plan(&rows, ctx);

    if !plan.unknowns.is_empty() {
        return Err(unknown_refusal_message(&plan.unknowns));
    }
    if plan.targets.is_empty() {
        return Ok(CloseOutcome {
            closed: 0,
            leftover: Vec::new(),
        });
    }

    // 发 SIGTERM 前逐个复核 pid + starttime；已退出 / 被复用的直接跳过。
    // 只有信号发送成功的目标才计入 `live`：复核阶段就自行退出的不算本次关闭。
    let mut live: Vec<TargetRef> = Vec::new();
    for target in &plan.targets {
        match source.recheck(target.pid)? {
            Some(row) if still_target(&row, target, ctx) => {
                if let Err(signal_err) = sink(target.pid, SignalKind::Term) {
                    signal_after_recheck(source, ctx, target, signal_err)?;
                } else {
                    live.push(target.clone());
                }
            }
            _ => {}
        }
    }

    let first_phase = Duration::from_secs(timeout_secs.clamp(1, 5) as u64);
    let started = Instant::now();
    let alive = loop {
        let alive = alive_now(source, ctx, &live)?;
        if alive.is_empty() {
            return Ok(CloseOutcome {
                closed: live.len(),
                leftover: Vec::new(),
            });
        }
        if started.elapsed() >= first_phase {
            break alive;
        }
        sleep(Duration::from_millis(500));
    };

    // 升级信号前再次复核：只杀复核通过的同一进程。
    for target in &alive {
        match source.recheck(target.pid)? {
            Some(row) if still_target(&row, target, ctx) => {
                if let Err(signal_err) = sink(target.pid, SignalKind::Kill) {
                    signal_after_recheck(source, ctx, target, signal_err)?;
                }
            }
            _ => {}
        }
    }

    let second_deadline = Instant::now() + Duration::from_secs(timeout_secs.max(0) as u64);
    let leftover = loop {
        let alive = alive_now(source, ctx, &alive)?;
        if alive.is_empty() {
            return Ok(CloseOutcome {
                closed: live.len(),
                leftover: Vec::new(),
            });
        }
        if Instant::now() >= second_deadline {
            break alive;
        }
        sleep(Duration::from_millis(500));
    };

    // 计数口径：实际发过信号、且最终确认消失的数量；复核阶段已退出的不在 `live` 内，不计入。
    let closed = live
        .iter()
        .filter(|target| !leftover.iter().any(|left| left.pid == target.pid))
        .count();
    Ok(CloseOutcome { closed, leftover })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::variant::WbVariant;
    use std::path::PathBuf;

    fn ctx(variant: WbVariant, self_pid: u32, ancestors: &[u32]) -> IdentityCtx {
        IdentityCtx {
            variant,
            self_pid,
            ancestors: ancestors.to_vec(),
            target_paths: Vec::new(),
        }
    }

    fn row(pid: u32, exe: Option<&str>, argv0: Option<&str>) -> ProcRow {
        ProcRow {
            pid,
            ppid: 1,
            starttime: 100,
            exe: exe.map(PathBuf::from),
            argv0: argv0.map(|value| value.to_string()),
            argv: Vec::new(),
            comm: None,
        }
    }

    /// 内存表进程来源：测试用，绝不对外部进程发信号。
    struct MemorySource {
        rows: std::cell::RefCell<Vec<ProcRow>>,
    }

    impl ProcSource for MemorySource {
        fn snapshot(&self, _ctx: &IdentityCtx) -> Result<Vec<ProcRow>, String> {
            Ok(self.rows.borrow().clone())
        }
        fn recheck(&self, pid: u32) -> Result<Option<ProcRow>, String> {
            Ok(self
                .rows
                .borrow()
                .iter()
                .find(|row| row.pid == pid)
                .cloned())
        }
    }

    #[test]
    fn unknown_candidate_blocks_all_signals() {
        let c = ctx(WbVariant::Cn, 100, &[]);
        let source = MemorySource {
            rows: std::cell::RefCell::new(vec![
                row(901, Some("/usr/bin/workbuddy"), Some("workbuddy")),
                ProcRow {
                    pid: 902,
                    ppid: 1,
                    starttime: 100,
                    exe: None,
                    argv0: Some("workbuddy".to_string()),
                    argv: Vec::new(),
                    comm: None,
                },
            ]),
        };
        let mut sent: Vec<(u32, SignalKind)> = Vec::new();
        let result = close_verified(
            &source,
            &c,
            5,
            &mut |pid, kind| {
                sent.push((pid, kind));
                Ok(())
            },
            &mut |_| {},
        );
        assert!(result.is_err(), "存在 Unknown 候选必须拒绝");
        assert!(sent.is_empty(), "拒绝路径不得发送任何信号");
    }

    /// 脚本化来源：`recheck` 按 FIFO 队列依次返回预设结果；`snapshot` 始终返回当前 rows。
    struct ScriptedSource {
        rows: std::cell::RefCell<Vec<ProcRow>>,
        rechecks: std::cell::RefCell<Vec<Result<Option<ProcRow>, String>>>,
    }

    impl ProcSource for ScriptedSource {
        fn snapshot(&self, _ctx: &IdentityCtx) -> Result<Vec<ProcRow>, String> {
            Ok(self.rows.borrow().clone())
        }
        fn recheck(&self, _pid: u32) -> Result<Option<ProcRow>, String> {
            self.rechecks.borrow_mut().remove(0)
        }
    }

    #[test]
    fn signal_err_then_recheck_gone_is_ok() {
        let c = ctx(WbVariant::Cn, 100, &[]);
        let source = MemorySource {
            rows: std::cell::RefCell::new(vec![row(
                905,
                Some("/usr/bin/workbuddy"),
                Some("workbuddy"),
            )]),
        };
        let mut attempts: Vec<(u32, SignalKind)> = Vec::new();
        let result = close_verified(
            &source,
            &c,
            0,
            &mut |pid, kind| {
                attempts.push((pid, kind));
                // 复核前目标已自行退出：把它从内存表里删掉。
                source.rows.borrow_mut().retain(|r| r.pid != pid);
                Err("kill: 905 - No such process".to_string())
            },
            &mut |_| {},
        );
        let outcome = result.expect("复核已退出应视为完成，整体 Ok");
        assert_eq!(outcome.closed, 0);
        assert!(outcome.leftover.is_empty());
        assert_eq!(attempts.len(), 1);
    }

    #[test]
    fn signal_err_then_recheck_still_target_is_err() {
        let c = ctx(WbVariant::Cn, 100, &[]);
        let source = MemorySource {
            rows: std::cell::RefCell::new(vec![row(
                906,
                Some("/usr/bin/workbuddy"),
                Some("workbuddy"),
            )]),
        };
        let result = close_verified(
            &source,
            &c,
            0,
            &mut |_, _| Err("kill: 906 发送失败".to_string()),
            &mut |_| {},
        );
        let err = result.expect_err("仍是同一目标必须上报 Err");
        assert!(err.contains("仍是同一已核实目标"));
    }

    #[test]
    fn recheck_probe_failure_propagates_with_signal_error() {
        let c = ctx(WbVariant::Cn, 100, &[]);
        let before = row(909, Some("/usr/bin/workbuddy"), Some("workbuddy"));
        let source = ScriptedSource {
            rows: std::cell::RefCell::new(vec![before.clone()]),
            rechecks: std::cell::RefCell::new(vec![
                Ok(Some(before)),              // 发信号前复核：同一进程
                Err("probe boom".to_string()), // 信号失败后的复核探测
            ]),
        };
        let result = close_verified(
            &source,
            &c,
            0,
            &mut |_, _| Err("kill: 909 发送失败".to_string()),
            &mut |_| {},
        );
        let err = result.expect_err("复核探测失败必须可见，不得吞掉");
        assert!(err.contains("复核探测失败"));
        assert!(err.contains("probe boom"));
        assert!(err.contains("kill: 909 发送失败"));
    }

    #[test]
    fn pid_reuse_after_signal_skips_second_signal() {
        let c = ctx(WbVariant::Cn, 100, &[]);
        let before = row(907, Some("/usr/bin/workbuddy"), Some("workbuddy"));
        let mut reused = before.clone();
        reused.starttime = 200;
        let source = ScriptedSource {
            rows: std::cell::RefCell::new(vec![before.clone()]),
            rechecks: std::cell::RefCell::new(vec![
                Ok(Some(before)), // Term 前复核：同一进程
                Ok(Some(reused)), // 升级信号阶段复核：starttime 已变（PID 复用）
            ]),
        };
        let mut sent: Vec<(u32, SignalKind)> = Vec::new();
        let result = close_verified(
            &source,
            &c,
            0,
            &mut |pid, kind| {
                sent.push((pid, kind));
                Ok(())
            },
            &mut |_| {},
        );
        let outcome = result.expect("流程应走完");
        let for_pid: Vec<&(u32, SignalKind)> = sent.iter().filter(|(pid, _)| *pid == 907).collect();
        assert_eq!(for_pid.len(), 1, "PID 复用后不得发第二个信号");
        assert_eq!(for_pid[0].1, SignalKind::Term);
        assert!(outcome.leftover.iter().any(|t| t.pid == 907));
    }

    #[test]
    fn close_counts_only_actually_terminated_targets() {
        let c = ctx(WbVariant::Cn, 100, &[]);
        // 903 第一轮后退出；904 残留到最后。
        let source = MemorySource {
            rows: std::cell::RefCell::new(vec![
                row(903, Some("/usr/bin/workbuddy"), Some("workbuddy")),
                row(904, Some("/usr/bin/workbuddy"), Some("workbuddy")),
            ]),
        };
        let mut sent: Vec<(u32, SignalKind)> = Vec::new();
        // 第一次等待后把 903 从表里删掉（已退出）。
        let result = close_verified(
            &source,
            &c,
            0,
            &mut |pid, kind| {
                sent.push((pid, kind));
                if pid == 903 {
                    source.rows.borrow_mut().retain(|r| r.pid != 903);
                }
                Ok(())
            },
            &mut |_| {},
        );
        let outcome = result.expect("应关闭成功");
        assert_eq!(outcome.closed, 1);
        assert_eq!(outcome.leftover.len(), 1);
        assert!(sent.contains(&(903, SignalKind::Term)));
    }
}

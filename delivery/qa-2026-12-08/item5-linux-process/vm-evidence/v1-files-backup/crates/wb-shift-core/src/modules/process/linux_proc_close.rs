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
    let mut live: Vec<TargetRef> = Vec::new();
    for target in &plan.targets {
        match source.recheck(target.pid)? {
            Some(row) if still_target(&row, target, ctx) => {
                sink(target.pid, SignalKind::Term)?;
                live.push(target.clone());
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
                closed: plan.targets.len(),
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
                sink(target.pid, SignalKind::Kill)?;
            }
            _ => {}
        }
    }

    let second_deadline = Instant::now() + Duration::from_secs(timeout_secs.max(0) as u64);
    let leftover = loop {
        let alive = alive_now(source, ctx, &alive)?;
        if alive.is_empty() {
            return Ok(CloseOutcome {
                closed: plan.targets.len(),
                leftover: Vec::new(),
            });
        }
        if Instant::now() >= second_deadline {
            break alive;
        }
        sleep(Duration::from_millis(500));
    };

    Ok(CloseOutcome {
        closed: plan.targets.len() - leftover.len(),
        leftover,
    })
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

//! 采集器 worker：分片 poll、命令优先、以及「忙」的可读降级（R10-03）。
//!
//! # 为什么循环长这样
//!
//! 过去 worker 每轮先跑完整轮 `poll()` 再取命令队列。一轮要遍历 4 个来源（扫目录、
//! 读日志、读客户端状态文件），其中有一步卡住超过 HTTP 线程的 10 秒预算，命令就永远
//! 排不到队列——用户点多少次「刷新」都是同一句「采集器忙」，四个来源一起变红。
//!
//! 现在一轮被切成「来源粒度」的步（`companion_core::adapters::poll` 的
//! `Collector::poll_step`），每次循环只推进一步，两步之间必过
//! [`COMMAND_WINDOW`] 的 `recv_timeout`：**命令永远排在「下一步 poll」之前**。
//! `Collector` 的所有权没有变化，所以不需要 `Mutex<Collector>`——换锁位置等于没
//! 解耦，还会多一处可以死锁的地方。
//!
//! 卡在**单步**里（用户机器上真的可能 >10s）时命令依然拿不到，所以还有两层兜底：
//!
//! - 阶段上报：[`StageState`] 由 worker 写、HTTP 线程读，超时文案因此能说清「在忙
//!   什么、忙了多久」（[`dispatch`]）；
//! - 只读降级：`integrations_get` 用 [`STALE_READ_BUDGET`] 的短预算，超时就返回
//!   上次已知状态 + 「稍后重试」标记（[`degraded_read`]），页面不再因为一次超时把
//!   四个来源全标成「读取失败」。会写盘的命令仍然等满 [`COMMAND_BUDGET`]。

use companion_core::adapters::{
    stage::{Stage, StageSnapshot, StageState},
    Collector,
};
use companion_runtime::HookSpool;
use serde_json::{json, Value};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use crate::ingest_hook_durably;
use crate::integrations::{self, install_hooks};

/// 一条待执行的采集器命令；`reply` 为 `None` 表示调用方不等待结果（fire and forget）。
pub(super) type Job = (
    String,
    Value,
    Option<std::sync::mpsc::Sender<Result<Value, String>>>,
);

/// 队列空闲时两轮 poll 之间的间隔。
const ROUND_INTERVAL: Duration = Duration::from_secs(2);

/// 两步之间留给命令队列的窗口。也是 worker 唯一「空转」的地方。
const COMMAND_WINDOW: Duration = Duration::from_millis(100);

/// 普通命令（可能写盘、扫远端）的预算。
const COMMAND_BUDGET: Duration = Duration::from_secs(10);

/// 只读命令在「有上次状态可退」时的预算。
///
/// 必须明显小于 1 秒：设置页一次刷新要连发四条只读命令，任何一条把用户按住十秒，
/// 都会重新变成「一直转圈」。
const STALE_READ_BUDGET: Duration = Duration::from_millis(800);

/// 降级响应里建议前端重试的间隔。
const RETRY_AFTER_MS: u64 = 2_000;

/// 只读命令的降级基线。
///
/// 只有**读**命令可以降级：`integrations_set` / `settings_set` 一旦超时就必须报错，
/// 否则用户会把「没写进去」当成「已经写好了」。没有上次状态时退化成「空来源」——
/// 前端会显示「状态未知」而不是四个红叉，页面本身仍然可用。
pub(super) fn fallback_for(command: &str, last: Option<&Value>) -> Option<Value> {
    if command != "integrations_get" {
        return None;
    }
    Some(last.cloned().unwrap_or_else(|| json!({ "sources": [] })))
}

/// 等待命令结果的预算：能降级的读命令用短预算，其余沿用十秒。
pub(super) fn budget_for(fallback: Option<&Value>) -> Duration {
    match fallback {
        Some(_) => STALE_READ_BUDGET,
        None => COMMAND_BUDGET,
    }
}

/// 降级响应：上次已知状态 + 「稍后重试」标记 + 采集器此刻在做什么。
pub(super) fn degraded_read(last: &Value, stage: &StageSnapshot) -> Value {
    let mut value = last.clone();
    let Some(object) = value.as_object_mut() else {
        // 上次状态不是对象（理论上不会发生）：仍然给一份前端能渲染的空壳，
        // 比让整页变成「读取失败」好。
        return json!({
            "sources": [],
            "stale": true,
            "retryAfterMs": RETRY_AFTER_MS,
            "worker": stage.to_json(),
        });
    };
    object.insert("stale".into(), json!(true));
    object.insert("retryAfterMs".into(), json!(RETRY_AFTER_MS));
    object.insert("worker".into(), stage.to_json());
    value
}

/// 把一条命令交给 worker 并等结果；超时按 [`fallback_for`] 的判定决定「降级」还是
/// 「报错」。
pub(super) fn dispatch(
    jobs: &Sender<Job>,
    command: &str,
    payload: &Value,
    budget: Duration,
    fallback: Option<&Value>,
    stage: &StageState,
) -> Result<Value, String> {
    let (send, receive) = std::sync::mpsc::channel();
    jobs.send((command.into(), payload.clone(), Some(send)))
        .map_err(|_| "采集器已退出".to_string())?;
    match receive.recv_timeout(budget) {
        Ok(result) => result,
        Err(RecvTimeoutError::Timeout) => match fallback {
            Some(last) => Ok(degraded_read(last, &stage.snapshot())),
            None => Err(stage.snapshot().busy_message()),
        },
        Err(RecvTimeoutError::Disconnected) => Err("采集器已退出".into()),
    }
}

/// worker 主循环：每轮推进一步 poll，两步之间先取命令。
///
/// `step_budget` 是「一步算不算慢」的判定线，生产路径传
/// `companion_core::adapters::stage::STEP_BUDGET`；测试可以传一个极小值让每一步都被
/// 记成「慢来源」。
pub(super) fn run(
    mut collector: Collector,
    mut hook_spool: HookSpool,
    jobs: Receiver<Job>,
    updates: Sender<Value>,
    integrations_out: Sender<Value>,
    step_budget: Duration,
) {
    let stage = collector.stage.clone();
    // 立刻开始第一轮（与旧实现的 `Instant::now() - 5s` 同义）。
    let mut poll_at = Instant::now() - ROUND_INTERVAL;
    loop {
        let _ = hook_spool.drain(|payload| {
            if ingest_hook_durably(&mut collector, &payload).is_ok_and(|value| value == json!(true))
            {
                let _ = updates.send(collector.hub.snapshot());
            }
        });
        // 每轮循环最多推进一步。`step.slow` 已经由 `poll_step` 记进 `StageState`
        // （`note_slow`），慢步骤的「让出」就是紧接着的那次 `recv_timeout`：命令
        // 一定排在下一步 poll 之前。
        if poll_at.elapsed() >= ROUND_INTERVAL {
            let step = collector.poll_step(step_budget);
            if step.round_complete {
                poll_at = Instant::now();
                let _ = updates.send(collector.hub.snapshot());
            }
        }
        match jobs.recv_timeout(COMMAND_WINDOW) {
            Ok((command, payload, reply)) => {
                if command == "shutdown" {
                    break;
                }
                // 命令本身也可能很慢（`custom_preview` / `custom_hook`）：「忙」要
                // 能区分「在扫盘」与「在处理命令」。
                stage.enter(Stage::Command);
                let result = if command == "hook" {
                    ingest_hook_durably(&mut collector, &payload)
                } else if command == "integrations_get" {
                    Ok(integrations::get(&collector))
                } else if command == "integrations_set" {
                    integrations::set(&mut collector, &payload)
                } else {
                    collector.request(&command, &payload)
                };
                stage.clear();
                if command == "settings_set" && result.is_ok() {
                    let _ = install_hooks(&collector);
                    // 新配置要立刻生效：丢掉当前轮的剩余步，下一轮从第一个来源重扫。
                    collector.restart_poll_round();
                    poll_at = Instant::now() - ROUND_INTERVAL;
                }
                // 把接入状态的最新一份留在共享缓存里，供「采集器忙」时降级使用。
                if command.starts_with("integrations_") {
                    if let Ok(value) = &result {
                        let _ = integrations_out.send(value.clone());
                    }
                }
                let _ = updates.send(collector.hub.snapshot());
                if let Some(reply) = reply {
                    let _ = reply.send(result);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::mpsc::channel;

    /// 沙箱 home：`Collector` 的默认路径全部落在它下面，不会碰到真实客户端数据。
    fn sandbox(name: &str) -> PathBuf {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "companion-worker-{name}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).expect("创建沙箱目录");
        path
    }

    /// 一个「卡在单步 poll 里」的 worker：收下命令后一直不回复，直到测试结束。
    struct StuckWorker {
        jobs: Sender<Job>,
        release: Sender<()>,
        handle: std::thread::JoinHandle<()>,
    }

    impl StuckWorker {
        fn new() -> Self {
            let (jobs, worker_jobs) = channel::<Job>();
            let (release, hold) = channel::<()>();
            let handle = std::thread::spawn(move || {
                // 收下命令但**不回复**，并且把 job 一直握在手里——一放手就相当于
                // 「采集器退出」，调用方会立刻拿到 Disconnected 而不是超时。
                let job = worker_jobs.recv().ok();
                // `release` 被 drop 时这里返回，线程正常退出。
                let _ = hold.recv();
                drop(job);
            });
            Self {
                jobs,
                release,
                handle,
            }
        }

        fn finish(self) {
            drop(self.release);
            let _ = self.handle.join();
        }
    }

    fn installed_codex() -> Value {
        json!({
            "sources": [{
                "source": "codex",
                "kind": "hooks",
                "status": "installed",
                "message": "Hooks 已安装",
                "locations": [],
                "automatic": true,
                "lastEventAt": null,
            }]
        })
    }

    #[test]
    fn a_stuck_poll_step_still_answers_the_read_command_within_a_second() {
        let worker = StuckWorker::new();
        let stage = StageState::new();
        stage.enter(Stage::Workbuddy);
        let last = installed_codex();
        let fallback = fallback_for("integrations_get", Some(&last)).expect("读命令必须能降级");
        let started = Instant::now();
        let value = dispatch(
            &worker.jobs,
            "integrations_get",
            &Value::Null,
            budget_for(Some(&fallback)),
            Some(&fallback),
            &stage,
        )
        .expect("worker 忙时读命令也要给状态，不能报错");
        let elapsed = started.elapsed();
        // `cargo test -- --nocapture` 时会打印实测值：验收要求「1 秒内返回」，
        // 这个数字就是证据，别改成只在失败时才可见。
        println!("慢来源下的 integrations_get 返回耗时: {elapsed:?}");
        assert!(
            elapsed < Duration::from_secs(1),
            "单步 poll 卡住时 integrations_get 必须 1s 内返回，实际 {elapsed:?}"
        );
        assert_eq!(value["stale"], json!(true));
        assert_eq!(value["sources"], last["sources"]);
        assert_eq!(
            value["worker"]["stageKey"],
            json!("workbuddy"),
            "降级响应要带上采集器此刻的阶段，用户贴 issue 时才有线索"
        );
        assert!(value["retryAfterMs"].as_u64().unwrap_or(0) > 0);
        worker.finish();
    }

    #[test]
    fn a_first_load_without_a_previous_state_answers_instead_of_erroring() {
        let worker = StuckWorker::new();
        let stage = StageState::new();
        stage.enter(Stage::Workbuddy);
        let fallback = fallback_for("integrations_get", None).expect("读命令必须能降级");
        assert_eq!(fallback["sources"], json!([]));
        let value = dispatch(
            &worker.jobs,
            "integrations_get",
            &Value::Null,
            budget_for(Some(&fallback)),
            Some(&fallback),
            &stage,
        )
        .expect("首次加载也必须是可渲染的状态");
        assert_eq!(value["stale"], json!(true));
        assert_eq!(value["sources"], json!([]));
        worker.finish();
    }

    #[test]
    fn a_write_command_still_reports_busy_with_the_stage_and_the_elapsed_seconds() {
        let worker = StuckWorker::new();
        let stage = StageState::new();
        stage.enter(Stage::Workbuddy);
        // 写下盘的命令不降级：测试用很短预算跑同一条代码路径，避免真的等十秒。
        let last = installed_codex();
        let fallback = fallback_for("settings_set", Some(&last));
        let error = dispatch(
            &worker.jobs,
            "settings_set",
            &Value::Null,
            Duration::from_millis(30),
            fallback.as_ref(),
            &stage,
        )
        .expect_err("写命令超时必须报错，不能假装成功");
        assert!(error.contains("WorkBuddy"), "文案要带来源名：{error}");
        assert!(error.contains("1s"), "文案要带耗时：{error}");
        assert!(
            error.ends_with("请重试"),
            "文案要告诉用户还能怎么办：{error}"
        );
        worker.finish();
    }

    #[test]
    fn write_commands_never_degrade_to_a_stale_snapshot() {
        let last = installed_codex();
        assert!(fallback_for("settings_set", Some(&last)).is_none());
        assert!(fallback_for("integrations_set", Some(&last)).is_none());
        assert!(fallback_for("custom_preview", Some(&last)).is_none());
    }

    #[test]
    fn commands_are_served_while_every_step_exceeds_the_budget() {
        let home = sandbox("loop");
        let collector = Collector::new(home.clone()).expect("沙箱采集器");
        // worker 内部的阶段状态与测试共享：慢步骤会被计数。
        let stage = collector.stage.clone();
        let spool = HookSpool::new(&home);
        let (jobs, job_receiver) = channel::<Job>();
        let (updates, _update_receiver) = channel::<Value>();
        let (integrations_out, integrations_log) = channel::<Value>();
        let handle = std::thread::spawn(move || {
            // 预算 0：每一步都会被判定为「慢来源」，模拟「每轮都超预算」的机器。
            run(
                collector,
                spool,
                job_receiver,
                updates,
                integrations_out,
                Duration::ZERO,
            )
        });
        for _ in 0..5 {
            let (reply, receive) = channel();
            jobs.send(("integrations_get".into(), Value::Null, Some(reply)))
                .expect("worker 应在线程里");
            let value = receive
                .recv_timeout(Duration::from_secs(5))
                .expect("分片之后命令不能被 poll 饿死")
                .expect("沙箱里的接入状态必须可读");
            assert!(value["sources"].is_array());
        }
        assert!(
            stage.snapshot().slow_steps > 0,
            "预算为 0 时每一步都应被记成慢来源"
        );
        // 降级缓存也必须拿到真实的最新一份。
        assert!(
            integrations_log.try_recv().is_ok(),
            "命令结果要同步进降级缓存"
        );
        jobs.send(("shutdown".into(), Value::Null, None))
            .expect("worker 应能收到退出命令");
        let _ = handle.join();
        let _ = std::fs::remove_dir_all(&home);
    }
}

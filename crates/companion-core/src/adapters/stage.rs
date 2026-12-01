//! 分片 poll 的阶段与进度上报（R10-03）。
//!
//! # 为什么需要
//!
//! 悬浮窗设置页点「刷新」时，四个来源全部显示「读取失败」，底部只报一句
//! 「采集器忙，请重试」。原因是所有采集器命令共用一个单线程 worker，而 worker 过去
//! **先跑完一轮 `poll()` 再取队列**：一轮 poll 里任何一步超过 HTTP 线程的 10 秒预算，
//! 命令就永远排不到队列，用户反复点也只会反复超时。
//!
//! 这里只负责两件事：
//!
//! 1. **阶段可命名**：一轮扫描被切成「来源粒度」的步（[`Stage`]），随时能说出
//!    「正在做什么、做了多久」，超时文案与诊断信息都用它；
//! 2. **进度可共享**：worker 写、HTTP 线程读（[`StageState`]），用单个
//!    `AtomicU64` 打包阶段与起始时刻，避免两次读之间阶段切换算出撕裂的耗时。
//!
//! 分片本身（每轮只推进一步、命令优先）在 `adapters::poll` 与 runtime 的 worker 里。

use crate::now;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// 一轮分片里的一个阶段。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// 没有正在执行的工作（worker 空闲，或在等命令队列）。
    Idle,
    Codex,
    Workbuddy,
    CodebuddyIde,
    Dsh,
    /// 自定义接入（hook 模板）的健康行。
    Custom,
    /// Codex `viewedRoundId` 回写与本应用自己跟踪的会话持久化。
    CodexReadState,
    /// 正在处理一条命令：命令本身也可能很慢（`custom_preview` / `custom_hook`），
    /// 「忙」要能区分「在扫盘」与「在处理命令」。
    Command,
    /// `settings::SOURCES` 里新增但这里没有专属名字的来源。仍然会被扫描，只是文案
    /// 只能笼统说「扫描其它来源」——新来源落地时在这里补一个变体。
    Other,
}

/// 阶段全表。索引就是原子量里存的值，**不要重排**（`Idle` 必须是 0）。
pub const STAGES: [Stage; 9] = [
    Stage::Idle,
    Stage::Codex,
    Stage::Workbuddy,
    Stage::CodebuddyIde,
    Stage::Dsh,
    Stage::Custom,
    Stage::CodexReadState,
    Stage::Command,
    Stage::Other,
];

impl Stage {
    /// 打包进原子量的索引（与 [`STAGES`] 顺序一致）。
    pub fn index(self) -> usize {
        match self {
            Stage::Idle => 0,
            Stage::Codex => 1,
            Stage::Workbuddy => 2,
            Stage::CodebuddyIde => 3,
            Stage::Dsh => 4,
            Stage::Custom => 5,
            Stage::CodexReadState => 6,
            Stage::Command => 7,
            Stage::Other => 8,
        }
    }

    /// 索引还原成阶段；越界一律当 [`Stage::Idle`]（进度条不值得为它报错）。
    pub fn from_index(index: usize) -> Stage {
        STAGES.get(index).copied().unwrap_or(Stage::Idle)
    }

    /// 机器可读的短标识。中文名会随文案调整，键不会——诊断包与测试断言用键。
    pub fn key(self) -> &'static str {
        match self {
            Stage::Idle => "idle",
            Stage::Codex => "codex",
            Stage::Workbuddy => "workbuddy",
            Stage::CodebuddyIde => "codebuddy-ide",
            Stage::Dsh => "dsh",
            Stage::Custom => "custom",
            Stage::CodexReadState => "codex-read-state",
            Stage::Command => "command",
            Stage::Other => "other",
        }
    }

    /// 用户可见的阶段名（直接进「采集器忙（正在…）」文案）。
    pub fn label(self) -> &'static str {
        match self {
            Stage::Idle => "等待命令",
            Stage::Codex => "扫描 Codex 状态",
            Stage::Workbuddy => "扫描 WorkBuddy 日志",
            Stage::CodebuddyIde => "扫描 CodeBuddy 状态",
            Stage::Dsh => "扫描 DSH 日志",
            Stage::Custom => "整理自定义接入",
            Stage::CodexReadState => "读取 Codex 已读状态",
            Stage::Command => "处理命令",
            Stage::Other => "扫描其它来源",
        }
    }

    /// 来源 ID → 阶段。未知来源落到 [`Stage::Other`]，仍然会被扫描。
    pub fn for_source(source: &str) -> Stage {
        match source {
            "codex" => Stage::Codex,
            "workbuddy" => Stage::Workbuddy,
            "codebuddy-ide" => Stage::CodebuddyIde,
            "dsh" => Stage::Dsh,
            _ => Stage::Other,
        }
    }
}

/// 一次 `poll_step` 的结果：调用方据此决定「是否让出」与「是否发快照」。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PollStep {
    /// 刚跑完的阶段。
    pub stage: Stage,
    /// 该阶段耗时。
    pub elapsed: Duration,
    /// 本步超出预算（一次「慢来源」）。调用方应先把 CPU 让给命令队列。
    pub slow: bool,
    /// 一轮分片已跑完；下一次 `poll_step` 从第一个来源重新开始。
    pub round_complete: bool,
}

/// 分片单步的默认预算。一轮 6 步，正常情况每步都是毫秒级（各来源内部还有
/// 10 秒级的扫描节流）；1 秒只用来判定「这一步不正常」。
pub const STEP_BUDGET: Duration = Duration::from_secs(1);

/// 阶段进度的只读快照。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageSnapshot {
    /// 当前阶段（[`Stage::Idle`] = 没有正在执行的工作）。
    pub stage: Stage,
    /// 当前阶段已经跑了多久。
    pub elapsed: Duration,
    /// 累计「超预算」次数。
    pub slow_steps: u64,
    /// 最近一次超预算的阶段与耗时（`None` = 还没有慢步骤）。
    pub last_slow: Option<(Stage, Duration)>,
}

impl StageSnapshot {
    /// 采集器忙时给用户看的文案。
    ///
    /// 形如 `采集器忙（正在扫描 WorkBuddy 日志 12s），请重试`：一是让用户知道不是
    /// 他点错了，二是下一次复现时截图本身就是证据。耗时至少写 1 秒——「0s」只会
    /// 让人以为程序算错了。
    pub fn busy_message(&self) -> String {
        format!(
            "采集器忙（正在{} {}s），请重试",
            self.stage.label(),
            self.elapsed.as_secs().max(1)
        )
    }

    /// 诊断用投影：随 `integrations_get` 返回，用户贴 issue 时带上的就是它。
    pub fn to_json(&self) -> Value {
        json!({
            "stage": self.stage.label(),
            "stageKey": self.stage.key(),
            "elapsedMs": self.elapsed.as_millis() as u64,
            "slowSteps": self.slow_steps,
            "lastSlow": self.last_slow.map(|(stage, elapsed)| json!({
                "stage": stage.label(),
                "stageKey": stage.key(),
                "elapsedMs": elapsed.as_millis() as u64,
            })),
        })
    }
}

/// 高 8 位存阶段索引，低 56 位存起始毫秒。
///
/// 不用「两个原子量」是因为两次 load 之间阶段可能已经切换，会算出不属于任何阶段的
/// 超大耗时（例如「正在扫描 WorkBuddy 日志 900000s」）。56 位毫秒够用到公元 2000 年后
/// 两万年，不需要担心回绕。
const STAGE_SHIFT: u32 = 56;
const TIME_MASK: u64 = (1u64 << STAGE_SHIFT) - 1;

/// 阶段进度：worker 写、HTTP 线程读。
///
/// 刻意不用 `Mutex<Collector>` 之类的手段共享采集器本身：`Collector` 是 `&mut` 单
/// 所有者，命令一旦排在锁后面，abandoned poll 仍然会把命令堵住。这里共享的只是
/// 「一个数字」。
pub struct StageState {
    current: AtomicU64,
    last_slow: AtomicU64,
    slow_steps: AtomicU64,
}

impl Default for StageState {
    fn default() -> Self {
        Self::new()
    }
}

impl StageState {
    /// 空闲状态。
    pub fn new() -> Self {
        Self {
            current: AtomicU64::new(0),
            last_slow: AtomicU64::new(0),
            slow_steps: AtomicU64::new(0),
        }
    }

    /// 进入阶段并记下开始时刻。返回后 [`StageState::snapshot`] 就能报耗时。
    pub fn enter(&self, stage: Stage) {
        self.store(stage, now());
    }

    /// 回到空闲（阶段结束或 worker 在等命令）。
    pub fn clear(&self) {
        self.current.store(0, Ordering::Release);
    }

    /// 记一次「慢来源」：阶段 + 耗时都会进诊断信息。
    pub fn note_slow(&self, stage: Stage, elapsed: Duration) {
        let millis = elapsed.as_millis().min(TIME_MASK as u128) as u64;
        self.last_slow.store(
            ((stage.index() as u64) << STAGE_SHIFT) | millis,
            Ordering::Release,
        );
        self.slow_steps.fetch_add(1, Ordering::Relaxed);
    }

    /// 读一份一致的快照。
    pub fn snapshot(&self) -> StageSnapshot {
        let packed = self.current.load(Ordering::Acquire);
        let stage = Stage::from_index((packed >> STAGE_SHIFT) as usize);
        let started = (packed & TIME_MASK) as i64;
        let elapsed = match stage {
            Stage::Idle => Duration::ZERO,
            // 系统时钟回拨时 `now() - started` 会是负数：夹到 0，不显示荒唐的耗时。
            _ => Duration::from_millis((now() - started).max(0) as u64),
        };
        let slow_steps = self.slow_steps.load(Ordering::Relaxed);
        let slow = self.last_slow.load(Ordering::Acquire);
        StageSnapshot {
            stage,
            elapsed,
            slow_steps,
            last_slow: (slow_steps > 0).then(|| {
                (
                    Stage::from_index((slow >> STAGE_SHIFT) as usize),
                    Duration::from_millis(slow & TIME_MASK),
                )
            }),
        }
    }

    /// 指定起始时刻进入阶段。只给测试用：真实路径一律用 [`StageState::enter`]。
    #[cfg(test)]
    fn enter_at(&self, stage: Stage, at_ms: i64) {
        self.store(stage, at_ms);
    }

    fn store(&self, stage: Stage, at_ms: i64) {
        let millis = (at_ms.max(0) as u64) & TIME_MASK;
        self.current.store(
            ((stage.index() as u64) << STAGE_SHIFT) | millis,
            Ordering::Release,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_message_names_the_stage_and_the_elapsed_seconds() {
        let state = StageState::new();
        state.enter_at(Stage::Workbuddy, now() - 12_300);
        assert_eq!(
            state.snapshot().busy_message(),
            "采集器忙（正在扫描 WorkBuddy 日志 12s），请重试"
        );
    }

    #[test]
    fn busy_message_never_says_zero_seconds() {
        let state = StageState::new();
        state.enter(Stage::Command);
        let message = state.snapshot().busy_message();
        assert_eq!(message, "采集器忙（正在处理命令 1s），请重试");
    }

    #[test]
    fn idle_reports_no_elapsed_time() {
        let state = StageState::new();
        state.enter_at(Stage::Dsh, now() - 30_000);
        state.clear();
        let snapshot = state.snapshot();
        assert_eq!(snapshot.stage, Stage::Idle);
        assert_eq!(snapshot.elapsed, Duration::ZERO);
        assert!(snapshot.last_slow.is_none());
    }

    #[test]
    fn clock_rollback_does_not_produce_a_huge_elapsed_time() {
        let state = StageState::new();
        state.enter_at(Stage::Codex, now() + 60_000);
        assert_eq!(state.snapshot().elapsed, Duration::ZERO);
    }

    #[test]
    fn slow_steps_are_counted_with_the_latest_one() {
        let state = StageState::new();
        state.note_slow(Stage::Workbuddy, Duration::from_millis(12_400));
        state.note_slow(Stage::Dsh, Duration::from_millis(2_000));
        let snapshot = state.snapshot();
        assert_eq!(snapshot.slow_steps, 2);
        assert_eq!(
            snapshot.last_slow,
            Some((Stage::Dsh, Duration::from_millis(2_000)))
        );
        assert_eq!(snapshot.to_json()["lastSlow"]["stageKey"], json!("dsh"));
    }

    #[test]
    fn every_stage_round_trips_through_the_atomic_index() {
        for (index, stage) in STAGES.iter().enumerate() {
            assert_eq!(
                stage.index(),
                index,
                "{stage:?} 的索引必须与 STAGES 顺序一致"
            );
            assert_eq!(Stage::from_index(index), *stage);
        }
        assert_eq!(Stage::from_index(9), Stage::Idle);
    }

    #[test]
    fn sources_map_to_their_own_stage() {
        for source in crate::settings::SOURCES {
            assert_ne!(Stage::for_source(source), Stage::Other, "{source} 缺阶段");
        }
        assert_eq!(Stage::for_source("workbuddy"), Stage::Workbuddy);
        assert_eq!(Stage::for_source("unknown"), Stage::Other);
    }
}

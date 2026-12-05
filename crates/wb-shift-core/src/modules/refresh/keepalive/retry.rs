//! 保活轮次状态（`<store_dir>/keepalive-state.json`）：跨进程「上一轮刚跑过」窗口与失败重试落盘。
//!
//! # 为什么需要这个文件（Q6）
//!
//! - 桌面端与 server 各自每 [`KEEPALIVE_SCAN_INTERVAL`] tick 一次，两者之间只有一把
//!   `keepalive.lock` 互斥：抢不到的一方**整轮放弃**，而且没有任何「这一轮已经有人跑过」的
//!   记录 → 同一小时间隔里可能两个进程各扫一次全库，也可能都没跑成。
//! - 失败重试以前放在进程内的 `static Mutex`（`PREVIOUS`），进程重启即丢；
//!   「这一轮失败、下一轮再试」在真实场景（桌面端退出、WebUI 进程重启）里根本不成立。
//!
//! # 契约
//!
//! - 文件 `<store_dir>/keepalive-state.json`，`version: 1`（已登记到
//!   `docs/ARCHITECTURE.md` 的「数据存储」表）；
//! - 形状：`{ version, lastCycle { startedAt, finishedAt, processed, elapsedMs },
//!   retries { "<variant>:<accountId>": { renewedAt, retryAt, attempts } } }`；
//! - 写入走仓库既有的 `atomic_write`；条目上限 [`RETRY_LIMIT`]，超出按 `retryAt` 最早淘汰。
//!
//! # 它**不是**事实源
//!
//! 状态文件只影响「这一轮要不要扫」与「谁先重试」。读失败、JSON 损坏、文件被手动删除都
//! 降级为空状态继续跑：**绝不 panic、绝不拒跑**——保活的价值远大于这份缓存。反过来，
//! 坏文件被下一轮整体覆盖也是预期行为（内容全部可重建）。
//!
//! [`KEEPALIVE_SCAN_INTERVAL`]: crate::modules::config::KEEPALIVE_SCAN_INTERVAL

use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};

use crate::modules::account::variant_of;
use crate::modules::config::{atomic_write, KEEPALIVE_SCAN_INTERVAL};

use super::policy::last_renewed_at;
use crate::modules::refresh::account_identity;

/// 状态文件名（相对工具数据目录）。
pub(super) const KEEPALIVE_STATE_FILE: &str = "keepalive-state.json";

/// 状态文件版本。形状变化时 +1，并在 [`KeepaliveState::from_json`] 里加迁移分支。
const STATE_VERSION: i64 = 1;

/// `retries` 的条目上限：超出按 `retryAt` 最早淘汰。
///
/// 200 的来由：账号库的现实规模是个位到几十个，200 已经能装下「全部账号同时失败」的
/// 三倍冗余；再大只会让一个坏掉的调度慢慢把文件撑大。
pub(super) const RETRY_LIMIT: usize = 200;

/// 本进程最后一次写进状态文件的 `finishedAt`。
///
/// 用途：区分「我自己刚跑完」和「别的进程刚跑完」。宿主的 tick 自己控制同进程的节奏，
/// 同进程内的两次调用是**显式意图**（启动即跑一次 + 用例注入时间），不该被跨进程窗口挡掉；
/// 窗口的唯一目的是避免两个进程各扫一遍全库。
static LOCAL_LAST_FINISHED_AT: AtomicI64 = AtomicI64::new(0);

/// 扫描间隔（毫秒），与两个宿主的 tick 同源。
pub(super) fn scan_interval_ms() -> i64 {
    KEEPALIVE_SCAN_INTERVAL.as_millis() as i64
}

/// 重复轮次窗口：扫描间隔 × **0.8**（Q6 附录 A 的取值）。
///
/// 不取整个间隔：「必须等满 15 分钟」会让两进程永远互相等待，实际扫描间隔被拉长到 30 分钟；
/// 取 0.8 让「本进程的下一 tick」永远能跑，而「另一个进程 30 秒前的 tick」被判为重复。
pub(super) fn recent_cycle_window_ms() -> i64 {
    scan_interval_ms().saturating_mul(8) / 10
}

/// 失败账号的下一次重试时刻：本轮 + 一个扫描间隔。
///
/// 本期**不做退避阶梯**（Q6 明确）：15 分钟的 tick 已经提供足够粒度，阶梯只会让
/// 「上游抖了一下」的账号多等几十分钟。字段留在状态文件里是为了将来加阶梯时不用改格式。
pub(super) fn next_retry_at(now: i64) -> i64 {
    now.saturating_add(scan_interval_ms())
}

/// 「上一轮是否刚跑过」的纯函数（可注入时间，单测直接断言边界）。
///
/// 参照点取 `startedAt` 与 `finishedAt` 中**较早**的那个（都 ≤ 0 视为没有记录）：
/// - 只看 `finishedAt` 时，一轮跑了很久（比如 10 分钟）之后，下一个 tick 距 `finishedAt`
///   只剩 5 分钟 < 窗口 → 白丢一个扫描窗口；`startedAt` 早于窗口，说明「该开新一轮了」；
/// - 参照点在**未来**（另一进程时钟领先）：按「刚跑过」处理，宁可少扫一轮也不要两个进程
///   同时打上游。
pub(super) fn cycle_is_recent(started_at: i64, finished_at: i64, now: i64, window_ms: i64) -> bool {
    let reference = match (started_at > 0, finished_at > 0) {
        (true, true) => started_at.min(finished_at),
        (true, false) => started_at,
        (false, true) => finished_at,
        (false, false) => return false,
    };
    if reference > now {
        return true;
    }
    now.saturating_sub(reference) < window_ms.max(0)
}

/// 上一轮的收敛记录。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct CycleMark {
    pub(super) started_at: i64,
    pub(super) finished_at: i64,
    pub(super) processed: usize,
    pub(super) elapsed_ms: i64,
}

impl CycleMark {
    fn to_json(self) -> Value {
        json!({
            "startedAt": self.started_at,
            "finishedAt": self.finished_at,
            "processed": self.processed,
            "elapsedMs": self.elapsed_ms,
        })
    }

    fn from_json(value: &Value) -> Option<Self> {
        let mark = Self {
            started_at: value.get("startedAt").and_then(Value::as_i64).unwrap_or(0),
            finished_at: value.get("finishedAt").and_then(Value::as_i64).unwrap_or(0),
            processed: value
                .get("processed")
                .and_then(Value::as_u64)
                .and_then(|value| usize::try_from(value).ok())
                .unwrap_or(0),
            elapsed_ms: value.get("elapsedMs").and_then(Value::as_i64).unwrap_or(0),
        };
        (mark.started_at > 0 || mark.finished_at > 0).then_some(mark)
    }
}

/// 一个待重试账号的记录。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RetryEntry {
    /// 记这笔失败时账号的「上次续期时间」。
    ///
    /// 用来识别「这个账号已经在别处续期成功了」：账号库里的时间变了，条目就自动失效
    /// （改造前的 `contains` 用的是同一个判据）。
    pub(super) renewed_at: Option<i64>,
    /// 允许重试的时刻（`now >= retryAt` 才重试）。
    pub(super) retry_at: i64,
    /// 累计失败轮次（只用于观察，不参与调度）。
    pub(super) attempts: i64,
}

impl RetryEntry {
    fn to_json(self) -> Value {
        json!({
            "renewedAt": self.renewed_at,
            "retryAt": self.retry_at,
            "attempts": self.attempts,
        })
    }

    fn from_json(value: &Value) -> Option<Self> {
        let retry_at = value.get("retryAt").and_then(Value::as_i64)?;
        Some(Self {
            renewed_at: value.get("renewedAt").and_then(Value::as_i64),
            retry_at,
            attempts: value.get("attempts").and_then(Value::as_i64).unwrap_or(0),
        })
    }
}

/// 待重试账号表：键为 `"<variant>:<accountId>"`（与状态文件的 JSON 键逐字一致）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct RetryLedger(BTreeMap<String, RetryEntry>);

impl RetryLedger {
    /// 账号的重试键；没有稳定身份（`id` / `uid` 都缺）时返回 `None`。
    pub(super) fn key_of(account: &Value) -> Option<String> {
        account_identity(account).map(|id| format!("{}:{}", variant_of(account).as_str(), id))
    }

    /// 条目存在且「账号自上次续期后没有再被续期」（用于排序：失败账号下一轮优先）。
    pub(super) fn contains(&self, account: &Value) -> bool {
        let Some(key) = Self::key_of(account) else {
            return false;
        };
        self.0
            .get(&key)
            .is_some_and(|entry| entry.renewed_at == last_renewed_at(account))
    }

    /// 条目存在、账号没在别处续期，且已到重试时刻。
    ///
    /// 只有这里返回 `true` 才绕过「到期 / 分片」判据：`retryAt` 未到时不重试，
    /// 但账号若本来就到期了，仍会按正常判据进入本轮（不会被重试表锁住）。
    pub(super) fn ready(&self, account: &Value, now: i64) -> bool {
        let Some(key) = Self::key_of(account) else {
            return false;
        };
        self.0.get(&key).is_some_and(|entry| {
            entry.renewed_at == last_renewed_at(account) && now >= entry.retry_at
        })
    }

    /// 记一笔失败（`attempts` 累加；同一账号重复失败只保留最新时刻）。
    pub(super) fn add(&mut self, account: &Value, renewed_at: Option<i64>, now: i64) {
        let Some(key) = Self::key_of(account) else {
            return;
        };
        let attempts = self.0.get(&key).map_or(0, |entry| entry.attempts) + 1;
        self.0.insert(
            key,
            RetryEntry {
                renewed_at,
                retry_at: next_retry_at(now),
                attempts,
            },
        );
        self.trim_to_limit();
    }

    /// 账号续期成功（或已确认吊销）时移除条目。
    pub(super) fn remove(&mut self, account: &Value) {
        if let Some(key) = Self::key_of(account) {
            self.0.remove(&key);
        }
    }

    /// 丢弃已不在账号库里的条目（防止删号后条目永久占位）。
    pub(super) fn retain_known(&mut self, known: &HashSet<String>) {
        self.0.retain(|key, _| known.contains(key));
    }

    /// 条目上限裁剪：超出 [`RETRY_LIMIT`] 时按 `retryAt` 最早淘汰。
    fn trim_to_limit(&mut self) {
        if self.0.len() <= RETRY_LIMIT {
            return;
        }
        let mut order: Vec<(i64, String)> = self
            .0
            .iter()
            .map(|(key, entry)| (entry.retry_at, key.clone()))
            .collect();
        order.sort();
        for (_, key) in order.into_iter().take(self.0.len() - RETRY_LIMIT) {
            self.0.remove(&key);
        }
    }

    /// 条目数。生产路径不需要它（上限裁剪在 [`Self::trim_to_limit`] 内部完成），
    /// 只有用例拿它断言「上限 200」「删号清理」这类边界，因此编译期只在测试里存在。
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    fn to_json(&self) -> Value {
        let mut map = serde_json::Map::new();
        for (key, entry) in &self.0 {
            map.insert(key.clone(), entry.to_json());
        }
        Value::Object(map)
    }

    fn from_json(value: &Value) -> Self {
        let Some(map) = value.as_object() else {
            return Self::default();
        };
        let mut ledger = Self(
            map.iter()
                .filter_map(|(key, entry)| {
                    RetryEntry::from_json(entry).map(|entry| (key.clone(), entry))
                })
                .collect(),
        );
        ledger.trim_to_limit();
        ledger
    }
}

/// 状态文件的内存形态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct KeepaliveState {
    pub(super) last_cycle: Option<CycleMark>,
    pub(super) retries: RetryLedger,
}

impl KeepaliveState {
    /// 状态文件路径（`<store_dir>/keepalive-state.json`）。
    pub(super) fn path(root: &Path) -> PathBuf {
        root.join(KEEPALIVE_STATE_FILE)
    }

    /// 读状态：任何失败（文件不存在、权限、JSON 损坏、版本不认识）都降级为空状态。
    ///
    /// 空状态 = 「没有上一轮记录」= 照常扫描，这是唯一安全的降级方向。
    pub(super) fn load(root: &Path) -> Self {
        std::fs::read_to_string(Self::path(root))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .map(|value| Self::from_json(&value))
            .unwrap_or_default()
    }

    /// 写状态：原子写；失败只返回错误，由调用方决定是否记日志（不影响本轮结果）。
    pub(super) fn store(&self, root: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(root)?;
        let content = serde_json::to_string_pretty(&self.to_json()).unwrap_or_default();
        atomic_write(&Self::path(root), &content)
    }

    /// 上一轮是否「刚跑过」：为 `true` 时本轮整轮跳过（不扫库、不发请求、不写 error_log）。
    pub(super) fn blocks_new_cycle(&self, now: i64) -> bool {
        let Some(cycle) = self.last_cycle else {
            return false;
        };
        // 本进程刚写完的轮次不算重复（同一进程的节奏由宿主 tick 控制）。
        let local = LOCAL_LAST_FINISHED_AT.load(Ordering::SeqCst);
        if local > 0 && cycle.finished_at == local {
            return false;
        }
        cycle_is_recent(
            cycle.started_at,
            cycle.finished_at,
            now,
            recent_cycle_window_ms(),
        )
    }

    /// 记下本进程刚写完的 `finishedAt`（供下一次 [`Self::blocks_new_cycle`] 识别）。
    pub(super) fn remember_local_finish(finished_at: i64) {
        LOCAL_LAST_FINISHED_AT.store(finished_at, Ordering::SeqCst);
    }

    fn to_json(&self) -> Value {
        json!({
            "version": STATE_VERSION,
            "lastCycle": self
                .last_cycle
                .unwrap_or_default()
                .to_json(),
            "retries": self.retries.to_json(),
        })
    }

    fn from_json(value: &Value) -> Self {
        // 版本比本实现新：形状可能已变，按空状态处理（下一轮会整份覆盖）。
        let version = value
            .get("version")
            .and_then(Value::as_i64)
            .unwrap_or(STATE_VERSION);
        if version > STATE_VERSION {
            return Self::default();
        }
        Self {
            last_cycle: value.get("lastCycle").and_then(CycleMark::from_json),
            retries: value
                .get("retries")
                .map(RetryLedger::from_json)
                .unwrap_or_default(),
        }
    }
}

/// 后台保活状态的**只读**快照（Q15）。
///
/// 字段刻意是**扁平原始值**（不拼文案、不换算小时数）：文案与单位在前端
/// （`src/pages/settings/keepalive-state.ts`）里做，core 只负责「读盘 + 这东西有多旧」。
///
/// # 只读保证
///
/// 只由 [`snapshot`] 产出，后者仅做一次 `read_to_string`（[`KeepaliveState::load`]）与原子读，
/// **不跑轮次、不取锁、不写盘、不发任何请求**。调用它前后 `keepalive-state.json`
/// 逐字节不变（用例 `snapshot_is_read_only_and_reports_the_last_cycle` 断言）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StateSnapshot {
    /// 是否有一轮完成记录（文件不存在 / 损坏 / 从未跑过都是 `false`）。
    pub(crate) has_cycle: bool,
    pub(crate) started_at: i64,
    /// `<= 0` = 记录里没有完成时间（半截写入）：前端不得据此算「多久没跑」。
    pub(crate) finished_at: i64,
    pub(crate) processed: usize,
    pub(crate) elapsed_ms: i64,
    /// `now - finishedAt` 的**饱和**毫秒数；未来时间（时钟回拨 / 另一进程时钟领先）一律 clamp 到 0。
    pub(crate) age_ms: i64,
    /// 待重试账号数（上一轮失败、等下一轮再试的条目数）。
    pub(crate) retries: usize,
    /// 上一轮是否由**本进程**写入。`false` + `age_ms` 很小 = 由另一个进程在跑。
    pub(crate) running_in_this_process: bool,
    /// 扫描间隔（毫秒）：前端据它算「2× 间隔」的健康阈值，不写死 15 分钟。
    pub(crate) scan_interval_ms: i64,
}

/// 读一份只读快照；`now` 可注入，单测直接断言时钟回拨 / 未来时间 / 无文件三种边界。
///
/// 「上一轮是不是我写的」用 [`LOCAL_LAST_FINISHED_AT`] 比对 `finishedAt`：桌面端与 server
/// 都可能跑后台轮次，只有状态文件能回答「谁在跑」。判「本进程活着」会把
/// 「WebUI/Docker 在跑、桌面端没开」误报成「没在保活」——正是 Q15 要澄清的那条。
pub(crate) fn snapshot(root: &Path, now: i64) -> StateSnapshot {
    let state = KeepaliveState::load(root);
    let local_finished_at = LOCAL_LAST_FINISHED_AT.load(Ordering::SeqCst);
    let Some(cycle) = state.last_cycle else {
        return StateSnapshot {
            retries: state.retries.0.len(),
            scan_interval_ms: scan_interval_ms(),
            ..StateSnapshot::default()
        };
    };
    StateSnapshot {
        has_cycle: true,
        started_at: cycle.started_at,
        finished_at: cycle.finished_at,
        processed: cycle.processed,
        elapsed_ms: cycle.elapsed_ms,
        // 未来时间绝不能算出负数：前端会把负数读成「刚跑过」，也会把 i64 溢出读成天文数字。
        age_ms: if cycle.finished_at > 0 {
            now.saturating_sub(cycle.finished_at).max(0)
        } else {
            0
        },
        retries: state.retries.0.len(),
        running_in_this_process: local_finished_at > 0 && cycle.finished_at == local_finished_at,
        scan_interval_ms: scan_interval_ms(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: i64 = 1_765_000_000_000;

    fn account(id: &str, refreshed_at: Option<i64>) -> Value {
        json!({"id": id, "variant": "cn", "refreshedAt": refreshed_at})
    }

    fn temp_root(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "workbuddy-shift-keepalive-state-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).expect("创建临时目录");
        dir
    }

    /// 窗口 = 间隔 × 0.8 = 12 分钟；边界两侧都要能断言。
    #[test]
    fn recent_cycle_window_is_eighty_percent_of_the_scan_interval() {
        assert_eq!(scan_interval_ms(), 15 * 60 * 1000);
        assert_eq!(recent_cycle_window_ms(), 12 * 60 * 1000);
        let window = recent_cycle_window_ms();

        // 刚跑完（0 秒 / 11 分 59 秒）：重复。
        assert!(cycle_is_recent(NOW, NOW, NOW, window));
        assert!(cycle_is_recent(NOW, NOW + 3_000, NOW + 719_000, window));
        // 满 12 分钟：不再重复（宿主的下一 tick 必须能跑起来）。
        assert!(!cycle_is_recent(NOW, NOW + 3_000, NOW + 720_000, window));
        // 完全没有记录：不重复。
        assert!(!cycle_is_recent(0, 0, NOW, window));
    }

    /// 长轮次（跑了 10 分钟）：下一个 tick 不能被误判为重复。
    ///
    /// 这正是清单风险里点出的口径分歧——只看 `finishedAt` 会在「跑完 5 分钟后」的 tick 上
    /// 白丢一轮；`startedAt` 已经超过窗口，说明该开新一轮。
    #[test]
    fn long_cycle_does_not_block_the_next_tick() {
        let window = recent_cycle_window_ms();
        let started = NOW;
        let finished = NOW + 10 * 60 * 1000; // 一轮跑了 10 分钟
        assert!(cycle_is_recent(
            started,
            finished,
            finished + 60_000,
            window
        ));
        assert!(!cycle_is_recent(
            started,
            finished,
            started + 15 * 60 * 1000,
            window
        ));
    }

    /// 另一进程时钟领先（`finishedAt` 在「未来」）：按刚跑过处理，宁可少扫一轮。
    #[test]
    fn future_timestamp_counts_as_recent() {
        let window = recent_cycle_window_ms();
        assert!(cycle_is_recent(NOW + 60_000, NOW + 60_000, NOW, window));
    }

    #[test]
    fn state_round_trips_through_disk() {
        let root = temp_root("round-trip");
        let mut state = KeepaliveState {
            last_cycle: Some(CycleMark {
                started_at: NOW,
                finished_at: NOW + 1_500,
                processed: 3,
                elapsed_ms: 1_500,
            }),
            retries: RetryLedger::default(),
        };
        state
            .retries
            .add(&account("acc-1", Some(NOW - 1_000)), Some(NOW - 1_000), NOW);
        state.store(&root).expect("写状态");

        let raw: Value = serde_json::from_str(
            &std::fs::read_to_string(KeepaliveState::path(&root)).expect("读状态"),
        )
        .expect("解析状态");
        assert_eq!(raw["version"], json!(1));
        assert_eq!(raw["lastCycle"]["processed"], json!(3));
        assert_eq!(
            raw["retries"]["cn:acc-1"]["retryAt"],
            json!(next_retry_at(NOW))
        );
        assert_eq!(raw["retries"]["cn:acc-1"]["attempts"], json!(1));

        let loaded = KeepaliveState::load(&root);
        assert_eq!(loaded, state, "落盘再读回必须逐字段一致");
    }

    /// 文件损坏 / 被删除：降级为空状态，不 panic、不拒跑。
    #[test]
    fn corrupt_or_missing_state_degrades_to_empty() {
        let root = temp_root("corrupt");
        // 文件不存在。
        assert_eq!(KeepaliveState::load(&root), KeepaliveState::default());
        // 写坏（半截 JSON）。
        std::fs::write(
            KeepaliveState::path(&root),
            "{\"version\": 1, \"lastCycle\": {",
        )
        .expect("写坏文件");
        assert_eq!(KeepaliveState::load(&root), KeepaliveState::default());
        // 不是 JSON 对象。
        std::fs::write(KeepaliveState::path(&root), "[1, 2, 3]").expect("写数组");
        let state = KeepaliveState::load(&root);
        assert_eq!(state, KeepaliveState::default());
        assert!(!state.blocks_new_cycle(NOW), "空状态必须允许本轮扫描");
        // 版本比本实现新：同样按空状态处理（下一轮整份覆盖）。
        std::fs::write(
            KeepaliveState::path(&root),
            json!({"version": 2, "lastCycle": {"startedAt": NOW, "finishedAt": NOW}}).to_string(),
        )
        .expect("写高版本文件");
        assert_eq!(KeepaliveState::load(&root), KeepaliveState::default());
    }

    /// 条目上限 200：超出按 `retryAt` 最早淘汰。
    #[test]
    fn retries_are_capped_at_two_hundred_and_evict_the_oldest() {
        let mut ledger = RetryLedger::default();
        for index in 0..(RETRY_LIMIT + 5) {
            // `retryAt` 随序号递增：最早的条目是序号最小的那些。
            ledger.add(
                &account(&format!("acc-{index:03}"), Some(index as i64)),
                Some(index as i64),
                NOW + index as i64,
            );
            assert!(ledger.len() <= RETRY_LIMIT, "任何时刻都不得超过上限");
        }
        assert_eq!(ledger.len(), RETRY_LIMIT);
        assert!(
            !ledger.contains(&account("acc-000", Some(0))),
            "最早的条目必须被淘汰"
        );
        assert!(
            !ledger.contains(&account("acc-004", Some(4))),
            "最早的条目必须被淘汰"
        );
        assert!(
            ledger.contains(&account("acc-005", Some(5))),
            "第 6 个起的条目保留"
        );
        assert!(ledger.contains(&account(
            &format!("acc-{RETRY_LIMIT:03}"),
            Some(RETRY_LIMIT as i64)
        )));
    }

    /// `retryAt` 未到不重试；到了才重试；账号在别处续期成功后条目自动失效。
    #[test]
    fn retry_is_gated_by_retry_at_and_by_renewed_at() {
        let mut ledger = RetryLedger::default();
        let failed = account("acc-fail", Some(NOW - 1_000));
        ledger.add(&failed, Some(NOW - 1_000), NOW);

        assert!(ledger.contains(&failed), "失败账号下一轮优先");
        assert!(!ledger.ready(&failed, NOW), "retryAt 未到不重试");
        assert!(ledger.ready(&failed, next_retry_at(NOW)), "到点后重试");

        // 账号在别处被续期（refreshedAt 变了）：条目失效，不再占用优先级。
        let renewed_elsewhere = account("acc-fail", Some(NOW + 5_000));
        assert!(!ledger.contains(&renewed_elsewhere));
        assert!(!ledger.ready(&renewed_elsewhere, NOW + 10 * 60 * 1000));

        // 成功 / 吊销后移除条目。
        ledger.remove(&failed);
        assert_eq!(ledger.len(), 0);
    }

    /// 账号被删除后条目不得永久占位。
    #[test]
    fn retain_known_drops_deleted_accounts() {
        let mut ledger = RetryLedger::default();
        ledger.add(&account("acc-keep", Some(1)), Some(1), NOW);
        ledger.add(&account("acc-gone", Some(1)), Some(1), NOW);
        let mut known = HashSet::new();
        known.insert("cn:acc-keep".to_string());
        ledger.retain_known(&known);
        assert_eq!(ledger.len(), 1);
        assert!(ledger.contains(&account("acc-keep", Some(1))));
    }

    /// Q15：快照必须**只读**——调用前后状态文件逐字节不变，且内容能如实回答三个问题
    /// （有没有轮次 / 多久以前 / 是不是本进程跑的）。
    ///
    /// 只读是契约的一部分：WebUI 与桌面端都会定时轮询这个接口，任何「顺手写一下」的
    /// 实现都会把 `lastCycle` 的观察窗口搅乱，甚至把后台轮次挤到下一轮。
    #[test]
    fn snapshot_is_read_only_and_reports_the_last_cycle() {
        let root = temp_root("snapshot-read-only");
        let finished_at = NOW - 90_000;
        let mut state = KeepaliveState {
            last_cycle: Some(CycleMark {
                started_at: finished_at - 2_000,
                finished_at,
                processed: 4,
                elapsed_ms: 2_000,
            }),
            retries: RetryLedger::default(),
        };
        state.retries.add(
            &account("acc-1", Some(NOW - 10_000)),
            Some(NOW - 10_000),
            NOW,
        );
        state.store(&root).expect("写状态");

        let path = KeepaliveState::path(&root);
        let before = std::fs::read_to_string(&path).expect("读状态");
        let first = snapshot(&root, NOW);
        let second = snapshot(&root, NOW);
        let after = std::fs::read_to_string(&path).expect("读状态");

        assert_eq!(before, after, "快照不得改状态文件（连一个字节都不行）");
        assert_eq!(first, second, "同一时刻两次调用的结果必须逐字段一致");
        assert!(first.has_cycle);
        assert_eq!(first.age_ms, 90_000, "age = now - finishedAt");
        assert_eq!(first.processed, 4);
        assert_eq!(first.retries, 1, "待重试条目数如实上报");
        assert_eq!(first.scan_interval_ms, 15 * 60 * 1000);
        assert!(
            !first.running_in_this_process,
            "写状态的是另一份「进程」（本进程没记过这个 finishedAt）"
        );

        // 本进程刚写完这一轮：同一个 finishedAt → 判为本进程在跑。
        KeepaliveState::remember_local_finish(finished_at);
        assert!(snapshot(&root, NOW).running_in_this_process);
        // 复原进程级原子量，避免影响同文件里的其它用例（本 crate 的测试按 --test-threads=1 跑）。
        KeepaliveState::remember_local_finish(0);
        assert!(!snapshot(&root, NOW).running_in_this_process);
    }

    /// Q15：无状态文件 / 时钟回拨 / 半截记录都不能崩，也不能算出负数或天文数字。
    #[test]
    fn snapshot_clamps_future_and_missing_timestamps() {
        let root = temp_root("snapshot-clamp");
        // 文件不存在：空快照，前端据此显示「暂无轮次记录」。
        let empty = snapshot(&root, NOW);
        assert_eq!(
            empty,
            StateSnapshot {
                retries: 0,
                scan_interval_ms: 15 * 60 * 1000,
                ..StateSnapshot::default()
            }
        );
        assert!(!empty.has_cycle);

        // 另一进程时钟领先 10 分钟（`finishedAt` 在「未来」）：clamp 到 0，不是负数。
        std::fs::write(
            KeepaliveState::path(&root),
            json!({"version": 1, "lastCycle": {"startedAt": NOW, "finishedAt": NOW + 600_000, "processed": 2, "elapsedMs": 10}})
                .to_string(),
        )
        .expect("写未来时间");
        let future = snapshot(&root, NOW);
        assert!(future.has_cycle);
        assert_eq!(future.age_ms, 0, "未来时间不得算出负的 age");

        // 半截记录（只有 startedAt，没有 finishedAt）：has_cycle 为真但 age 记 0，
        // 前端不得据 `finishedAt = 0` 算出「已 500000 小时未运行」。
        std::fs::write(
            KeepaliveState::path(&root),
            json!({"version": 1, "lastCycle": {"startedAt": NOW, "finishedAt": 0}}).to_string(),
        )
        .expect("写半截记录");
        let partial = snapshot(&root, NOW);
        assert!(partial.has_cycle);
        assert_eq!(partial.finished_at, 0);
        assert_eq!(partial.age_ms, 0);

        // 损坏文件：降级为空快照，不 panic。
        std::fs::write(
            KeepaliveState::path(&root),
            "{\"version\": 1, \"lastCycle\": {",
        )
        .expect("写坏文件");
        assert!(!snapshot(&root, NOW).has_cycle);
    }

    /// 同一账号连续失败：`attempts` 累加、`retryAt` 顺延（不做退避阶梯，只是一轮一次）。
    #[test]
    fn repeated_failures_bump_attempts_without_backoff() {
        let mut ledger = RetryLedger::default();
        let failed = account("acc-repeat", Some(7));
        ledger.add(&failed, Some(7), NOW);
        ledger.add(&failed, Some(7), NOW + scan_interval_ms());
        let raw = ledger.to_json();
        assert_eq!(raw["cn:acc-repeat"]["attempts"], json!(2));
        assert_eq!(
            raw["cn:acc-repeat"]["retryAt"],
            json!(next_retry_at(NOW + scan_interval_ms())),
            "只有「下一轮再试」，不引入 2×/4× 阶梯"
        );
    }
}

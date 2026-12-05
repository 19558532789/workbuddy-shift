//! 计划与手动保活共用的逐账号轮次，由宿主按扫描间隔（15 分钟）调用。
//!
//! # 两个入口的区别
//!
//! - [`run_keepalive_cycle`]：后台轮次。受「到期 / 闲置 / 分片 / 启停」四个判据约束，
//!   并且读写跨进程状态文件（[`retry`]）：上一轮刚跑过就整轮静默跳过，失败账号落盘重试。
//! - [`run_keepalive_now`]：手动「立即保活」。用户显式意图，绕过时间判据，**不读也不写**
//!   跨进程状态（否则一次手动触发会把后台轮次挤到下一轮）。
//!
//! # 为什么 tick 是 15 分钟（Q1）
//!
//! 扫描节奏曾经是 1 小时常量，用户把「续期间隔」调到下限 1 小时时实际要 1–2 小时才轮到。
//! 15 分钟来自 `config::KEEPALIVE_SCAN_INTERVAL`（**唯一取值来源**，两个宿主与这里的
//! 重复轮次窗口都引用它），并配套三件事：抢不到 `keepalive.lock` 静默跳过、
//! 空轮不写 `error_log`、跨进程「刚跑过」窗口（[`retry::recent_cycle_window_ms`]）。

use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use crate::modules::account::{account_display_name, load_accounts, variant_of};
use crate::modules::config::{load_checkin_config, now_ms, store_dir, RunFlagGuard};
use crate::modules::refresh_audit::RefreshTrigger;
use crate::modules::session_link::{try_lock_file, FileLock, LockError};
use crate::modules::variant::WbVariant;

use super::{
    has_confirmed_revocation, has_envelope_credential, has_relogin_marker, is_at_rest_temp,
    refresh_account_token_with_trigger, refresh_outcome, REFRESH_OUTCOME_ACTIVE_CLIENT,
    REFRESH_OUTCOME_ADOPTED, REFRESH_OUTCOME_KEPT_PLAINTEXT, REFRESH_OUTCOME_PERSIST_FAILED,
    REFRESH_OUTCOME_SKIPPED_AT_REST, REFRESH_OUTCOME_SKIPPED_CREDENTIAL_LOCK,
    REFRESH_OUTCOME_SKIPPED_ENCRYPTED, REFRESH_OUTCOME_SKIPPED_LIVE_UNREADABLE,
};

pub(super) mod policy;
mod retry;
pub use crate::modules::config::KEEPALIVE_SCAN_INTERVAL;
use policy::{
    fnv1a_64, keepalive_account_delay_ms, keepalive_account_excluded, keepalive_is_due,
    keepalive_overdue_accounts, keepalive_seed, keepalive_shard_key, keepalive_should_process,
    keepalive_user_disabled, keepalive_wait,
};
use retry::{CycleMark, KeepaliveState, RetryLedger};

/// 旧名字：`refresh.rs` 的 `pub use` 仍导出它（该文件这一轮由 Q19/Q24 的同事负责）。
///
/// 值与 [`KEEPALIVE_SCAN_INTERVAL`] **是同一个常量**，不存在第二份数字。两个宿主已经改为
/// 直接用 `modules::config::KEEPALIVE_SCAN_INTERVAL`；下次改 `refresh.rs` 时把这条别名和
/// 它的 `pub use` 一起删掉即可。
pub const KEEPALIVE_INTERVAL: Duration = KEEPALIVE_SCAN_INTERVAL;

pub(super) const KEEPALIVE_LOCK_FILE: &str = "keepalive.lock";
static KEEPALIVE_RUNNING: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy)]
enum Conclusion {
    Processed(&'static str),
    Skipped(&'static str),
}

impl Conclusion {
    fn retry_next_cycle(self) -> bool {
        matches!(
            self,
            Self::Skipped("lock_busy" | "temp_failed" | "persist_failed")
        )
    }

    fn from_refresh(account: &Value) -> Self {
        match refresh_outcome(account) {
            Some(REFRESH_OUTCOME_SKIPPED_CREDENTIAL_LOCK) => Self::Skipped("lock_busy"),
            Some(REFRESH_OUTCOME_SKIPPED_ENCRYPTED) if !has_envelope_credential(account) => {
                Self::Skipped("official_client")
            }
            Some(REFRESH_OUTCOME_SKIPPED_ENCRYPTED) => Self::Skipped("envelope"),
            Some(REFRESH_OUTCOME_SKIPPED_LIVE_UNREADABLE) => Self::Skipped("live_unreadable"),
            Some(REFRESH_OUTCOME_KEPT_PLAINTEXT) => Self::Skipped("official_client"),
            Some(REFRESH_OUTCOME_SKIPPED_AT_REST) => Self::Skipped("at_rest"),
            // Q23：账号正被官方客户端使用 —— 本轮 0 请求、0 写入，结论单列一档，
            // 便于结果面板与日志区分「因为激活态跳过」和「因为其它原因跳过」。
            Some(REFRESH_OUTCOME_ACTIVE_CLIENT) => Self::Skipped("active_client"),
            _ if has_relogin_marker(account) => Self::Skipped("revoked"),
            Some(REFRESH_OUTCOME_PERSIST_FAILED) => Self::Skipped("persist_failed"),
            Some(REFRESH_OUTCOME_ADOPTED) => Self::Processed("adopted"),
            _ if account.get("refresh_failed_at").is_some_and(Value::is_i64) => {
                Self::Skipped("temp_failed")
            }
            _ => Self::Processed("refreshed"),
        }
    }

    fn row(self, account: &Value, number: usize) -> Value {
        let mut row = json!({
            "account": number,
            "accountId": account.get("id").and_then(Value::as_str),
        });
        match self {
            Self::Processed(outcome) => {
                row["status"] = json!("processed");
                row["outcome"] = json!(outcome);
            }
            Self::Skipped(reason) => {
                row["status"] = json!("skipped");
                row["reason"] = json!(reason);
            }
        }
        row
    }

    fn legacy_result(self, account: &Value) -> Value {
        let status = match self {
            Self::Processed("adopted") => "adopted",
            Self::Processed(_) => "ok",
            Self::Skipped("revoked") => "failed",
            Self::Skipped("temp_failed" | "persist_failed") => "temporary_failed",
            Self::Skipped("official_client")
                if refresh_outcome(account) == Some(REFRESH_OUTCOME_KEPT_PLAINTEXT) =>
            {
                "kept_plaintext"
            }
            Self::Skipped(_) => "skipped",
        };
        json!({"email": account_display_name(account), "status": status})
    }
}

fn keepalive_skip_reason(
    account: &Value,
    cfg: &Value,
    now: i64,
    manual: bool,
    retry: bool,
) -> Option<&'static str> {
    if !manual && keepalive_user_disabled(cfg) {
        Some("user_disabled")
    } else if keepalive_account_excluded(account, cfg) {
        // Q5：排除是用户对这个账号的**显式意图**，手动轮次也遵守（与「关闭保活」不同：
        // 那个是全局开关，用户点「立即保活」就是要求绕过它一次）。账号卡片上的单账号
        // 「立即续期」走的是另一条路径（`refresh_account_token`），不经过这里，因此永远
        // 不受本名单限制——用户点某个账号就是显式要求续它。
        //
        // 放在 `at_rest` / `revoked` 之前：被排除的账号本轮不会被碰，报「临时解密副本」
        // 之类的中间态只会让用户以为「再等等就会续」，而实际上它永远不会。
        Some("excluded")
    } else if is_at_rest_temp(account) {
        Some("at_rest")
    } else if has_relogin_marker(account) {
        Some("revoked")
    } else if manual {
        (!has_envelope_credential(account) && !has_refresh_token(account))
            .then_some("missing_refresh_token")
    } else if retry {
        None
    } else if !keepalive_is_due(account, cfg, now) {
        Some("not_due")
    } else if !keepalive_should_process(account, cfg, now) {
        Some("shard")
    } else {
        None
    }
}

fn has_refresh_token(account: &Value) -> bool {
    account
        .get("refresh_token")
        .and_then(Value::as_str)
        .is_some_and(|token| !token.trim().is_empty())
}

#[derive(Default)]
struct KeepaliveReport {
    /// 本轮的作用范围：`None` = 全量账号库，`Some` = 只处理该档位（Q19 手动续期）。
    ///
    /// 只用于结果与日志标注，**不参与**跳过判定：范围过滤在取候选快照时一次做完，
    /// 免得「算完再过滤」把 `candidates` / `skipped` 的计数口径搞成两套。
    variant: Option<WbVariant>,
    candidates: usize,
    /// 真正发出去的续期请求数（`candidates` 是「本轮判定该处理」的数量，两者可能不等：
    /// 抢不到轮次锁时 `candidates > 0` 但 `requests == 0`）。
    requests: usize,
    processed: usize,
    skipped: BTreeMap<&'static str, usize>,
    accounts: Vec<Value>,
    refreshed: Vec<Value>,
}

impl KeepaliveReport {
    fn record(&mut self, account: &Value, number: usize, result: Conclusion) {
        match result {
            Conclusion::Processed(_) => self.processed += 1,
            Conclusion::Skipped(reason) => *self.skipped.entry(reason).or_default() += 1,
        }
        self.accounts.push(result.row(account, number));
    }

    fn finish(mut self, started: Instant, cfg: &Value, manual: bool) -> Value {
        let checked = self.accounts.len();
        let skipped_total: usize = self.skipped.values().sum();
        let needs_relogin = self.skipped.get("revoked").copied().unwrap_or(0);
        let failed: usize = ["temp_failed", "persist_failed"]
            .iter()
            .filter_map(|reason| self.skipped.get(reason))
            .sum();
        let elapsed_ms = started.elapsed().as_millis();
        // 手动轮次的作用范围要能从日志里读出来：后台 `checked=12` 与手动 `checked=11`
        // 的差异是**预期**（后台全量、手动跟随界面档位），不写 scope 会被当成漏刷。
        let scope = self.variant.map(WbVariant::as_str).unwrap_or("all");
        // Q1：15 分钟粒度下「空轮」与「抢不到轮次锁」都不得写日志，否则每 15 分钟 × 2 进程
        // 会产生大量噪声，把真正需要排查的失败淹掉。只有真的发过请求的轮次才留一行。
        if self.requests > 0 {
            crate::modules::error_log::record(
                "backend",
                if manual {
                    "手动保活轮次完成"
                } else {
                    "后台保活轮次完成"
                },
                &format!(
                    "checked={checked} candidates={} requests={} processed={} skipped={skipped_total} skipped_by_reason={} scope={scope} elapsed_ms={elapsed_ms} pid={}",
                    self.candidates,
                    self.requests,
                    self.processed,
                    json!(self.skipped),
                    std::process::id()
                ),
            );
        }
        let overdue_accounts = keepalive_overdue_accounts(&load_accounts(), cfg, now_ms());
        self.accounts.sort_by_key(|row| row["account"].as_u64());
        json!({
            "checked": checked,
            "candidates": self.candidates,
            "processed": self.processed,
            "successful": self.processed,
            "needsRelogin": needs_relogin,
            "failed": failed,
            "skippedTotal": skipped_total,
            "skipped": self.skipped,
            "elapsedMs": elapsed_ms,
            // `null` = 全量（旧调用方）；`"cn"` / `"ai"` = 本次只作用该档位。
            // 前端据此在结果面板标题写清范围，不靠「行数对不对」反推。
            "variant": self.variant.map(WbVariant::as_str),
            "overdueAccounts": overdue_accounts,
            "accounts": self.accounts,
            "refreshed": self.refreshed,
        })
    }
}

/// 「上一轮刚跑过」的整轮结论（Q6）。
///
/// 形状与正常轮次一致（前端 / 托盘不必区分），差别只有 `skipped: {"recent_cycle": 1}`：
/// 不扫库（`accounts` 为空）、不发请求、不写 `error_log`。`overdueAccounts` 也留空——
/// 提醒的去重键在通知存档里，跳过的这一轮不该重复提醒，也不该把上一轮的提醒清掉。
fn recent_cycle_summary(started: Instant) -> Value {
    json!({
        "checked": 0,
        "candidates": 0,
        "processed": 0,
        "successful": 0,
        "needsRelogin": 0,
        "failed": 0,
        "skippedTotal": 1,
        "skipped": {"recent_cycle": 1},
        "elapsedMs": started.elapsed().as_millis(),
        "variant": null,
        "overdueAccounts": [],
        "accounts": [],
        "refreshed": [],
    })
}

/// 启动时和之后每个扫描间隔（15 分钟）执行，按到期和距上次续期的时间筛选账号。
pub async fn run_keepalive_cycle() -> Value {
    // 后台保活**永远全量**（用户已拍板）：档位是界面概念，保活是「账号还活着」的事。
    run_keepalive_cycle_at(false, now_ms(), None).await
}

/// 按账号串行续期，绕过后台保活的时间窗、分片和启停设置。
///
/// `variant` 是**可选**作用范围，缺省行为与改造前逐字一致：
/// - `None` = 全量账号库（旧调用方、CLI、任何未升级的入口）；
/// - `Some(v)` = 只处理该档位的账号，供账号页「续期当前档位」使用（Q19：
///   按钮并排摆放但范围不同，手动入口必须跟随用户看得见的列表）。
pub async fn run_keepalive_now(variant: Option<WbVariant>) -> Value {
    run_keepalive_cycle_at(true, now_ms(), variant).await
}

fn try_cycle_lock(
    root: &Path,
    guard: Option<&RunFlagGuard<'_>>,
    enabled: bool,
) -> Result<Option<FileLock>, &'static str> {
    if !enabled {
        return Ok(None);
    }
    if guard.is_none() {
        return Err("lock_busy");
    }
    try_lock_file(&root.join("locks").join(KEEPALIVE_LOCK_FILE))
        .map(Some)
        .map_err(|error| match error {
            LockError::Busy => "lock_busy",
            LockError::Unavailable(_) => "lock_unavailable",
        })
}

pub(super) async fn run_keepalive_cycle_at(
    manual: bool,
    now: i64,
    variant: Option<WbVariant>,
) -> Value {
    let started = Instant::now();
    let cfg = load_checkin_config();
    let root = store_dir();
    let guard = RunFlagGuard::try_acquire(&KEEPALIVE_RUNNING);
    // 先尝试轮次锁，再取候选快照。接棒的一方会看到上一轮写入的 refreshedAt。
    let cycle_lock = try_cycle_lock(
        &root,
        guard.as_ref(),
        manual || !keepalive_user_disabled(&cfg),
    );
    let trigger = if manual {
        RefreshTrigger::Manual
    } else {
        RefreshTrigger::Keepalive
    };
    let track_state = !manual && guard.is_some() && cycle_lock.is_ok();
    // 跨进程状态只在「后台轮次 + 真的拿到轮次锁」时读写：手动轮次是用户显式意图，
    // 既不读「上一轮刚跑过」，也不推进 `finishedAt`（否则会把后台轮次挤到下一轮）。
    let state = if track_state {
        KeepaliveState::load(&root)
    } else {
        KeepaliveState::default()
    };
    if track_state && state.blocks_new_cycle(now) {
        // Q6：另一个进程刚跑过——整轮静默跳过，连库都不扫，更不写 error_log。
        drop(cycle_lock);
        return recent_cycle_summary(started);
    }
    let pending = state.retries;
    // 作用范围在**取快照时**一次过滤（与 `checkin::run_checkin_all` 同一口径）：
    // 序号 `account` 也随之按过滤后的列表重新编号，明细行数与标题计数才自洽。
    let mut accounts: Vec<_> = load_accounts()
        .into_iter()
        .filter(|account| variant.is_none_or(|scope| variant_of(account) == scope))
        .enumerate()
        .collect();
    // 被切号或其它刷新挡住的账号下一轮优先，跨分片日也不会重新排到下一次。
    accounts.sort_by_key(|(_, account)| !pending.contains(account));
    // `retries` 只保留仍在账号库里的条目：删号后不得永久占位。
    let known: HashSet<String> = accounts
        .iter()
        .filter_map(|(_, account)| RetryLedger::key_of(account))
        .collect();
    let mut report = KeepaliveReport {
        variant,
        ..KeepaliveReport::default()
    };
    let mut next_retries = pending;
    let mut delayed_between_accounts = false;

    for (index, account) in accounts {
        let number = index + 1;
        // 重试表里的账号**到点才**绕过「到期 / 分片」判据；`retryAt` 未到时不重试，
        // 但账号若本来就到期了，仍按正常判据进本轮（不会被重试表锁住）。
        let retry_ready = track_state && next_retries.ready(&account, now);
        if let Some(reason) = keepalive_skip_reason(&account, &cfg, now, manual, retry_ready) {
            report.record(&account, number, Conclusion::Skipped(reason));
            continue;
        }
        report.candidates += 1;
        if let Err(reason) = &cycle_lock {
            report.record(&account, number, Conclusion::Skipped(reason));
            continue;
        }

        // 第一条续期启动即发起。其后的后台请求保留账号间抖动（区间来自配置，Q20）。
        if !manual && !has_envelope_credential(&account) && has_refresh_token(&account) {
            if delayed_between_accounts {
                let seed = keepalive_seed(fnv1a_64(&keepalive_shard_key(&account)));
                keepalive_wait(keepalive_account_delay_ms(&cfg, seed)).await;
            }
            delayed_between_accounts = true;
        }
        // 落盘失败时返回值可能带内存中的新时间。下一轮拿盘上时间匹配，
        // 因此记请求前的时间，识别在别处已成功续期的账号。
        let renewed_at = policy::last_renewed_at(&account);
        report.requests += 1;
        let fresh = refresh_account_token_with_trigger(account, trigger).await;
        let conclusion = Conclusion::from_refresh(&fresh);
        // Q24：已确认吊销（12153 / invalid_grant）的账号**不入重试表**。
        // 入表等于承诺「下一轮再试一次」，而这个结论永远不会变；成功的账号则把旧条目清掉。
        if track_state {
            if has_confirmed_revocation(&fresh) || matches!(conclusion, Conclusion::Processed(_)) {
                next_retries.remove(&fresh);
            } else if conclusion.retry_next_cycle() {
                next_retries.add(&fresh, renewed_at, now);
            }
        }
        report.record(&fresh, number, conclusion);
        if !manual {
            report.refreshed.push(conclusion.legacy_result(&fresh));
        }
    }

    let summary = report.finish(started, &cfg, manual);
    if track_state {
        next_retries.retain_known(&known);
        let elapsed_ms = summary
            .get("elapsedMs")
            .and_then(Value::as_i64)
            .unwrap_or_default();
        let processed = summary
            .get("processed")
            .and_then(Value::as_u64)
            .and_then(|value| usize::try_from(value).ok())
            .unwrap_or_default();
        let finished_at = now.saturating_add(elapsed_ms);
        let state = KeepaliveState {
            last_cycle: Some(CycleMark {
                started_at: now,
                finished_at,
                processed,
                elapsed_ms,
            }),
            retries: next_retries,
        };
        match state.store(&root) {
            Ok(()) => KeepaliveState::remember_local_finish(finished_at),
            // 状态文件是优化不是事实源：写不进去只影响「下一轮会不会重复扫」，
            // 保活本身照常（本轮结果已经在 summary 里）。留一行日志便于排查磁盘/权限。
            Err(error) => crate::modules::error_log::record(
                "backend",
                "保活轮次状态写入失败",
                &error.to_string(),
            ),
        }
    }
    drop(cycle_lock);
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Q1：两个宿主的循环、core 的重复轮次窗口必须是**同一个常量**。
    ///
    /// 这条规则唯一可被破坏的方式，是有人在某个宿主里写下 `Duration::from_secs(60 * 60)`
    /// 之类的字面量——只断言常量值发现不了，所以这里直接读宿主源码断言「引用了共享常量」。
    /// 找不到宿主源码（单独拷贝 crate、发布 tarball）时跳过源码断言，常量值断言仍生效。
    #[test]
    fn hosts_share_the_same_scan_interval_constant() {
        assert_eq!(KEEPALIVE_SCAN_INTERVAL, Duration::from_secs(15 * 60));
        assert_eq!(
            KEEPALIVE_INTERVAL, KEEPALIVE_SCAN_INTERVAL,
            "旧名字（KEEPALIVE_INTERVAL）必须与共享常量同值"
        );
        assert_eq!(retry::scan_interval_ms(), 15 * 60 * 1000);
        assert_eq!(retry::recent_cycle_window_ms(), 12 * 60 * 1000);

        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for (label, rel) in [
            ("desktop", "src-tauri/src/lib.rs"),
            ("server", "crates/wb-shift-server/src/main.rs"),
        ] {
            let path = repo_root.join(rel);
            let Ok(text) = std::fs::read_to_string(&path) else {
                println!("跳过 {label} 宿主源码断言：{} 不存在", path.display());
                continue;
            };
            assert!(
                text.lines().any(|line| {
                    line.contains("tokio::time::interval(")
                        && line.contains("KEEPALIVE_SCAN_INTERVAL")
                }),
                "{label} 的保活循环必须用共享常量 KEEPALIVE_SCAN_INTERVAL 建立 interval"
            );
            assert!(
                !text.contains("KEEPALIVE_INTERVAL)") && !text.contains("KEEPALIVE_INTERVAL;"),
                "{label} 不得再引用旧名字 KEEPALIVE_INTERVAL"
            );
        }
    }

    /// 「上一轮刚跑过」的整轮结论：0 请求、0 账号、不写 error_log，只报一个原因。
    #[test]
    fn recent_cycle_summary_is_empty_but_explains_itself() {
        let summary = recent_cycle_summary(Instant::now());
        assert_eq!(summary["checked"], json!(0));
        assert_eq!(summary["candidates"], json!(0));
        assert_eq!(summary["processed"], json!(0));
        assert_eq!(summary["skippedTotal"], json!(1));
        assert_eq!(summary["skipped"], json!({"recent_cycle": 1}));
        assert_eq!(summary["accounts"], json!([]));
        assert_eq!(summary["refreshed"], json!([]));
        assert_eq!(summary["overdueAccounts"], json!([]));
        // 形状与正常轮次一致：前端 / 托盘只按 `skipped` 读原因，不必区分「跳过的一轮」。
        // 这里逐字段比对，**不调用** `finish`——它会 `load_accounts()` 读账号库，
        // 单测不允许碰真实账号（沙箱只在集成用例里搭）。
        let expected = [
            "checked",
            "candidates",
            "processed",
            "successful",
            "needsRelogin",
            "failed",
            "skippedTotal",
            "skipped",
            "elapsedMs",
            "variant",
            "overdueAccounts",
            "accounts",
            "refreshed",
        ];
        let mut actual = summary
            .as_object()
            .expect("对象")
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>();
        actual.sort_unstable();
        let mut expected = expected.to_vec();
        expected.sort_unstable();
        assert_eq!(actual, expected);
    }

    /// 空轮 / 抢锁失败不写 error_log：`requests == 0` 时 `finish` 不落日志行。
    ///
    /// 只断言「不加日志」需要读日志文件；这里断言的是**判据本身**——`requests` 只在真的
    /// 调用刷新前自增，跳过分支（含 `lock_busy`）不会 +1。
    #[test]
    fn only_rounds_with_requests_count_as_non_empty() {
        let mut report = KeepaliveReport::default();
        report.record(&json!({"id": "a"}), 1, Conclusion::Skipped("lock_busy"));
        report.record(&json!({"id": "b"}), 2, Conclusion::Skipped("not_due"));
        assert_eq!(report.requests, 0, "跳过不产生请求");
        assert_eq!(report.candidates, 0);
    }

    /// Q5：被排除的账号在**后台与手动**两个轮次里都是 `excluded`，且不会发请求。
    ///
    /// 三条边界一起锁住：
    /// 1. 后台轮次：排除优先于 `not_due` / `shard`（被排除的账号本来可能「该续」）；
    /// 2. 手动轮次：`manual` 会绕过全局「关闭保活」，但**不绕过排除名单**；
    /// 3. 未排除的账号不受影响：同一个 `cfg` 下它是候选，不给「排除」以外的跳过原因。
    ///
    /// 单测只调纯判定（`keepalive_skip_reason`），不跑轮次：`run_keepalive_cycle_at` 会读真实
    /// 账号库与数据目录，单测不允许碰（沙箱只在集成用例里搭）。
    #[test]
    fn excluded_accounts_skip_in_both_background_and_manual_rounds() {
        let now = 1_765_000_000_000_i64;
        let hour = 3_600_000_i64;
        // 一个「现在就到期」的账号：不被排除时两个轮次都该处理。
        let account = json!({
            "id": "acc-excluded",
            "expiresAt": now + hour,
            "refreshedAt": now - 30 * 24 * hour,
            "refresh_token": "rt-excluded",
        });
        let free = json!({"id": "acc-free", "refresh_token": "rt-free"});
        let base = json!({
            "keepalive_days": 7,
            "keepalive_max_idle_hours": 12,
            "keepalive_shard_days": 7,
            "keepalive_policy_version": 3,
            "keepalive_excluded_account_ids": [],
        });

        // 未被排除的对照：后台与手动两个轮次都是候选（不给任何跳过原因）。
        assert_eq!(
            keepalive_skip_reason(&account, &base, now, false, false),
            None,
            "排除名单为空时不得凭空跳过"
        );
        assert_eq!(
            keepalive_skip_reason(&account, &base, now, true, false),
            None
        );

        let mut excluded_cfg = base.clone();
        excluded_cfg["keepalive_excluded_account_ids"] = json!(["acc-other", "acc-excluded"]);
        // 后台轮次：命中排除名单（优先于到期 / 闲置 / 分片的结论）。
        assert_eq!(
            keepalive_skip_reason(&account, &excluded_cfg, now, false, false),
            Some("excluded")
        );
        // 手动轮次（「立即保活」）同样命中：排除是用户显式意图，manual 不绕过。
        assert_eq!(
            keepalive_skip_reason(&account, &excluded_cfg, now, true, false),
            Some("excluded")
        );
        // 重试表里的账号也照样被排除：到点重试不等于用户改主意。
        assert_eq!(
            keepalive_skip_reason(&account, &excluded_cfg, now, false, true),
            Some("excluded")
        );

        // 全局「关闭保活」仍被 manual 绕过（沿用现状），但排除名单不被绕过：
        // 同一份关闭配置下，manual 对未排除账号返回 None、对排除账号仍返回 excluded。
        let mut disabled = base.clone();
        disabled["keepalive_days"] = json!(0);
        assert_eq!(
            keepalive_skip_reason(&free, &disabled, now, false, false),
            Some("user_disabled")
        );
        assert_eq!(
            keepalive_skip_reason(&free, &disabled, now, true, false),
            None,
            "手动轮次必须继续绕过全局关闭"
        );
        disabled["keepalive_excluded_account_ids"] = json!(["acc-excluded"]);
        assert_eq!(
            keepalive_skip_reason(&account, &disabled, now, true, false),
            Some("excluded"),
            "关闭 + 排除时，manual 仍要遵守排除名单"
        );

        // 签到名单与本名单无关：填满签到那份不影响保活判定。
        let mut checkin_only = base.clone();
        checkin_only["excluded_account_ids"] = json!(["acc-excluded"]);
        assert_eq!(
            keepalive_skip_reason(&account, &checkin_only, now, false, false),
            None
        );
    }
}

//! 按账号计算到期、闲置和分片资格，以及轮次与账号抖动。

use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::super::{account_identity, has_relogin_marker};
use crate::modules::config::{
    KEEPALIVE_JITTER_MAX_MS_DEFAULT as JITTER_MAX_DEFAULT,
    KEEPALIVE_JITTER_MIN_MS_DEFAULT as JITTER_MIN_DEFAULT,
};

// ---------------------------------------------------------------------------
// 保活策略：阈值（含比例兜底）/ 分片 / 抖动
//
// 改造前只有一条判据 `keepalive_days <= 0 || 剩余 < keepalive_days 天`，而出厂默认是 0，
// 于是「每次启动 + 跨天第一轮」都会把**全部**明文账号轮换一遍（实测 12 个账号 9 秒轮完）。
// 三个问题叠在一起：
//
// 1. **阈值语义**：0 表示「不筛选」= 每天全量，等于没有阈值；
// 2. **集中到期**：所有账号同一天被刷 → 所有账号同一天到期 → 同一天再次全量；
// 3. **零延迟**：一轮内所有请求背靠背发出，既是明显的机器特征，也容易撞上服务端限流。
//
// 当前判据分成两个互不遮蔽的维度：
// - 到期：`min(keepalive_days, lifetime × 25%)`，按稳定账号 id 分片，并保留 3 天硬兜底；
// - 闲置：距 `refreshedAt` / `createdAt` 达到 `keepalive_max_idle_hours` 后立即处理，不走分片；
// - 用户以策略版本 2 或更高版本显式设 0 时关闭两个维度；
// - 请求抖动只改变发送时间，不改变本轮候选结论。
// ---------------------------------------------------------------------------

pub(in crate::modules::refresh) const DAY_MS: i64 = 24 * 3600 * 1000;
pub(in crate::modules::refresh) const HOUR_MS: i64 = 3600 * 1000;

/// 硬兜底：无论阈值多小（含比例兜底缩到分钟级的情形），剩余不足 3 天一律处理。
pub(in crate::modules::refresh) const KEEPALIVE_HARD_FLOOR_MS: i64 = 3 * DAY_MS;

/// 比例兜底：有效阈值最多取凭据寿命的这个百分比。
const KEEPALIVE_LIFETIME_RATIO_PERCENT: i64 = 25;

/// 逾期分级里 `danger` 的窗口：剩余不足 3 天（含已过期）。
///
/// 与 Q9/Q10 的展示分级同一口径（≥7 天不显示 / <7 天 warning / <3 天 danger / 已过期
/// danger）：`7 天` 这一档由「是否进入本函数」的阈值决定（默认 `keepalive_days = 7`），
/// 本常量只负责第二条分界线，两处不能各写一份。
pub(crate) const OVERDUE_DANGER_WINDOW_MS: i64 = 3 * DAY_MS;

/// 抖动等待总开关：生产恒开；单测默认关掉。
///
/// 为什么需要开关：`run_keepalive_cycle` 的用例如果在账号间等待 0.5–3 秒，
/// 单次 `cargo test` 会被拖到分钟级。因此「等多久」抽成纯函数（[`jitter_delay_ms`] /
/// [`keepalive_round_delay_ms`] / [`keepalive_account_delay_ms`]，用固定 seed 断言边界），
/// 生产路径只负责生成 seed 并真的 sleep。`cfg!(test)` 只是初始值，生产构建里恒为 `true`。
static KEEPALIVE_JITTER_ENABLED: AtomicBool = AtomicBool::new(!cfg!(test));

fn keepalive_jitter_enabled() -> bool {
    KEEPALIVE_JITTER_ENABLED.load(Ordering::SeqCst)
}

/// FNV-1a 64 位哈希：分片与抖动种子共用同一份实现。
///
/// 必须是**稳定可复现**的：同一个账号 id 在任何版本、任何机器上都要落到同一个分片，
/// 否则「今天轮到谁」每天都会重排，分摊就失效了。因此用固定常量的 FNV-1a 而不是
/// `DefaultHasher`（标准库不保证跨版本一致）。
pub(in crate::modules::refresh) fn fnv1a_64(id: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// 账号 → 分片号（`0..shards`）。`shards` 为 0 时按 1 处理（绝不除零）。
pub(crate) fn keepalive_shard(id: &str, shards: u32) -> u32 {
    let shards = u64::from(shards.max(1));
    (fnv1a_64(id) % shards) as u32
}

/// 当天对应的分片号：`(now / 86400000) % shards`。
///
/// 用 UTC 日界而不是本地时区的「今天」：这个值的唯一作用是「今天轮到哪一批」，
/// 时区偏移只会把换批时刻挪几个小时，但会引入一个夏令时相关的漂移源。
pub(crate) fn keepalive_today_shard(now: i64, shards: u32) -> u32 {
    let shards = i64::from(shards.max(1));
    let day = now.div_euclid(DAY_MS).rem_euclid(shards);
    day as u32
}

/// 分片数：来自配置 `keepalive_shard_days`，缺省 7，收敛到 1–30。
///
/// 范围收敛放在**使用处**而不是保存处：后端对配置数字不做范围校验是既有约定
/// （设置页负责把输入收敛到 0–90），这里 clamp 保证任何越界值都不会让分片逻辑失效
/// （0 会除零、负数会让取模结果为负）。
pub(crate) fn keepalive_shard_count(cfg: &Value) -> u32 {
    let days = cfg
        .get("keepalive_shard_days")
        .and_then(Value::as_i64)
        .unwrap_or(crate::modules::config::KEEPALIVE_SHARD_DAYS_DEFAULT);
    days.clamp(1, crate::modules::config::KEEPALIVE_SHARD_DAYS_MAX) as u32
}

/// 账号 id（分片键）：`id` 优先，退回 `uid`，再退回展示名。
///
/// 分片必须对「同一个人」稳定：`id` 是本工具生成的稳定 id，`uid` 是官方 uid，
/// 两者都比可改的展示名可靠；三者都没有时用展示名兜底（宁可抖动，也不要跳过账号）。
pub(in crate::modules::refresh) fn keepalive_shard_key(account: &Value) -> String {
    account_identity(account)
        .unwrap_or_else(|| crate::modules::account::account_display_name(account))
}

/// 凭据寿命（`expiresAt - refreshedAt`，毫秒）；`refreshedAt` 缺失或非正 → `None`。
///
/// `None` 的意思是「算不出寿命」，不是「寿命为 0」：前者禁用比例兜底，后者会把阈值压到 0。
fn keepalive_lifetime_ms(account: &Value) -> Option<i64> {
    let expires_at = account.get("expiresAt").and_then(Value::as_i64)?;
    let refreshed_at = account.get("refreshedAt").and_then(Value::as_i64)?;
    if refreshed_at <= 0 || expires_at <= refreshed_at {
        return None;
    }
    Some(expires_at - refreshed_at)
}

/// 有效到期阈值（毫秒）：`min(N 天, lifetime × 25%)`；`keepalive_days <= 0` 返回 0。
///
/// 比例兜底的意义只在「服务端发短令牌」时才显现：寿命 2 小时 → 阈值 30 分钟，
/// 于是「剩余 90 分钟」不会被误判成到期，而「剩余 20 分钟」会。若没有这条，
/// 短令牌档位下 `剩余 < 7 天` 恒成立，每轮都是全量刷新。
pub(crate) fn keepalive_effective_threshold_ms(
    keepalive_days: i64,
    lifetime_ms: Option<i64>,
) -> i64 {
    if keepalive_days <= 0 {
        return 0;
    }
    let by_days = keepalive_days.saturating_mul(DAY_MS);
    match lifetime_ms.filter(|lifetime| *lifetime > 0) {
        Some(lifetime) => {
            // 先乘后除会溢出到 i64 之外的可能性极低，但仍用 saturating 保住「绝不 panic」。
            let by_lifetime = lifetime.saturating_mul(KEEPALIVE_LIFETIME_RATIO_PERCENT) / 100;
            by_days.min(by_lifetime)
        }
        None => by_days,
    }
}

/// 某个账号的有效阈值（含比例兜底）。
pub(crate) fn keepalive_account_threshold_ms(account: &Value, cfg: &Value) -> i64 {
    let days = cfg
        .get("keepalive_days")
        .and_then(Value::as_i64)
        .unwrap_or(crate::modules::config::KEEPALIVE_DEFAULT_DAYS);
    keepalive_effective_threshold_ms(days, keepalive_lifetime_ms(account))
}

pub(in crate::modules::refresh) fn keepalive_user_disabled(cfg: &Value) -> bool {
    let days = cfg
        .get("keepalive_days")
        .and_then(Value::as_i64)
        .unwrap_or(crate::modules::config::KEEPALIVE_DEFAULT_DAYS);
    let policy_version = cfg
        .get(crate::modules::config::KEEPALIVE_POLICY_VERSION_FIELD)
        .and_then(Value::as_i64)
        .unwrap_or(0);
    days <= 0 && policy_version >= 2
}

/// 账号是否在**保活独立排除名单**里（Q5）。
///
/// 只认稳定账号 id（`account.id`），与签到的 `auto_checkin_excluded` 同一口径：
/// 昵称与邮箱都可改，用它们当排除键会在改名之后静默失效——用户关掉的账号又被悄悄刷新，
/// 而保活的代价是凭据轮换，这里宁可「认不出就参与」也不要「认错人」。
///
/// 字段刻意是 `keepalive_excluded_account_ids` 而不是复用签到的 `excluded_account_ids`：
/// 复用会让升级瞬间把「签到关掉但登录要保住」的账号一起停保活（见
/// [`crate::modules::config::KEEPALIVE_EXCLUDED_ACCOUNT_IDS_FIELD`] 的注释）。
///
/// 纯函数：判定与 IO 无关，`keepalive_skip_reason` 与单测共用这一份实现。
pub(crate) fn keepalive_account_excluded(account: &Value, cfg: &Value) -> bool {
    account.get("id").and_then(Value::as_str).is_some_and(|id| {
        cfg.get(crate::modules::config::KEEPALIVE_EXCLUDED_ACCOUNT_IDS_FIELD)
            .and_then(Value::as_array)
            .is_some_and(|ids| ids.iter().any(|value| value.as_str() == Some(id)))
    })
}

pub(in crate::modules::refresh) fn keepalive_idle_threshold_ms(cfg: &Value) -> i64 {
    let hours = cfg
        .get("keepalive_max_idle_hours")
        .and_then(Value::as_i64)
        .unwrap_or(crate::modules::config::KEEPALIVE_MAX_IDLE_HOURS_DEFAULT)
        .clamp(1, crate::modules::config::KEEPALIVE_MAX_IDLE_HOURS_MAX);
    hours.saturating_mul(HOUR_MS)
}

/// 用户是否开了「仅在临期时续期」（Q1）。
///
/// `true` 时整个「闲置维度」被关掉：只在 [`keepalive_expiration_is_due`] 命中时续期。
/// 出厂 `false`，此时两个维度与改造前完全一致（升级无感的前提）。
pub(crate) fn keepalive_only_when_due(cfg: &Value) -> bool {
    cfg.get("keepalive_only_when_due")
        .and_then(Value::as_bool)
        .unwrap_or(crate::modules::config::KEEPALIVE_ONLY_WHEN_DUE_DEFAULT)
}

pub(super) fn last_renewed_at(account: &Value) -> Option<i64> {
    account
        .get("refreshedAt")
        .and_then(Value::as_i64)
        .filter(|at| *at > 0)
        .or_else(|| account.get("createdAt").and_then(Value::as_i64))
}

fn keepalive_idle_is_due(account: &Value, cfg: &Value, now: i64) -> bool {
    match last_renewed_at(account) {
        Some(at) => now.saturating_sub(at) >= keepalive_idle_threshold_ms(cfg),
        None => true,
    }
}

fn keepalive_expiration_is_due(account: &Value, cfg: &Value, now: i64) -> bool {
    let threshold = keepalive_account_threshold_ms(account, cfg);
    match account.get("expiresAt").and_then(Value::as_i64) {
        Some(expires_at) => threshold > 0 && expires_at.saturating_sub(now) < threshold,
        None => true,
    }
}

/// 闲置超过配置小时数或到期临近时需要续期，不含分片过滤。
///
/// 用户以策略版本 2 或更高版本显式设置 0 时关闭两个维度。旧版本配置由读取迁移处理。
/// 用户开启「仅在临期时续期」（[`keepalive_only_when_due`]）后**只剩到期维度**。
pub(crate) fn keepalive_is_due(account: &Value, cfg: &Value, now: i64) -> bool {
    if keepalive_user_disabled(cfg) {
        return false;
    }
    let idle_due = !keepalive_only_when_due(cfg) && keepalive_idle_is_due(account, cfg, now);
    idle_due || keepalive_expiration_is_due(account, cfg, now)
}

/// 本轮是否处理账号。闲置逾期不分片，到期维度仍按原有分片和硬兜底调度。
///
pub(crate) fn keepalive_should_process(account: &Value, cfg: &Value, now: i64) -> bool {
    if keepalive_user_disabled(cfg) {
        return false;
    }
    if !keepalive_only_when_due(cfg) && keepalive_idle_is_due(account, cfg, now) {
        return true;
    }
    if !keepalive_expiration_is_due(account, cfg, now) {
        return false;
    }
    let shards = keepalive_shard_count(cfg);
    let shard_match = keepalive_shard(&keepalive_shard_key(account), shards)
        == keepalive_today_shard(now, shards);
    let Some(expires_at) = account.get("expiresAt").and_then(Value::as_i64) else {
        return shard_match;
    };
    let hard_floor = keepalive_account_threshold_ms(account, cfg).min(KEEPALIVE_HARD_FLOOR_MS);
    shard_match || expires_at.saturating_sub(now) < hard_floor
}

/// 「临期」阈值（毫秒）：用户设置里的 `keepalive_days` 天；`<= 0` 返回 0（= 不预警）。
///
/// 这条阈值**只**用于「要不要提醒用户」，与「要不要现在发刷新请求」的
/// [`keepalive_account_threshold_ms`] 刻意分成两条：后者还叠了「凭据寿命 25%」的比例兜底
/// （服务端发短令牌时按寿命收紧阈值），而提醒阈值必须是用户能在设置里看懂、也能改的那一个
/// （Q9 拍板口径：「阈值取 `keepalive_days`，基本 7 天，`<=0` 不报」）。
///
/// 两边混用会立刻制造新的不一致：寿命 8 天的短令牌账号，刷新阈值只有 2 天，而卡片按 7 天
/// 提醒 —— 于是「卡片说还剩 6 天、托盘按寿命不报」，正是 Q9 要消掉的那类分歧。
pub(crate) fn keepalive_overdue_threshold_ms(cfg: &Value) -> i64 {
    let days = cfg
        .get("keepalive_days")
        .and_then(Value::as_i64)
        .unwrap_or(crate::modules::config::KEEPALIVE_DEFAULT_DAYS);
    if days <= 0 {
        return 0;
    }
    days.saturating_mul(DAY_MS)
}

/// 到期判据的结论：`expiresAt - now` 与阈值比较（Q9 的卡片 / 托盘 / 通知同源）。
///
/// 为什么把「判据」和「分级」放在同一个纯函数里：Q9 的硬要求是「账号卡片与桌面托盘对同一
/// 账号的结论必须一致」，两边各算一次剩余时间必然漂移（前端算毫秒、托盘算小时、阈值一份取
/// `keepalive_days` 一份取闲置间隔就是当时的误报来源）。调用方只读字段，不再自己算。
///
/// 判据固定为「`expiresAt - now` 小于阈值」，**不再看 `last_renewed_at`**：当前账号由官方
/// 客户端续期时本工具不会推进 `refreshedAt`，用闲置时长判定会让健康账号永远「逾期」
/// （实证：灰太狼剩余 25 天 / 609 小时，旧判据报「已 62 小时未续期」）。
///
/// `pub`：`src-tauri` 的托盘要直接复用同一条判据，`refresh.rs` 会把它再导出一次；
/// 类放在这里而不是宿主，是为了让「判据只有一份」不靠约定。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overdue {
    /// 剩余毫秒（负数 = 已过期这么久）。
    pub remaining_ms: i64,
    /// 剩余小时（向下取整；负数表示已过期的小时数）。
    pub remaining_hours: i64,
    /// 是否已过期（`expiresAt <= now`）。
    pub expired: bool,
    /// 触发本次结论的阈值（毫秒）：就是 [`keepalive_overdue_threshold_ms`]（`keepalive_days` 天）。
    pub threshold_ms: i64,
    /// 展示分级：`warning` / `danger`（已过期恒为 `danger`）。
    pub level: &'static str,
}

/// 「这个账号是否已临期/已过期」的唯一判据（Q9：卡片徽标、托盘通知、弹窗共用这一条）。
///
/// 返回 `None` 的四种情形都是「不报」：
/// - 用户关闭了后台保活（`keepalive_days <= 0`）；
/// - 账号已被上游吊销（`needs_relogin`，另有独立的「需重新登录」入口）；
/// - 账号没有可用的 `expiresAt`（算不准就不猜：由 [`keepalive_overdue_accounts`] 决定是否
///   退化到旧判据，单独的调用方一律沉默）；
/// - 剩余时间仍 ≥ 阈值。
///
/// 分级固定两条线（与前端 `renewal-status.ts` 的 `expiryTone` 逐档一致）：
/// 剩余 `< 3 天` → `danger`、`< keepalive_days` → `warning`、`≥ keepalive_days` → 不报。
pub fn overdue_from_expiry(account: &Value, cfg: &Value, now: i64) -> Option<Overdue> {
    if keepalive_user_disabled(cfg) || has_relogin_marker(account) {
        return None;
    }
    let expires_at = account.get("expiresAt").and_then(Value::as_i64)?;
    if expires_at <= 0 {
        return None;
    }
    let threshold_ms = keepalive_overdue_threshold_ms(cfg);
    if threshold_ms <= 0 {
        return None;
    }
    let remaining_ms = expires_at.saturating_sub(now);
    if remaining_ms >= threshold_ms {
        return None;
    }
    let expired = remaining_ms <= 0;
    Some(Overdue {
        remaining_ms,
        remaining_hours: remaining_ms.div_euclid(HOUR_MS),
        expired,
        threshold_ms,
        level: if expired || remaining_ms < OVERDUE_DANGER_WINDOW_MS {
            "danger"
        } else {
            "warning"
        },
    })
}

/// 旧的闲置维度预警阈值（小时）：闲置间隔的两倍，最低 6 小时。
///
/// **只**作为 [`keepalive_overdue_accounts`] 里「`expiresAt` 不可用」时的兜底判据使用，
/// 不再是提醒主判据（Q9）：健康账号由官方客户端续期时 `refreshedAt` 不推进，用它判定会
/// 把剩余 25 天的账号报成「已 62 小时未续期」。
fn keepalive_warning_threshold_hours(cfg: &Value) -> i64 {
    keepalive_idle_threshold_ms(cfg)
        .saturating_mul(2)
        .max(6 * HOUR_MS)
        / HOUR_MS
}

/// 旧闲置判据的结论（`expiresAt` 不可用时的兜底，字段与 Q9 之前的 `keepalive_overdue_accounts`
/// 逐字一致，保证「退化」不是「换一套算法」）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct IdleOverdue {
    /// 距本工具上次续期多少小时；`None` = 账号库里连 `refreshedAt` / `createdAt` 都没有。
    idle_hours: Option<i64>,
    /// 触发本次结论的阈值（小时）：闲置间隔的两倍，最低 6 小时。
    threshold_hours: i64,
}

/// 旧闲置判据（**兜底**）：闲置超过阈值才算逾期，`None` 表示还没到阈值。
///
/// 只有 `expiresAt` 读不出来时才走这里；判据本体仍与改造前逐字一致
/// （连「时间未知也报」这一条都保留），所以退化路径不会新增误报。
fn overdue_from_idle(account: &Value, cfg: &Value, now: i64) -> Option<IdleOverdue> {
    let idle_hours = last_renewed_at(account).map(|at| now.saturating_sub(at).max(0) / HOUR_MS);
    let threshold_hours = keepalive_warning_threshold_hours(cfg);
    if idle_hours.is_some_and(|hours| hours < threshold_hours) {
        return None;
    }
    Some(IdleOverdue {
        idle_hours,
        threshold_hours,
    })
}

/// 单个账号的提醒行；`None` = 不提醒。
///
/// 判据顺序是 Q9 的核心：
/// 1. `expiresAt` 可用 → **只**按到期判据（[`overdue_from_expiry`]）决定报不报；
/// 2. `expiresAt` 可用但不临期 → 到此为止（这一条正是旧判据的误报来源）；
/// 3. `expiresAt` 不可用 → 退化到旧闲置判据 [`overdue_from_idle`]（只在
///    `keepalive_only_when_due` 关闭时；开启后闲置维度整体不参与续期，再去报它只会变成噪音）；
/// 4. `needs_relogin` → 一律不报（由「需重新登录」入口负责）。
fn overdue_row(account: &Value, ordinal: usize, cfg: &Value, now: i64) -> Option<Value> {
    if has_relogin_marker(account) {
        return None;
    }
    let account_key = crate::modules::notifications::keepalive_account_dedupe_key(account);
    // `hours` 的语义**保持不变**（距本工具上次续期多久），老消费者不会因为换了判据读到错值。
    let idle_hours = last_renewed_at(account).map(|at| now.saturating_sub(at).max(0) / HOUR_MS);
    if let Some(overdue) = overdue_from_expiry(account, cfg, now) {
        return Some(json!({
            "account": ordinal,
            "accountKey": account_key,
            // 判据来源：消费方（托盘通知）据此选文案，不必再自己推断。
            "criterion": "expiry",
            "hours": idle_hours,
            "thresholdHours": overdue.threshold_ms / HOUR_MS,
            "remainingHours": overdue.remaining_hours,
            "expired": overdue.expired,
            "level": overdue.level,
        }));
    }
    // 有可用的到期时间 = 「不临期」：不报。旧判据在 Q9 之前就是在这里误报的。
    if account
        .get("expiresAt")
        .and_then(Value::as_i64)
        .is_some_and(|at| at > 0)
    {
        return None;
    }
    // 「仅在临期时续期」：闲置维度不参与续期，也就不该拿它提醒。
    if keepalive_only_when_due(cfg) {
        return None;
    }
    let idle = overdue_from_idle(account, cfg, now)?;
    Some(json!({
        "account": ordinal,
        "accountKey": account_key,
        "criterion": "idle",
        "hours": idle.idle_hours,
        "thresholdHours": idle.threshold_hours,
        "level": "warning",
    }))
}

/// 本轮需要提醒的账号（Q9：判据统一为到期，`expiresAt` 不可用时才退化到旧闲置判据）。
///
/// 输出形状只**新增**字段（`criterion` / `remainingHours` / `expired` / `level`），
/// `account` / `accountKey` / `hours` / `thresholdHours` 四个旧字段语义不变：
/// 去重键与「距上次续期多久」的老消费者（通知存档）无需改动。
pub(in crate::modules::refresh) fn keepalive_overdue_accounts(
    accounts: &[Value],
    cfg: &Value,
    now: i64,
) -> Vec<Value> {
    if keepalive_user_disabled(cfg) {
        return Vec::new();
    }
    accounts
        .iter()
        .enumerate()
        .filter_map(|(index, account)| overdue_row(account, index + 1, cfg, now))
        .collect()
}

/// 保活账号间抖动区间（毫秒），来自配置 `keepalive_jitter_min_ms` / `keepalive_jitter_max_ms`。
///
/// 收敛规则（与 Q20 的验收一致）：两侧都 clamp 到 `0..=10_000`；写反时交换。
/// `0` 是合法值（= 不等待），是否允许由 UI 提示，core 不阻断；`min == max` 表示固定等待。
/// 越界值在**使用处**收敛而不是保存处（沿用配置模块的既有约定：后端不对数字做范围校验，
/// 这里保证任何越界值都不会让「账号间等待」失效）。
pub(crate) fn keepalive_jitter_bounds(cfg: &Value) -> (u64, u64) {
    let min = keepalive_jitter_field(cfg, "keepalive_jitter_min_ms", JITTER_MIN_DEFAULT);
    let max = keepalive_jitter_field(cfg, "keepalive_jitter_max_ms", JITTER_MAX_DEFAULT);
    (min.min(max), min.max(max))
}

fn keepalive_jitter_field(cfg: &Value, key: &str, default: i64) -> u64 {
    cfg.get(key)
        .and_then(Value::as_i64)
        .unwrap_or(default)
        .clamp(0, crate::modules::config::KEEPALIVE_JITTER_MS_MAX) as u64
}

/// 最小抖动函数：xorshift64 取一次，映射到 `[min, max]`（含两端）。
///
/// 仓库没有 `rand` 依赖，也不为一次抖动引入一个（构建时间与供应链成本都不值得）。
/// 同一 `seed` 必然得到同一结果——单测靠这一点断言边界，不需要真的 sleep。
/// `min == max` 时直接返回该值（连哈希都不用，语义最清楚）。
pub(crate) fn jitter_delay_ms(seed: u64, min: u64, max: u64) -> u64 {
    let (low, high) = if min <= max { (min, max) } else { (max, min) };
    if low == high {
        return low;
    }
    // xorshift64 的状态不能为 0（会永远停在 0），用 `| 1` 保证非零。
    let mut state = seed | 1;
    state ^= state << 13;
    state ^= state >> 7;
    state ^= state << 17;
    let span = high - low + 1;
    low + state % span
}

/// 账号之间的抖动（毫秒）：区间来自配置，缺省 `500–3000`（= 改造前硬编码值）。
///
/// 配置为 `0/0` 时恒返回 0（[`keepalive_wait`] 遇到 0 不产生 await 点，即「背靠背发请求」）。
pub(crate) fn keepalive_account_delay_ms(cfg: &Value, seed: u64) -> u64 {
    let (min, max) = keepalive_jitter_bounds(cfg);
    jitter_delay_ms(seed, min, max)
}

/// 生产路径的 seed：当前时间纳秒再与一个盐异或（同一毫秒内不同账号也不会同值）。
pub(in crate::modules::refresh) fn keepalive_seed(salt: u64) -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos() as u64)
        .unwrap_or(0);
    nanos ^ salt.wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

/// 生产路径的等待：抖动关掉（单测）或时长为 0 时直接返回，不产生任何 await 点。
pub(in crate::modules::refresh) async fn keepalive_wait(delay_ms: u64) {
    if delay_ms == 0 || !keepalive_jitter_enabled() {
        return;
    }
    tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: i64 = 1_765_000_000_000;

    /// 一个「健康但很久没刷」的账号：剩余 609 小时（约 25 天）、无重登标记。
    ///
    /// 现场来自 Q9 的实证数据（当前账号由官方客户端续期，`refreshedAt` 停在 63 小时前）：
    /// 旧的闲置判据会把它报成「已 62 小时未续期」，到期判据必须一个字都不报。
    fn healthy_account(now: i64) -> Value {
        json!({
            "id": "acc-healthy",
            "expiresAt": now + 609 * HOUR_MS,
            "refreshedAt": now - 63 * HOUR_MS,
        })
    }

    /// 在出厂口径上覆盖若干字段（缺省 = 出厂配置形状，闲置默认 72 小时）。
    fn cfg_with(extra: Value) -> Value {
        let mut cfg = json!({
            "keepalive_days": 7,
            "keepalive_max_idle_hours": 72,
            "keepalive_shard_days": 7,
            "keepalive_policy_version": 4,
        });
        if let (Some(base), Some(patch)) = (cfg.as_object_mut(), extra.as_object()) {
            for (key, value) in patch {
                base.insert(key.clone(), value.clone());
            }
        }
        cfg
    }

    #[test]
    fn only_when_due_turns_off_the_idle_dimension() {
        // 闲置 80h > 72h：出厂口径下该账号是候选。
        let idle = json!({
            "id": "acc-idle",
            "expiresAt": NOW + 600 * HOUR_MS,
            "refreshedAt": NOW - 80 * HOUR_MS,
        });
        let default_cfg = cfg_with(json!({}));
        assert!(!keepalive_only_when_due(&default_cfg));
        assert!(keepalive_is_due(&idle, &default_cfg, NOW));
        assert!(keepalive_should_process(&idle, &default_cfg, NOW));

        // 开启后闲置维度整体关闭：同一个账号一轮 0 请求。
        let only_due = cfg_with(json!({"keepalive_only_when_due": true}));
        assert!(keepalive_only_when_due(&only_due));
        assert!(!keepalive_is_due(&idle, &only_due, NOW));
        assert!(!keepalive_should_process(&idle, &only_due, NOW));

        // 但「到期」仍然生效：剩余 2 小时 < 有效阈值 7 天。
        //
        // `refreshedAt` 必须给得足够早（30 天前）：有效阈值是
        // `min(keepalive_days 天, 寿命 × 25%)`（见 [`keepalive_effective_threshold_ms`]），
        // 寿命只有几小时时比例兜底会把阈值压到分钟级，这条用例就测不到「到期维度」了。
        let urgent = json!({
            "id": "acc-urgent",
            "expiresAt": NOW + 2 * HOUR_MS,
            "refreshedAt": NOW - 30 * DAY_MS,
        });
        assert!(keepalive_is_due(&urgent, &only_due, NOW));
        assert!(
            !keepalive_is_due(
                &urgent,
                &cfg_with(json!({"keepalive_days": 0, "keepalive_policy_version": 3})),
                NOW
            ),
            "用户关闭后台保活后到期维度也必须关"
        );

        // 缺字段 = 出厂 false = 老行为（升级无感）。
        let mut legacy = cfg_with(json!({}));
        legacy
            .as_object_mut()
            .expect("配置是对象")
            .remove("keepalive_only_when_due");
        assert!(!keepalive_only_when_due(&legacy));
        assert!(keepalive_is_due(&idle, &legacy, NOW));
    }

    #[test]
    fn overdue_from_expiry_reports_remaining_time_not_idle_hours() {
        let cfg = cfg_with(json!({"keepalive_only_when_due": true}));

        // 剩余 609 小时：阈值 7 天 → 不报（旧判据在这里误报）。
        assert_eq!(overdue_from_expiry(&healthy_account(NOW), &cfg, NOW), None);

        // 剩余 5 天：warning，未过期。
        let warning = overdue_from_expiry(
            &json!({"id": "acc-warn", "expiresAt": NOW + 5 * DAY_MS}),
            &cfg,
            NOW,
        )
        .expect("剩余 5 天必须报");
        assert_eq!(warning.level, "warning");
        assert!(!warning.expired);
        assert_eq!(warning.remaining_hours, 120);
        assert_eq!(warning.threshold_ms, 7 * DAY_MS);

        // 剩余 36 小时：danger，仍未过期。
        let danger = overdue_from_expiry(
            &json!({"id": "acc-danger", "expiresAt": NOW + 36 * HOUR_MS}),
            &cfg,
            NOW,
        )
        .expect("剩余 36 小时必须报");
        assert_eq!(danger.level, "danger");
        assert!(!danger.expired);
        assert_eq!(danger.remaining_hours, 36);

        // 已过期 3 小时：danger + expired，剩余小时为负。
        let expired = overdue_from_expiry(
            &json!({"id": "acc-expired", "expiresAt": NOW - 3 * HOUR_MS}),
            &cfg,
            NOW,
        )
        .expect("已过期必须报");
        assert!(expired.expired);
        assert_eq!(expired.level, "danger");
        assert_eq!(expired.remaining_hours, -3);
        assert_eq!(expired.remaining_ms, -3 * HOUR_MS);
    }

    #[test]
    fn overdue_from_expiry_stays_silent_when_it_cannot_judge() {
        let cfg = cfg_with(json!({"keepalive_only_when_due": true}));
        // 没有 expiresAt：沉默，不造误报。
        assert_eq!(
            overdue_from_expiry(&json!({"id": "acc-no-expiry"}), &cfg, NOW),
            None
        );
        // expiresAt 非正数（历史数据里的 0）：沉默。
        assert_eq!(
            overdue_from_expiry(&json!({"id": "acc-zero", "expiresAt": 0}), &cfg, NOW),
            None
        );
        // 需重新登录：由「需重新登录」入口负责，不混进逾期提醒。
        assert_eq!(
            overdue_from_expiry(
                &json!({"id": "acc-revoked", "expiresAt": NOW - HOUR_MS, "needs_relogin": true}),
                &cfg,
                NOW
            ),
            None
        );
        // 用户关闭保活（keepalive_days=0 + policy_version>=2）：整个维度不报。
        let disabled = cfg_with(json!({"keepalive_days": 0, "keepalive_only_when_due": true}));
        assert_eq!(
            overdue_from_expiry(
                &json!({"id": "acc-off", "expiresAt": NOW - HOUR_MS}),
                &disabled,
                NOW
            ),
            None
        );
    }

    /// Q9：提醒判据统一为「到期」，`only_when_due` 只决定「`expiresAt` 缺失时能不能退化」。
    #[test]
    fn overdue_accounts_always_judge_by_expiry() {
        let accounts = vec![
            healthy_account(NOW),
            // 临期账号：剩余 2 天。
            json!({"id": "acc-near", "expiresAt": NOW + 2 * DAY_MS, "refreshedAt": NOW - 30 * DAY_MS}),
            // `expiresAt` 不可用的历史账号：只能退化到旧闲置判据（150h > 72h 阈值的两倍 144h）。
            json!({"id": "acc-no-expiry", "refreshedAt": NOW - 150 * HOUR_MS}),
        ];

        // 出厂口径（`keepalive_only_when_due` 缺省 false）：健康账号**不再**被报
        // （旧判据会报「已 63 小时未续期」，这正是 Q9 的误报来源）。
        let by_default = keepalive_overdue_accounts(&accounts, &cfg_with(json!({})), NOW);
        assert_eq!(by_default.len(), 2, "{by_default:?}");
        assert_eq!(by_default[0]["account"], json!(2));
        assert_eq!(by_default[0]["criterion"], json!("expiry"));
        assert_eq!(by_default[0]["level"], json!("danger"));
        assert_eq!(by_default[0]["remainingHours"], json!(48));
        assert_eq!(by_default[1]["account"], json!(3));
        assert_eq!(by_default[1]["criterion"], json!("idle"));
        assert_eq!(by_default[1]["hours"], json!(150));
        assert_eq!(by_default[1]["thresholdHours"], json!(144));

        // 开启「仅在临期时续期」：闲置维度不参与续期，兜底也不再报它。
        let only_due = keepalive_overdue_accounts(
            &accounts,
            &cfg_with(json!({"keepalive_only_when_due": true})),
            NOW,
        );
        assert_eq!(only_due.len(), 1, "{only_due:?}");
        assert_eq!(only_due[0]["account"], json!(2));
        assert_eq!(only_due[0]["criterion"], json!("expiry"));
        assert_eq!(only_due[0]["thresholdHours"], json!(168));
        assert_eq!(only_due[0]["expired"], json!(false));
    }

    /// Q9 验收矩阵：core 的结论必须与前端 `keepalive-overdue-chip.test.ts` 逐条一致。
    ///
    /// 这张表就是「卡片与托盘同一输入得同一结论」的证据：托盘（`overdueAccounts`）与卡片
    /// （`keepaliveOverdueChip`）读的是同一条规则，用例一一对应。
    #[test]
    fn overdue_levels_match_the_card_matrix() {
        let cfg = cfg_with(json!({}));
        // 剩 609 小时（灰太狼那个现场，约 25 天）：不报。
        assert_eq!(overdue_from_expiry(&healthy_account(NOW), &cfg, NOW), None);

        // 剩 6 天：warning（≥3 天、<7 天）。
        let six = overdue_from_expiry(
            &json!({"id": "d6", "expiresAt": NOW + 6 * DAY_MS}),
            &cfg,
            NOW,
        )
        .expect("剩 6 天必须报");
        assert_eq!(
            (six.level, six.expired, six.remaining_hours),
            ("warning", false, 144)
        );
        assert_eq!(six.threshold_ms, 7 * DAY_MS);

        // 剩 2 天：danger（固定的 3 天线）。
        let two = overdue_from_expiry(
            &json!({"id": "d2", "expiresAt": NOW + 2 * DAY_MS}),
            &cfg,
            NOW,
        )
        .expect("剩 2 天必须报");
        assert_eq!(
            (two.level, two.expired, two.remaining_hours),
            ("danger", false, 48)
        );

        // 已过期 2 天：danger + expired，剩余小时为负（绝不夹到 0）。
        let gone = overdue_from_expiry(
            &json!({"id": "gone", "expiresAt": NOW - 2 * DAY_MS}),
            &cfg,
            NOW,
        )
        .expect("已过期必须报");
        assert!(gone.expired);
        assert_eq!((gone.level, gone.remaining_hours), ("danger", -48));

        // 边界：正好 7 天（= 阈值）不报；正好 3 天是 warning 而不是 danger。
        assert_eq!(
            overdue_from_expiry(
                &json!({"id": "e7", "expiresAt": NOW + 7 * DAY_MS}),
                &cfg,
                NOW
            ),
            None
        );
        assert_eq!(
            overdue_from_expiry(
                &json!({"id": "e3", "expiresAt": NOW + 3 * DAY_MS}),
                &cfg,
                NOW
            )
            .map(|overdue| overdue.level),
            Some("warning")
        );

        // 阈值跟着设置走：`keepalive_days = 14` 时剩 10 天也要报。
        let wide = cfg_with(json!({"keepalive_days": 14}));
        assert_eq!(
            overdue_from_expiry(
                &json!({"id": "d10", "expiresAt": NOW + 10 * DAY_MS}),
                &wide,
                NOW
            )
            .map(|overdue| overdue.level),
            Some("warning")
        );

        // 短令牌（寿命只有 8 天）**不影响**提醒阈值：判据是 `keepalive_days`，
        // 不是「寿命 25%」的刷新阈值，否则卡片与托盘立刻各说一套。
        let short_lived = json!({
            "id": "short",
            "expiresAt": NOW + 6 * DAY_MS,
            "refreshedAt": NOW - 2 * DAY_MS,
        });
        assert_eq!(
            overdue_from_expiry(&short_lived, &cfg, NOW).map(|overdue| overdue.level),
            Some("warning")
        );

        // 用户关闭后台保活（`keepalive_days = 0`）：一律不报。
        let off = cfg_with(json!({"keepalive_days": 0}));
        assert_eq!(
            overdue_from_expiry(&json!({"id": "x", "expiresAt": NOW - DAY_MS}), &off, NOW),
            None
        );
    }

    /// Q9：`expiresAt` 缺失时退化到旧判据（兜底），且**不造 NaN / 不造第二套算法**。
    #[test]
    fn overdue_rows_fall_back_to_idle_without_new_false_positives() {
        let cfg = cfg_with(json!({}));
        // 连 `refreshedAt` / `createdAt` 都没有：旧行为就是「续期时间未知」也提醒，
        // 兜底保留它，但 `hours` 必须是 `null`（不是 0、不是 NaN 的替身）。
        let rows = keepalive_overdue_accounts(&[json!({"id": "unknown"})], &cfg, NOW);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0]["criterion"], json!("idle"));
        assert!(rows[0]["hours"].is_null());
        assert!(rows[0]["remainingHours"].is_null());

        // 有到期时间、且不临期：即使闲置很久也不报（这是与旧行为的唯一差异）。
        let healthy = json!({
            "id": "healthy",
            "expiresAt": NOW + 25 * DAY_MS,
            "refreshedAt": NOW - 63 * HOUR_MS,
        });
        assert!(keepalive_overdue_accounts(&[healthy], &cfg, NOW).is_empty());

        // 已有到期时间且已过期：不得再落到闲置兜底分支（优先级：到期判据先判先赢）。
        let expired = json!({
            "id": "expired",
            "expiresAt": NOW - 2 * DAY_MS,
            "refreshedAt": NOW - HOUR_MS,
        });
        let rows = keepalive_overdue_accounts(&[expired], &cfg, NOW);
        assert_eq!(rows[0]["criterion"], json!("expiry"));
        assert_eq!(rows[0]["expired"], json!(true));
        assert_eq!(rows[0]["level"], json!("danger"));
    }

    /// Q5：保活排除名单是**独立**的一份，只认稳定账号 id。
    ///
    /// 三条约束一起锁住：
    /// 1. 命中 → `true`，未命中 → `false`（缺字段 / 空名单 / 非数组都不算排除）；
    /// 2. 只按 `account.id` 比：昵称与邮箱命中同一文本**不得**排除该账号（否则改名即失效）；
    /// 3. 与签到的 `excluded_account_ids` 完全无关：把它填满也不会排除任何账号。
    #[test]
    fn keepalive_excluded_list_is_independent_and_id_only() {
        let cfg = cfg_with(json!({
            "keepalive_excluded_account_ids": ["acc-a", "acc-b"],
        }));
        assert!(keepalive_account_excluded(
            &json!({"id": "acc-a", "email": "a@example.com"}),
            &cfg
        ));
        assert!(keepalive_account_excluded(&json!({"id": "acc-b"}), &cfg));
        assert!(!keepalive_account_excluded(&json!({"id": "acc-c"}), &cfg));

        // 昵称 / 邮箱与名单里的 id 同文本：不排除（名单存的是 id，不是展示名）。
        assert!(!keepalive_account_excluded(
            &json!({"id": "acc-x", "email": "acc-a", "remark": "acc-a"}),
            &cfg
        ));
        // 没有稳定 id（历史脏数据）：不排除，宁可多刷一轮也不误停一个账号。
        assert!(!keepalive_account_excluded(
            &json!({"email": "acc-a"}),
            &cfg
        ));

        // 缺字段 / 空名单 / 非数组 / 数组里混了非字符串：都不排除。
        for host_cfg in [
            json!({}),
            json!({"keepalive_excluded_account_ids": []}),
            json!({"keepalive_excluded_account_ids": "acc-a"}),
            json!({"keepalive_excluded_account_ids": [null, 7]}),
        ] {
            assert!(
                !keepalive_account_excluded(&json!({"id": "acc-a"}), &host_cfg),
                "不该排除：{host_cfg}"
            );
        }

        // 签到那份名单填满也不影响保活判定（两份名单刻意不共用）。
        let checkin_only = cfg_with(json!({"excluded_account_ids": ["acc-a"]}));
        assert!(!keepalive_account_excluded(
            &json!({"id": "acc-a"}),
            &checkin_only
        ));
    }

    #[test]
    fn jitter_bounds_come_from_config_and_stay_ordered() {
        // 缺字段：改造前硬编码的 500–3000。
        assert_eq!(keepalive_jitter_bounds(&json!({})), (500, 3_000));
        // 0/0 = 不等待。
        assert_eq!(
            keepalive_jitter_bounds(
                &json!({"keepalive_jitter_min_ms": 0, "keepalive_jitter_max_ms": 0})
            ),
            (0, 0)
        );
        for seed in [0u64, 1, 7, 99, u64::MAX] {
            assert_eq!(
                keepalive_account_delay_ms(
                    &json!({"keepalive_jitter_min_ms": 0, "keepalive_jitter_max_ms": 0}),
                    seed
                ),
                0,
                "0/0 必须完全不等待"
            );
            let fixed = keepalive_account_delay_ms(
                &json!({"keepalive_jitter_min_ms": 2_000, "keepalive_jitter_max_ms": 2_000}),
                seed,
            );
            assert_eq!(fixed, 2_000, "min == max 时是固定等待");
        }
        // 越界值 clamp 到 0–10000。
        assert_eq!(
            keepalive_jitter_bounds(
                &json!({"keepalive_jitter_min_ms": -5, "keepalive_jitter_max_ms": 99_999})
            ),
            (0, 10_000)
        );
        // 写反时交换（读路径与保存路径同一套收敛）。
        assert_eq!(
            keepalive_jitter_bounds(
                &json!({"keepalive_jitter_min_ms": 3_000, "keepalive_jitter_max_ms": 500})
            ),
            (500, 3_000)
        );
        // 非数字（字符串 / null）按缺省处理，不 panic。
        assert_eq!(
            keepalive_jitter_bounds(
                &json!({"keepalive_jitter_min_ms": "800", "keepalive_jitter_max_ms": null})
            ),
            (500, 3_000)
        );
        // 默认区间内随机值落在 [min, max] 且可复现。
        for seed in [0u64, 1, 2, 99, u64::MAX] {
            let value = keepalive_account_delay_ms(&json!({}), seed);
            assert!((500..=3_000).contains(&value), "seed={seed} value={value}");
            assert_eq!(value, keepalive_account_delay_ms(&json!({}), seed));
        }
    }
}

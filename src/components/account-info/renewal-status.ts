/**
 * 「账号信息」弹窗的续期状态（Q10）与账号健康摘要（Q18）判定。
 *
 * # 为什么是纯函数模块
 *
 * 到期判据要同时服务卡片徽标（Q9，`src/components/account-card/keepalive-overdue-chip.ts`）
 * 与弹窗三行，输入是「账号 + 时间 + 续期阈值」，输出是可断言的纯数据。放进 `.tsx` 就只能靠
 * 渲染测试覆盖，而且弹窗本体已经很长（500 行门禁见 `scripts/check-structure.mjs`）。
 *
 * # 与卡片徽标（Q9）的关系
 *
 * 阈值**只有一份来源**：设置里的 `keepalive_days`（默认 7 天，「多久必须续期一次」）。
 * 分级固定为「剩余 < keepalive_days → 注意」「剩余 < 3 天 → 警告」「已过期 → 危险」，
 * 与 Q9 的卡片徽标逐档一致，弹窗不再造第二套判据。
 *
 * 一处**刻意不同**（Q10 方案第 2 条）：徽标的兜底是 `refreshedAt || createdAt`，弹窗第一行
 * 只认 `refreshedAt`，缺失就显示「未知」——弹窗要求精确，不能拿创建时间冒充刷新时间。
 */
import { isUsableTimestamp } from "@/lib/format";
import type { AccountMeta } from "@/lib/types";

/** 续期状态的强度（决定文案颜色；`neutral` 不上色）。 */
export type StatusTone = "neutral" | "warning" | "danger" | "success";

/** `keepalive_days` 缺省值：与后端出厂默认一致（设置里可改）。 */
export const DEFAULT_KEEPALIVE_DAYS = 7;

/** 「警告」档的固定天数：剩余不足 3 天就是明确危险，不再等阈值。 */
export const DANGER_REMAINING_DAYS = 3;

const MINUTE_MS = 60_000;
const HOUR_MS = 3_600_000;
const DAY_MS = 86_400_000;

function pad2(value: number): string {
  return String(value).padStart(2, "0");
}

/**
 * 绝对时刻：`2026-12-02 20:14`（本地时区，弹窗三行与诊断区共用）。
 *
 * 缺失 / 非法 / `0` 返回 `null`（调用方渲染「未知」），不返回 `Invalid Date`。
 */
export function formatStatusClock(ts: number | null | undefined): string | null {
  if (!isUsableTimestamp(ts)) return null;
  const date = new Date(ts);
  if (Number.isNaN(date.getTime())) return null;
  return (
    `${date.getFullYear()}-${pad2(date.getMonth() + 1)}-${pad2(date.getDate())}` +
    ` ${pad2(date.getHours())}:${pad2(date.getMinutes())}`
  );
}

/**
 * 「距上次刷新过去了多久」：`刚刚` / `N 分钟前` / `N 小时前` / `N 天 M 小时前`。
 *
 * - `< 1 分钟` → 「刚刚」（Q10 只规定了「< 1h → N 分钟前」，不足一分钟时按「刚刚」更准确）；
 * - `< 24 小时` → 「N 小时前」；
 * - 其余 → 「N 天 M 小时前」（`M` 为不足一天的小时数，Q10 验收里灰太狼是「2 天 14 小时前」）；
 * - 一律**向下取整**（保守：不把 59 分钟说成 1 小时）；
 * - 缺失 / 非法 → `null`（调用方显示「未知」，绝不出现 `NaN`）；
 * - 时钟回拨（`ts` 比 `now` 还新）按「刚刚」处理，不出现「-3 分钟前」。
 */
export function formatElapsedSince(
  ts: number | null | undefined,
  now: number,
): string | null {
  if (!isUsableTimestamp(ts)) return null;
  const elapsedMs = now - ts;
  if (!Number.isFinite(elapsedMs) || elapsedMs < MINUTE_MS) return "刚刚";
  const totalMinutes = Math.floor(elapsedMs / MINUTE_MS);
  if (totalMinutes < 60) return `${totalMinutes} 分钟前`;
  const totalHours = Math.floor(elapsedMs / HOUR_MS);
  if (totalHours < 24) return `${totalHours} 小时前`;
  const totalDays = Math.floor(elapsedMs / DAY_MS);
  const remHours = Math.floor((elapsedMs - totalDays * DAY_MS) / HOUR_MS);
  return `${totalDays} 天 ${remHours} 小时前`;
}

/**
 * 「距离到期还有多久」：`还剩 N 天` / `还剩 N 小时` / `还剩 N 分钟`，过期后 `已过期 N 天`。
 *
 * 与 [`formatElapsedSince`] 同款向下取整（保守）：剩 25.3 天说「还剩 25 天」，不会虚报。
 * `< 48 小时` 用小时表达、`>= 48 小时` 用天表达（Q10 方案第 6 条）；过期不足一天给小时，
 * 不足一小时只说「已过期」，不写「已过期 0 天」。
 */
export function formatExpiryRemaining(
  expiresAt: number | null | undefined,
  now: number,
): string | null {
  if (!isUsableTimestamp(expiresAt)) return null;
  const remainingMs = expiresAt - now;
  if (!Number.isFinite(remainingMs)) return null;
  if (remainingMs <= 0) {
    const expiredHours = Math.floor(-remainingMs / HOUR_MS);
    if (expiredHours >= 24) return `已过期 ${Math.floor(expiredHours / 24)} 天`;
    if (expiredHours >= 1) return `已过期 ${expiredHours} 小时`;
    return "已过期";
  }
  const remainingHours = Math.floor(remainingMs / HOUR_MS);
  if (remainingHours >= 48) return `还剩 ${Math.floor(remainingHours / 24)} 天`;
  if (remainingHours >= 1) return `还剩 ${remainingHours} 小时`;
  // 不足一小时：向下取整到分钟，但至少「还剩 1 分钟」（不能出现「还剩 0 分钟」）。
  return `还剩 ${Math.max(1, Math.floor(remainingMs / MINUTE_MS))} 分钟`;
}

/**
 * 到期时间的强度分级：与 Q9 卡片徽标同一套阈值（`keepalive_days` + 固定的 3 天）。
 *
 * - 缺失 → `neutral`（没有时间就不猜风险）；
 * - 已过期 → `danger`（无论保活开着与否，凭据已死就是危险）；
 * - `keepalive_days <= 0`（后台保活被关掉）→ 只保留「已过期 = 危险」，其余不上色：
 *   用户明确关掉了续期策略，再按阈值报警只会变成噪音；
 * - 剩余 `< min(3, keepalive_days)` 天 → `danger`；
 * - 剩余 `< keepalive_days` 天 → `warning`；
 * - 其余 → `neutral`。
 *
 * 取整口径与文案一致：先向下取整到天，再比阈值，所以「剩 6 天 23 小时」算 6 天（注意）。
 */
export function expiryTone(
  expiresAt: number | null | undefined,
  now: number,
  keepaliveDays: number | null | undefined,
): StatusTone {
  if (!isUsableTimestamp(expiresAt)) return "neutral";
  const remainingMs = expiresAt - now;
  if (!Number.isFinite(remainingMs)) return "neutral";
  if (remainingMs <= 0) return "danger";
  const days = Math.floor(remainingMs / DAY_MS);
  const threshold = normalizeKeepaliveDays(keepaliveDays);
  if (threshold <= 0) return "neutral";
  if (days < Math.min(DANGER_REMAINING_DAYS, threshold)) return "danger";
  if (days < threshold) return "warning";
  return "neutral";
}

/**
 * 续期阈值归一化：非法 / 缺失 → 默认 7 天；`<= 0` 原样保留（= 保活关闭，见 [`expiryTone`]）。
 */
export function normalizeKeepaliveDays(keepaliveDays: number | null | undefined): number {
  if (typeof keepaliveDays !== "number" || !Number.isFinite(keepaliveDays)) {
    return DEFAULT_KEEPALIVE_DAYS;
  }
  return Math.trunc(keepaliveDays);
}

/** 三行续期状态的键：刷新时间 / 登录凭据到期 / 刷新凭据到期。 */
export type RenewalRowKey = "refreshed" | "accessExpiry" | "refreshExpiry";

export interface RenewalStatusRow {
  key: RenewalRowKey;
  /** 行标签（`本工具上次刷新` / `登录凭据到期` / `刷新凭据到期`）。 */
  label: string;
  /** 绝对时刻；`null` = 账号库里没有这个时间。 */
  clock: string | null;
  /** 相对时长（`2 天 14 小时前` / `还剩 25 天`）；`null` 时调用方不渲染括号。 */
  relative: string | null;
  tone: StatusTone;
  /** 该行为什么没有时间（缺失时展示在行尾的说明）。 */
  missingHint: string;
}

/**
 * 凭据展示态（与总览 `credentialExpiryState` 同口径，ISS-12）：
 * `revoked` 已确认吊销 / `pending` 未确认（可能是网络或 5xx，不写死「已失效」）/ `normal`。
 */
function credentialExpiryState(account: AccountMeta): "revoked" | "pending" | "normal" {
  if (account.needsRelogin === true) {
    return account.needsReloginConfirmed === true ? "revoked" : "pending";
  }
  return "normal";
}

/**
 * 到期行的相对文案：吊销 / 待确认态给状态结论，不再上「还剩 N 天」倒计时；
 * 正常态仍走 [`formatExpiryRemaining`]（<48h 用小时是刻意设计，这里不动）。
 *
 * 原始 `expiresAt` 仍保留在 `clock` 上（诊断信息不清空），只是不作为剩余时长展示。
 */
function expiryRelativeText(account: AccountMeta, expiresAt: number | null, now: number): string | null {
  const state = credentialExpiryState(account);
  if (state === "revoked") return "凭据已吊销";
  if (state === "pending") return "凭据状态待确认";
  return formatExpiryRemaining(expiresAt, now);
}

/**
 * 弹窗「续期状态」三行（Q10）。顺序固定，任何一行缺失都**保留行**（显示「未知」）：
 * 三行结构一抖，用户就会以为字段被删了。
 */
export function renewalStatusRows(
  account: AccountMeta,
  now: number,
  keepaliveDays: number | null | undefined,
): RenewalStatusRow[] {
  return [
    {
      key: "refreshed",
      label: "本工具上次刷新",
      clock: formatStatusClock(account.refreshedAt),
      relative: formatElapsedSince(account.refreshedAt, now),
      // 刷新时间本身不是「风险」，上色一律中性：它只用于读「距上次多久」。
      tone: "neutral",
      missingHint: "账号库里没有本工具的刷新记录",
    },
    {
      key: "accessExpiry",
      label: "登录凭据到期",
      clock: formatStatusClock(account.expiresAt),
      relative: expiryRelativeText(account, account.expiresAt, now),
      tone: expiryTone(account.expiresAt, now, keepaliveDays),
      missingHint: "上游没有下发登录凭据到期时间",
    },
    {
      key: "refreshExpiry",
      label: "刷新凭据到期",
      clock: formatStatusClock(account.refreshExpiresAt),
      relative: expiryRelativeText(account, account.refreshExpiresAt, now),
      tone: expiryTone(account.refreshExpiresAt, now, keepaliveDays),
      missingHint: "上游没有下发刷新凭据到期时间",
    },
  ];
}

/** 账号健康摘要（Q18「账号健康」一行）。 */
export interface AccountHealthSummary {
  tone: StatusTone;
  /** 一行徽标文案。 */
  label: string;
  /** 补充说明（原因原文；无补充时为 `null`）。 */
  detail: string | null;
  /**
   * 是否覆盖续期状态三行的颜色：`needsRelogin` / 无凭据时凭据已死，
   * 逐行再按天数上色只会给出「还剩 25 天」这种自相矛盾的信息。
   */
  overridesRenewalTone: boolean;
}

/** 信封凭据的一句话（Q18 方案第 4 条，与卡片 `credential-state.ts` 的说法一致）。 */
export const ENVELOPE_HEALTH_LABEL = "凭据由官方客户端加密，本工具无法自动续期";

/** 两条到期时间里更早的那条（健康分级只看最紧的那一个凭据）。 */
interface EarliestExpiry {
  /** 行标签用的字段名（`登录凭据` / `刷新凭据`）。 */
  fieldName: string;
  at: number;
}

function earliestExpiry(account: AccountMeta): EarliestExpiry | null {
  const candidates: EarliestExpiry[] = [];
  if (isUsableTimestamp(account.expiresAt)) {
    candidates.push({ fieldName: "登录凭据", at: account.expiresAt });
  }
  if (isUsableTimestamp(account.refreshExpiresAt)) {
    candidates.push({ fieldName: "刷新凭据", at: account.refreshExpiresAt });
  }
  if (candidates.length === 0) return null;
  return candidates.reduce((min, cur) => (cur.at < min.at ? cur : min));
}

/** 保活关闭时的续期说明，与 [`renewalRiskNotes`] 第二句同一措辞。 */
function keepaliveAdvice(keepaliveDays: number | null | undefined): string {
  const days = normalizeKeepaliveDays(keepaliveDays);
  return days > 0
    ? `本工具默认每 ${days} 天至少续期一次`
    : "后台保活当前已关闭，本工具不会自动续期";
}

/**
 * 账号健康摘要：一条徽标回答「这个账号现在到底能不能用」。
 *
 * **健康就不出声**：剩余天数 `>= keepalive_days`（默认 7 天）时返回 `null`，整个区块不渲染。
 * 弹窗已经有「续期状态」三行给出精确时刻，再加一条「正常」徽标只是噪音（Q18 验收：
 * 「≥7 天不显示」）。
 *
 * 判定顺序（先「读不到凭据」再「账号失效」，然后才轮到到期风险 / 暂时失败）：
 * 1. `credentialKind === "envelope"` → 信封账号**不是坏了**，只是本工具读不到明文（R6-02）；
 * 2. `needsRelogin` → 「需重新登录」+ 后端原因原文；
 * 3. `credentialKind === "missing"` → 没有任何可用凭据，同样按需重新登录处理；
 * 4. 到期风险 `danger`（已过期 / 剩余不足 3 天）→ 压过「暂时失败」：凭据已死比一次失败更严重；
 * 5. `refreshFailureReason` → 「续期暂时失败」+ 后端原因原文（账号多数时候仍可用）；
 * 6. 到期风险 `warning`（剩余不足 `keepalive_days` 天）→ 「临近到期」；
 * 7. 其余 → `null`（不显示）。
 *
 * 分级**完全**走 [`expiryTone`]，与续期状态三行、Q9 卡片徽标共用 `keepalive_days` 这一份阈值。
 */
export function accountHealthSummary(
  account: AccountMeta,
  now: number,
  keepaliveDays: number | null | undefined,
): AccountHealthSummary | null {
  if (account.credentialKind === "envelope") {
    return {
      tone: "neutral",
      label: ENVELOPE_HEALTH_LABEL,
      detail: null,
      overridesRenewalTone: false,
    };
  }
  if (account.needsRelogin) {
    return {
      tone: "danger",
      label: "需重新登录",
      detail: account.needsReloginReason?.trim() || null,
      overridesRenewalTone: true,
    };
  }
  if (account.credentialKind === "missing") {
    return {
      tone: "danger",
      label: "需重新登录",
      detail: "账号库里没有可用凭据",
      overridesRenewalTone: true,
    };
  }

  const expiry = earliestExpiry(account);
  const tone = expiry ? expiryTone(expiry.at, now, keepaliveDays) : "neutral";

  if (expiry && tone === "danger") {
    const remaining = formatExpiryRemaining(expiry.at, now) ?? "";
    return {
      tone: "danger",
      label: remaining.startsWith("已过期") ? "凭据已过期" : "即将到期",
      detail: `${expiry.fieldName}${remaining}，需要重新登录。`,
      overridesRenewalTone: false,
    };
  }
  const failure = account.refreshFailureReason?.trim();
  if (failure) {
    return {
      tone: "warning",
      label: "续期暂时失败",
      detail: failure,
      overridesRenewalTone: false,
    };
  }
  if (expiry && tone === "warning") {
    const remaining = formatExpiryRemaining(expiry.at, now) ?? "";
    return {
      tone: "warning",
      label: "临近到期",
      detail: `${expiry.fieldName}${remaining}（${keepaliveAdvice(keepaliveDays)}）。`,
      overridesRenewalTone: false,
    };
  }
  return null;
}

/**
 * 续期状态底部的三层风险说明（Q10 方案第 3 条：强度必须分开，不合并成一句）。
 *
 * 阈值用设置里的 `keepalive_days` 写出具体天数；保活被关掉（`<= 0`）时第 2 句改成如实说明，
 * **不得**假装「每 7 天会续期一次」。
 */
export function renewalRiskNotes(keepaliveDays: number | null | undefined): string[] {
  const days = normalizeKeepaliveDays(keepaliveDays);
  const advice =
    days > 0
      ? `本工具默认每 ${days} 天至少续期一次（可在设置中调整）。`
      : "后台保活当前已关闭，本工具不会自动续期。";
  return [
    "超过「刷新凭据到期」后只能重新登录。",
    advice,
    "上游的活跃度回收策略不可控，这里不做保证。",
  ];
}

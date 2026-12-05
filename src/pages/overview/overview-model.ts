/**
 * 账号总览页的行构造 / 排序 / 筛选 / 汇总（纯函数，Q29）。
 *
 * # 为什么单开一个纯函数模块
 *
 * 总览表一屏里有 20 列、四组指标，绝大多数都是**派生值**（还剩几天、需不需要重登、
 * 积分失没失败、今天签没签到）。把这些判定写进 `.tsx` 就只能靠渲染测试覆盖，
 * 而本仓库 Vitest 跑在 node 环境（不引 jsdom），判定逻辑放进组件等于不可测。
 * 因此：组件只负责摆放，所有口径都在这里，且每个函数都可以用固定 `now` 断言。
 *
 * # 口径来源（不新造第二套）
 *
 * - 到期 / 刷新的相对时长：`account-info/renewal-status` 的 `formatExpiryRemaining` /
 *   `formatElapsedSince`（「还剩 25 天」/「已过期 2 天」/「2 天 14 小时前」）；
 * - 到期风险分级：同一模块的 `expiryTone`（阈值来自设置里的 `keepalive_days`）；
 * - 「最近切号」相对时间与来源端文案：`account-card/formatters` 的 `formatLastUsedAgo` /
 *   `lastUsedClientLabel`；
 * - 积分包数量：同一模块的 `creditResources`（只算还有剩余量的包，与卡片一致）；
 * - 积分失败分级：`lib/api/credit-failure` 的 `classifyCreditFailure`（store 已用它算过
 *   一次，这里只复用、不另写一套中文文案）；
 * - 显示名 / 身份行：`lib/account-display` 的 `displayName` / `accountIdentity`；
 * - 缺失值占位：`lib/format` 的 `EMPTY_TEXT`（统一「—」）。
 *
 * # 只读
 *
 * 本模块不产生任何写操作，也不发请求：入参是 store / 页面已经取到的快照。
 */

import {
  creditResources,
  formatLastUsedAgo,
  lastUsedClientLabel,
  travelTooltip,
} from "@/components/account-card/formatters";
import {
  DEFAULT_KEEPALIVE_DAYS,
  expiryTone,
  formatElapsedSince,
  formatExpiryRemaining,
  formatStatusClock,
  type StatusTone,
} from "@/components/account-info/renewal-status";
import { accountIdentity, displayName } from "@/lib/account-display";
import { classifyCreditFailure } from "@/lib/api/credit-failure";
import { EMPTY_TEXT, formatAmount, formatDate, formatDateTime, isUsableTimestamp } from "@/lib/format";
import type { AccountMeta, CreditExpiry, TravelStatus, WbVariant } from "@/lib/types";
import { accountVariant, variantLabel } from "@/lib/variant";
import { accountSupportsDailyActivity } from "@/pages/accounts/daily-activity";
import type { CreditFailureState } from "@/stores/accounts";

/** 「临期」窗口：7 天（产品已拍板，与汇总行的「7 天内到期」同源）。 */
export const EXPIRING_SOON_DAYS = 7;
const DAY_MS = 86_400_000;
const EXPIRING_SOON_MS = EXPIRING_SOON_DAYS * DAY_MS;

/** 官方客户端「当前登录账号」快照（来自 `AppStatus`，按档位各一份）。 */
export interface OfficialCurrentAccount {
  /** 这份快照属于哪个档位；账号档位与它不同时无法判定（显示「—」）。 */
  variant: WbVariant;
  uid: string | null;
  email: string | null;
}

/** 行构造的补充输入（页面已经把签到 / 旅行 / 保活配置取回来了）。 */
export interface OverviewContext {
  /**
   * 账号 id → 最近一次积分查询**成功**的时刻（store 的 `creditUpdatedAtMap`）。
   *
   * 不用 `CreditExpiry.updatedAt`：那个是上游采集时间，失败时不会变；store 这张表只在
   * 成功时推进，与账号卡片右下角「18:33 更新」是同一个值。
   */
  creditUpdatedAtMap?: Record<string, number>;
  /** 账号 id → 积分查询是否在途（用来区分「查询中」与「没有数据」）。 */
  creditLoadingMap?: Record<string, boolean>;
  /** 账号 id → 今日是否已签到（`undefined` = 未知 / 未查）。 */
  checkinMap?: Record<string, boolean>;
  /** 账号 id → 今日旅行状态。 */
  travelMap?: Record<string, TravelStatus>;
  /** 保活排除名单；`null` / 缺省 = 配置还没读到（显示「—」而不是「参与」）。 */
  keepaliveExcludedIds?: ReadonlySet<string> | null;
  /** 设置里的 `keepalive_days`；缺省按出厂 7 天分级。 */
  keepaliveDays?: number | null;
  /** 官方客户端当前登录账号；`null` / 缺省 = 未知。 */
  officialCurrent?: OfficialCurrentAccount | null;
}

/**
 * 总览表的一行（全部为**展示就绪**的字符串 + 少量用于排序/筛选的原始值）。
 *
 * 每个 `*Text` 都已经处理过缺失（`—`），组件不再做任何 `??` 兜底：
 * 缺失口径只写一次，改文案时只改这里。
 */
export interface OverviewRow {
  id: string;
  /** 显示名（备注优先，`displayName`）。 */
  name: string;
  /** 脱敏身份行（邮箱打码 / `UID · …`）。 */
  identity: string;
  variant: WbVariant;
  variantText: string;
  /** 企业版账号（`AccountMeta.isEnterprise`）。 */
  enterprise: boolean;

  /* ① 续期与风险 ---------------------------------------------------------- */
  /** 「还剩 25 天」/「已过期 2 天」/「—」。 */
  expiryText: string;
  expiryTitle: string | null;
  expiryTone: StatusTone;
  expiryAt: number | null;
  /** 登录凭据已过期（`expiresAt <= now`）。 */
  expired: boolean;
  /** 未来 7 天内到期（不含已过期）。 */
  expiringWithin7Days: boolean;
  /** 本工具上次刷新的相对时间（「2 天 14 小时前」/「—」）。 */
  refreshedText: string;
  refreshedTitle: string | null;
  refreshedAt: number | null;
  /** 刷新凭据到期（「还剩 27 天」/「—」）。 */
  refreshExpiryText: string;
  refreshExpiryTitle: string | null;
  /** 「正常」/「需重登」/「已确认吊销」。 */
  reloginText: string;
  /** 是否需重登（含已确认吊销）；筛选 / 汇总 / 上色都读它，不比对文案。 */
  needsRelogin: boolean;
  /** 需重登的原因原文（后端给全，前端只展示）；无则 `null`。 */
  reloginReason: string | null;
  /** 连续失败次数；`0` = 当前没有失败记录。 */
  failureAttempts: number;
  /** 「下次 12/05 18:33」/「不再自动重试」/「—」。 */
  failureRetryText: string;
  failureRetryTitle: string | null;
  /** 「参与」/「已排除」/「—」（保活配置未读到）。 */
  keepaliveExcludedText: string;
  /** `null` = 配置未读到。 */
  keepaliveExcluded: boolean | null;

  /* ② 限额与积分 ---------------------------------------------------------- */
  /** 积分总额（千分位）；不限量给「不限量」；未知「—」。 */
  creditTotalText: string;
  /** 积分包数量（只算还有剩余量的包）。 */
  creditPackageText: string;
  /** 上次**成功**刷新时间（`MM/DD HH:mm`）。 */
  creditUpdatedText: string;
  /** 正常「正常」；失败给 `classifyCreditFailure` 的中文分级文案。 */
  creditStatusText: string;
  /** 失败原始错误串（只进 `title`，不上屏）。 */
  creditStatusTitle: string | null;
  creditFailed: boolean;
  /** 凭据类失败（需要重新登录），用于上色。 */
  creditDanger: boolean;
  /** 排序用的剩余积分；`null` = 无数据。 */
  creditRemainingValue: number | null;

  /* ③ 使用时间线 ---------------------------------------------------------- */
  /** 「3 小时前」/「—」。 */
  lastUsedText: string;
  lastUsedTitle: string | null;
  lastUsedAt: number | null;
  /** 上次切号的来源客户端（「VS Code 插件」）；无则 `null`。 */
  lastUsedClientText: string | null;
  createdText: string;
  createdAt: number | null;
  /** 「今日已签到」/「今日未签到」/「—」。 */
  checkinText: string;
  /** 今日是否已签到；`null` = 未查 / 未知。 */
  checkedIn: boolean | null;
  /** 「旅行中」/「今日已完成」/「无 Buddy」/「未旅行」/「—」。 */
  travelText: string;
  travelTitle: string | null;
  /** 「可跑」/「不可跑：需重登」/「不适用（国内版）」。 */
  dailyActivityText: string;
  dailyActivityTitle: string | null;
  /** 每日活跃能否跑；`null` = 不适用（国内版 / 判据未定）。 */
  dailyActivityRunnable: boolean | null;

  /* ④ 身份与占用 ---------------------------------------------------------- */
  /** 「明文」/「客户端加密信封」/「无凭据」/「—」。 */
  credentialText: string;
  /** 「是」/「否」/「—」（`—` = 无法判定）。 */
  officialCurrentText: string;
}

/** 时间戳 → tooltip 里的绝对时刻（缺失返回 `null`，不渲染空 title）。 */
function clockTitle(ts: number | null | undefined): string | null {
  return formatStatusClock(ts);
}

/** 保活排除状态 → 文案；配置未读到（`null`）必须是「—」，不能默认「参与」。 */
function keepaliveExcludedText(excluded: boolean | null): string {
  if (excluded === null) return EMPTY_TEXT;
  return excluded ? "已排除" : "参与";
}

/** 需重登文案：已确认吊销 / 需重登 / 正常。 */
function reloginText(account: AccountMeta): string {
  if (!account.needsRelogin) return "正常";
  return account.needsReloginConfirmed === true ? "已确认吊销" : "需重登";
}

/** 失败重试文案：无失败「—」，凭据类失败「不再自动重试」，其余给下次重试时刻。 */
function failureRetryText(failure: CreditFailureState | undefined): string {
  if (!failure) return EMPTY_TEXT;
  if (failure.nextRetryAt <= 0) return "不再自动重试";
  return `下次 ${formatDateTime(failure.nextRetryAt)}`;
}

/** 凭据形态 → 文案（`credentialKind` 缺省 = 旧后端 / 历史快照，按未知处理）。 */
function credentialText(account: AccountMeta): string {
  switch (account.credentialKind) {
    case "plain":
      return "明文";
    case "envelope":
      return "客户端加密信封";
    case "missing":
      return "无凭据";
    default:
      return EMPTY_TEXT;
  }
}

/** 积分失败视图：优先用 store 已归好档的记录，退回「只有原始错误串」的旧形状。 */
interface CreditStatusView {
  text: string;
  title: string | null;
  failed: boolean;
  danger: boolean;
}

function creditStatusView(
  credit: CreditExpiry | undefined,
  failure: CreditFailureState | undefined,
  loading: boolean,
): CreditStatusView {
  // store 的失败记录里 `message` 就是 `classifyCreditFailure` 的结果（见 stores/accounts.ts
  // 的 `nextCreditFailure`），这里直接复用，不再二次分级 —— 二次分级会让同一份错误串
  // 在卡片与总览上出现两种措辞。
  if (failure) {
    return {
      text: failure.message,
      title: failure.detail || null,
      failed: true,
      danger: failure.kind === "unauthorized",
    };
  }
  if (credit && credit.ok === false) {
    const info = classifyCreditFailure(credit.error ?? "积分查询失败");
    return { text: info.message, title: info.detail || null, failed: true, danger: info.kind === "unauthorized" };
  }
  if (credit?.ok) return { text: "正常", title: null, failed: false, danger: false };
  // 首次查询可能要走网络（几秒到十几秒），这段时间说「查询中」而不是「—」：
  // 「—」会被读成「账号库里没有这个字段」，而这里只是还没回来。
  if (loading) return { text: "查询中…", title: null, failed: false, danger: false };
  return { text: EMPTY_TEXT, title: null, failed: false, danger: false };
}

/** 积分总额文案：不限量 / 千分位数字 / 未知。 */
function creditTotalText(credit: CreditExpiry | undefined): string {
  if (!credit || credit.ok !== true) return EMPTY_TEXT;
  if (credit.unlimited) return "不限量";
  return formatAmount(credit.totalRemaining ?? null);
}

/** 积分包数量：与账号卡片同一口径（`creditResources` 只留还有剩余量的包）。 */
function creditPackageText(credit: CreditExpiry | undefined): string {
  if (!credit || credit.ok !== true) return EMPTY_TEXT;
  return String(creditResources(credit).length);
}

/** 今日旅行：短标签上屏，完整说明（地点 / 奖励 / 剩余时间）进 tooltip。 */
function travelCell(status: TravelStatus | undefined): { text: string; title: string | null } {
  if (!status) return { text: EMPTY_TEXT, title: null };
  const label =
    status.label === "traveling"
      ? "旅行中"
      : status.label === "finished"
        ? "今日已完成"
        : status.label === "no-buddy"
          ? "无 Buddy"
          : "未旅行";
  return { text: label, title: travelTooltip(status) };
}

/**
 * 每日活跃「能不能跑」。
 *
 * 判定本身**复用** `accountSupportsDailyActivity`（core 前置检查的展示层镜像），
 * 这里只补一句可读原因：两处各写一份判据必然漂移，所以布尔值只认那一个函数。
 */
function dailyActivityCell(
  account: AccountMeta,
  now: number,
): { text: string; title: string | null; runnable: boolean | null } {
  if (accountVariant(account) !== "ai") {
    return {
      text: "不适用（国内版）",
      title: "每日活跃会话只在国际版开放，国内版走签到",
      runnable: null,
    };
  }
  if (accountSupportsDailyActivity(account)) return { text: "可跑", title: null, runnable: true };
  if (account.credentialKind === "envelope") {
    return { text: "不可跑：凭据加密", title: "信封凭据读不到明文", runnable: false };
  }
  if (account.needsRelogin) {
    return { text: "不可跑：需重登", title: account.needsReloginReason?.trim() || null, runnable: false };
  }
  if (isUsableTimestamp(account.expiresAt) && account.expiresAt < now) {
    return { text: "不可跑：Token 已过期", title: formatStatusClock(account.expiresAt), runnable: false };
  }
  return { text: "不可跑", title: null, runnable: false };
}

/** 官方客户端当前登录账号：只有档位匹配时才能判定，否则 `null`（显示「—」）。 */
function officialCurrentMatch(
  account: AccountMeta,
  current: OfficialCurrentAccount | null | undefined,
): boolean | null {
  if (!current) return null;
  if (accountVariant(account) !== current.variant) return null;
  const byUid = Boolean(current.uid && (account.uid === current.uid || account.id === current.uid));
  const byEmail = Boolean(current.email && account.email === current.email);
  return byUid || byEmail;
}

/**
 * 构造一行（**唯一的派生入口**）。
 *
 * `now` 由调用方注入：相对时间（还剩几天 / 多久之前）必须能用固定时刻断言，
 * 组件内部绝不自己调 `Date.now()`。
 */
export function buildOverviewRow(
  account: AccountMeta,
  credit: CreditExpiry | undefined,
  failure: CreditFailureState | undefined,
  now: number,
  context: OverviewContext = {},
): OverviewRow {
  const {
    creditUpdatedAtMap,
    creditLoadingMap,
    checkinMap,
    travelMap,
    keepaliveExcludedIds = null,
    keepaliveDays,
    officialCurrent = null,
  } = context;
  const variant = accountVariant(account);
  const expiresAt = isUsableTimestamp(account.expiresAt) ? account.expiresAt : null;
  const remainingMs = expiresAt === null ? null : expiresAt - now;
  const expired = remainingMs !== null && remainingMs <= 0;
  const expiringWithin7Days = remainingMs !== null && remainingMs > 0 && remainingMs <= EXPIRING_SOON_MS;
  const creditStatus = creditStatusView(credit, failure, creditLoadingMap?.[account.id] === true);
  const travel = travelCell(travelMap?.[account.id]);
  const dailyActivity = dailyActivityCell(account, now);
  const official = officialCurrentMatch(account, officialCurrent);
  const excluded = keepaliveExcludedIds === null ? null : keepaliveExcludedIds.has(account.id);
  const refreshedAt = isUsableTimestamp(account.refreshedAt) ? account.refreshedAt : null;
  const refreshExpiresAt = isUsableTimestamp(account.refreshExpiresAt) ? account.refreshExpiresAt : null;
  const lastUsedAt = isUsableTimestamp(account.lastUsedAt) ? account.lastUsedAt : null;
  const createdAt = isUsableTimestamp(account.createdAt) ? account.createdAt : null;
  const checkedIn = checkinMap?.[account.id];
  const reloginReason = account.needsReloginReason?.trim();

  return {
    id: account.id,
    name: displayName(account),
    identity: accountIdentity(account),
    variant,
    variantText: variantLabel(variant),
    enterprise: account.isEnterprise === true,

    expiryText: formatExpiryRemaining(expiresAt, now) ?? EMPTY_TEXT,
    expiryTitle: clockTitle(expiresAt),
    expiryTone: expiryTone(expiresAt, now, keepaliveDays ?? DEFAULT_KEEPALIVE_DAYS),
    expiryAt: expiresAt,
    expired,
    expiringWithin7Days,
    refreshedText: formatElapsedSince(refreshedAt, now) ?? EMPTY_TEXT,
    refreshedTitle: clockTitle(refreshedAt),
    refreshedAt,
    refreshExpiryText: formatExpiryRemaining(refreshExpiresAt, now) ?? EMPTY_TEXT,
    refreshExpiryTitle: clockTitle(refreshExpiresAt),
    reloginText: reloginText(account),
    needsRelogin: account.needsRelogin === true,
    reloginReason: reloginReason || null,
    failureAttempts: failure?.attempts ?? 0,
    failureRetryText: failureRetryText(failure),
    failureRetryTitle: failure?.detail || null,
    keepaliveExcludedText: keepaliveExcludedText(excluded),
    keepaliveExcluded: excluded,

    creditTotalText: creditTotalText(credit),
    creditPackageText: creditPackageText(credit),
    creditUpdatedText: formatDateTime(creditUpdatedAtMap?.[account.id]),
    creditStatusText: creditStatus.text,
    creditStatusTitle: creditStatus.title,
    creditFailed: creditStatus.failed,
    creditDanger: creditStatus.danger,
    creditRemainingValue:
      credit?.ok === true && typeof credit.totalRemaining === "number" ? credit.totalRemaining : null,

    lastUsedText: formatLastUsedAgo(lastUsedAt, now) ?? EMPTY_TEXT,
    lastUsedTitle: clockTitle(lastUsedAt),
    lastUsedAt,
    lastUsedClientText: lastUsedClientLabel(account.lastUsedClient),
    createdText: formatDate(createdAt),
    createdAt,
    checkinText: checkedIn === true ? "今日已签到" : checkedIn === false ? "今日未签到" : EMPTY_TEXT,
    checkedIn: typeof checkedIn === "boolean" ? checkedIn : null,
    travelText: travel.text,
    travelTitle: travel.title,
    dailyActivityText: dailyActivity.text,
    dailyActivityTitle: dailyActivity.title,
    dailyActivityRunnable: dailyActivity.runnable,

    credentialText: credentialText(account),
    officialCurrentText: official === null ? EMPTY_TEXT : official ? "是" : "否",
  };
}

/** 批量构造（账号库顺序原样保留，排序交给 `sortOverviewRows`）。 */
export function buildOverviewRows(
  accounts: readonly AccountMeta[],
  inputs: {
    creditMap?: Record<string, CreditExpiry>;
    creditFailureMap?: Record<string, CreditFailureState>;
  },
  now: number,
  context: OverviewContext = {},
): OverviewRow[] {
  return accounts.map((account) =>
    buildOverviewRow(account, inputs.creditMap?.[account.id], inputs.creditFailureMap?.[account.id], now, context),
  );
}

/* -------------------------------------------------------------------------- */
/* 跳转                                                                        */
/* -------------------------------------------------------------------------- */

/* -------------------------------------------------------------------------- */
/* 跳转                                                                        */
/* -------------------------------------------------------------------------- */

/** 账号页的跳转地址：带上 `focus`，由账号页滚动到对应卡片并高亮。 */
export function accountFocusPath(accountId: string): string {
  return `/?focus=${encodeURIComponent(accountId)}`;
}

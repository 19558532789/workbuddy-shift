/**
 * 账号总览页的行构造（R14 T02 整页重写）。
 *
 * # 职责
 *
 * 本模块只做一件事：把「账号 + 各种快照」组装成**一行** `OverviewRow`（展示就绪）。
 * 「某个格子怎么写」在 `overview-fields.ts`，「这一行是什么状态、徽标怎么排」在
 * `overview-status.ts`，「怎么排序 / 筛选 / 汇总」在 `overview-sort.ts`。
 * 拆开是为了三件事各自都能用固定输入断言，也为了守住仓库的 500 行结构阈值。
 *
 * # 为什么行构造是纯函数
 *
 * 一行里绝大多数是派生值（还剩几天、算不算临期、第二行三段说什么）。本仓库 Vitest 跑在
 * node 环境（不引 jsdom），判定写进 `.tsx` 就只能靠人工看截图。因此组件只负责摆放，
 * 口径全部在这里，且都能用固定 `now` 断言。
 *
 * # 口径来源（不新造第二套）
 *
 * | 字段 | 来源 |
 * | --- | --- |
 * | 名称 / 邮箱 / 档位 / 企业版 / 标记 / 到期 | `AccountMeta`（`get_accounts`） |
 * | 积分 / 上次成功刷新 / 失败分级 | `stores/accounts` 的 `creditMap` / `creditUpdatedAtMap` / `creditFailureMap` |
 * | 手动 / 后台最近一次 | T01 的 `get_refresh_activity`（见 `overview-activity.ts`） |
 * | 保活开关 / 仅临期 / 排除名单 | `getAutoCheckinConfig` |
 * | 信封解密两个开关 / 平台探测 | `getCredentialConfig` |
 * | 今日签到 / 旅行 | `getCheckinStatus` / `getTravelStatus`（仅国内版） |
 * | 官方客户端当前账号 | `AppStatus.current`（跨档位无法判定 → 「—」） |
 *
 * # 只读
 *
 * 本模块不发请求、不写任何东西：入参全是页面已经取到的快照。
 */

import { DEFAULT_KEEPALIVE_DAYS } from "@/components/account-info/renewal-status";
import { displayName } from "@/lib/account-display";
import { classifyCreditFailure } from "@/lib/api/credit-failure";
import { isUsableTimestamp } from "@/lib/format";
import type { AccountMeta, CreditExpiry, RefreshActivityAccount, TravelStatus, WbVariant } from "@/lib/types";
import { accountVariant, variantLabel } from "@/lib/variant";
import type { CreditFailureState } from "@/stores/accounts";

import { activityView, latestActivityAt, shortDate, type ActivityView } from "./overview-activity";
import {
  checkinSegment,
  creditDisplay,
  creditRetryText,
  credentialExpiryState,
  expiryRatio,
  expiryText,
  expiryTitle,
  identityText,
  lastUsedSegment,
  markText,
  officialCurrentMatch,
  type CheckinSegment,
  type CreditTone,
  type ExpiryTone,
  type LastUsedSegment,
  type OfficialCurrentAccount,
} from "./overview-fields";
import {
  evaluateStatus,
  SEVERITY_RANK,
  type OverviewBadge,
  type OverviewSeverity,
  type OverviewSuggestion,
  type StatusFacts,
} from "./overview-status";

/** 公开的类型也从这里透出：调用方只需 import 一个模块。 */
export type { CheckinSegment, CreditTone, ExpiryTone, LastUsedSegment, OfficialCurrentAccount };

/** 「临期」窗口：7 天（与汇总 pill 的「7 天内到期」同源）。 */
export const EXPIRING_SOON_DAYS = 7;
const DAY_MS = 86_400_000;
const EXPIRING_SOON_MS = EXPIRING_SOON_DAYS * DAY_MS;

/** 行构造的补充输入（页面已把签到 / 旅行 / 保活 / 凭据配置取回来了）。 */
export interface OverviewContext {
  /** 账号 id → 最近一次积分查询**成功**的时刻（store 的 `creditUpdatedAtMap`）。 */
  creditUpdatedAtMap?: Record<string, number>;
  /** 账号 id → 积分查询在途（区分「查询中」与「没有数据」）。 */
  creditLoadingMap?: Record<string, boolean>;
  /** 账号 id → 今日是否已签到（`undefined` = 未知 / 未查）。 */
  checkinMap?: Record<string, boolean>;
  /** 账号 id → 今日旅行状态（仅国内版会查）。 */
  travelMap?: Record<string, TravelStatus>;
  /** 账号 id → 手动 / 后台最近一次续期（T01 回包按 id 建索引）。 */
  activityMap?: Record<string, RefreshActivityAccount>;
  /** 保活排除名单；`null` / 缺省 = 配置还没读到（不猜「参与」）。 */
  keepaliveExcludedIds?: ReadonlySet<string> | null;
  /** 设置里的 `keepalive_days`；缺省按出厂 7 天分级。 */
  keepaliveDays?: number | null;
  /** 「仅在临期时续期」；`null` = 配置未读到。 */
  keepaliveOnlyWhenDue?: boolean | null;
  /** 信封「只读解密」开关；`null` = 配置未读到（按后端默认「开」处理）。 */
  envelopeReadable?: boolean | null;
  /** 信封 + 本机平台探测失败。 */
  envelopeProbeFailed?: boolean;
  /** 官方客户端当前登录账号；`null` / 缺省 = 未知。 */
  officialCurrent?: OfficialCurrentAccount | null;
}

/**
 * 总览的一行（全部为**展示就绪**的字符串；组件不再做任何 `??` 兜底）。
 *
 * 缺失口径只写一次：以后改文案只改本模块与 `overview-fields`，不会出现「表里一处、卡片一处」。
 */
export interface OverviewRow {
  id: string;
  /** 显示名（备注优先，`displayName`）。 */
  name: string;
  /** 身份行：邮箱脱敏 / 手机号脱敏 / `UID · ***后 6 位`，永不为空。 */
  identity: string;
  variant: WbVariant;
  variantText: string;
  /** 企业版（`isEnterprise`）。 */
  enterprise: boolean;
  enterpriseName: string | null;
  /** 用户标记文本（已剔除过期标记）；`null` = 无标记。 */
  mark: string | null;

  /* 到期列 --------------------------------------------------------------- */
  /** 「还剩 24 天」/「已过期 2 天」/「凭据已吊销」/「凭据状态待确认」/「到期时间未知」。 */
  expiryText: string;
  /** 绝对日期 `12/29`；吊销 / 待确认或未知时为 `null`（原始时间只进 tooltip）。 */
  expiryDate: string | null;
  expiryTone: ExpiryTone;
  /** 细条比例 0–1；`null` = 不画条（未知、吊销或待确认）。 */
  expiryRatio: number | null;
  /** 本地记录的到期时刻；吊销 / 待确认也保留不清空（诊断信息）。 */
  expiryAt: number | null;
  /** 悬停全文：本地记录的到期时间 + 状态说明 + 最近检查时刻。 */
  expiryTitle: string | null;
  expired: boolean;
  /** 未来 7 天内到期（不含已过期）：汇总 pill 与筛选口径。 */
  expiringWithin7Days: boolean;

  /* 状态 ----------------------------------------------------------------- */
  severity: OverviewSeverity;
  severityRank: number;
  /** 已按优先级排序的徽标（组件截前 2 + 「+N」）。 */
  badges: OverviewBadge[];
  /** 建议行；`null` = 正常组 / 该状态刻意不给建议。 */
  suggestion: OverviewSuggestion | null;
  needsAction: boolean;

  /* 第二行三段 ----------------------------------------------------------- */
  manual: ActivityView;
  auto: ActivityView;
  lastUsed: LastUsedSegment;
  checkin: CheckinSegment;

  /* 积分位 --------------------------------------------------------------- */
  creditText: string;
  creditTone: CreditTone;
  creditTitle: string | null;
  creditFailed: boolean;
  /** 排序用的剩余积分；`不限量` → `Number.POSITIVE_INFINITY`；`null` = 无数据。 */
  creditValue: number | null;

  /* 排序辅助 ------------------------------------------------------------- */
  createdAt: number | null;
  /** 最近活动时刻（手动 / 后台 / 切号 / 上次刷新取最大）；`null` = 全无。 */
  lastActivityAt: number | null;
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
    creditLoadingMap,
    checkinMap,
    travelMap,
    activityMap,
    keepaliveExcludedIds = null,
    keepaliveDays,
    keepaliveOnlyWhenDue = null,
    envelopeReadable = null,
    envelopeProbeFailed = false,
    officialCurrent = null,
  } = context;

  const variant = accountVariant(account);
  // ISS-12 状态优先：吊销 / 待确认账号不再上倒计时，原始 `expiresAt` 保留在记录里不清空。
  const credentialState = credentialExpiryState(account);
  const stale = credentialState !== "normal";
  const expiresAt = isUsableTimestamp(account.expiresAt) ? account.expiresAt : null;
  const remainingMs = expiresAt === null ? null : expiresAt - now;
  const expired = !stale && remainingMs !== null && remainingMs <= 0;
  const configuredKeepaliveDays = keepaliveDays ?? null;
  const effectiveKeepaliveDays = configuredKeepaliveDays ?? DEFAULT_KEEPALIVE_DAYS;
  // 保活关闭时不再按阈值报「临期」（关了还催就是自相矛盾，规格 #21）。
  const keepaliveClosed = configuredKeepaliveDays !== null && configuredKeepaliveDays <= 0;
  const expiringSoon =
    !expired &&
    !keepaliveClosed &&
    remainingMs !== null &&
    remainingMs > 0 &&
    remainingMs <= Math.max(1, effectiveKeepaliveDays) * DAY_MS;
  const expiringWithin7Days =
    !expired && remainingMs !== null && remainingMs > 0 && remainingMs <= EXPIRING_SOON_MS;

  const activity = activityMap?.[account.id];
  const manual = activityView(activity?.lastManual ?? null, now, "manual");
  const auto = activityView(activity?.lastAuto ?? null, now, "auto");
  const lastUsed = lastUsedSegment(account, now);
  const official = officialCurrentMatch(account, officialCurrent);
  const excluded = keepaliveExcludedIds === null ? null : keepaliveExcludedIds.has(account.id);
  const envelopeBlocked = account.credentialKind === "envelope" && envelopeReadable === false;
  const displayedCredit = creditDisplay(credit, failure, creditLoadingMap?.[account.id] === true, envelopeBlocked);
  const refreshOutcome = account.refreshOutcome;
  const legacyCreditFailure =
    credit && credit.ok === false ? classifyCreditFailure(credit.error ?? "积分查询失败") : null;

  const facts: StatusFacts = {
    needsRelogin: account.needsRelogin === true,
    needsReloginConfirmed: account.needsReloginConfirmed === true,
    credentialKind: account.credentialKind,
    envelopeReadable,
    envelopeProbeFailed: account.credentialKind === "envelope" && envelopeProbeFailed,
    atRest: refreshOutcome === "skipped_at_rest",
    liveUnreadable: refreshOutcome === "skipped_live_unreadable",
    // #12：这一轮没发请求、是官方客户端自己在续（Q8 词表里的 `active_client`）。
    activeClient: refreshOutcome === "active_client",
    officialInUse: official === true,
    expired,
    expiryRemainingText: expiryText(expiresAt, now),
    expiringSoon,
    keepaliveDays: configuredKeepaliveDays,
    excluded,
    onlyWhenDue: keepaliveOnlyWhenDue,
    creditKind: failure?.kind ?? legacyCreditFailure?.kind ?? null,
    creditAttempts: failure?.attempts ?? 0,
    creditMessage: failure?.message ?? legacyCreditFailure?.message ?? null,
    creditRetryText: creditRetryText(failure),
    creditNever: displayedCredit.never,
  };
  const status = evaluateStatus(facts);
  const expiryTone: ExpiryTone = stale
    ? credentialState === "revoked"
      ? "expired"
      : "unknown"
    : expired
      ? "expired"
      : expiringSoon
        ? "soon"
        : expiresAt === null
          ? "unknown"
          : "normal";
  const relativeText = expiryText(expiresAt, now);

  return {
    id: account.id,
    name: displayName(account),
    identity: identityText(account),
    variant,
    variantText: variantLabel(variant),
    enterprise: account.isEnterprise === true,
    enterpriseName: account.enterpriseName?.trim() ? account.enterpriseName.trim() : null,
    mark: markText(account, now),

    expiryText: stale ? (credentialState === "revoked" ? "凭据已吊销" : "凭据状态待确认") : relativeText,
    expiryDate: stale ? null : shortDate(expiresAt),
    expiryTone,
    expiryRatio: stale ? null : expiryRatio(expiresAt, now),
    expiryAt: expiresAt,
    expiryTitle: expiryTitle(credentialState, expiresAt, stale ? null : relativeText, account.lastCheckedAt, now),
    expired,
    expiringWithin7Days,

    severity: status.severity,
    severityRank: SEVERITY_RANK[status.severity],
    badges: status.badges,
    suggestion: status.suggestion,
    needsAction: status.needsAction,

    manual,
    auto,
    lastUsed,
    checkin: checkinSegment(account, checkinMap?.[account.id], travelMap?.[account.id]),

    creditText: displayedCredit.text,
    creditTone: displayedCredit.tone,
    creditTitle: displayedCredit.title,
    creditFailed: displayedCredit.failed,
    creditValue: displayedCredit.value,

    createdAt: isUsableTimestamp(account.createdAt) ? account.createdAt : null,
    lastActivityAt: latestActivityAt([manual.at, auto.at, lastUsed.at, account.refreshedAt]),
  };
}

/** 批量构造（账号库顺序原样保留，排序交给 `overview-sort`）。 */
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

/** T01 回包 → 按账号 id 的索引（查不到记录的账号不在索引里 → 第二行显示「无记录」）。 */
export function indexRefreshActivity(
  snapshot: { accounts: readonly RefreshActivityAccount[] } | null | undefined,
): Record<string, RefreshActivityAccount> {
  const index: Record<string, RefreshActivityAccount> = {};
  for (const entry of snapshot?.accounts ?? []) index[entry.accountId] = entry;
  return index;
}

/** 账号页的精准跳转地址：带 `focus`，由账号页切档位 + 滚动到卡片 + 高亮 2 秒并消费参数。 */
export function accountFocusPath(accountId: string): string {
  return `/?focus=${encodeURIComponent(accountId)}`;
}

/**
 * 名称的哪种「激活」该走精准跳转。
 *
 * - Ctrl/⌘ + 鼠标单击：`ctrlKey` / `metaKey`；
 * - 键盘：聚焦名称后按 Enter 会合成一次 `click`，其 `detail` 为 0（鼠标单击 >= 1）。
 *
 * 普通鼠标单击（不含修饰键、detail >= 1）返回 false：总览行/名称不再做普通跳转，
 * 账号页入口保留在侧边栏与页头。抽成纯函数是为了在 node 环境的组件测试里锁住这条语义。
 */
export function nameActivationFocuses(event: {
  ctrlKey?: boolean;
  metaKey?: boolean;
  detail?: number;
}): boolean {
  return Boolean(event.ctrlKey || event.metaKey || event.detail === 0);
}

/** 账号页（不带定位参数）：侧边栏/页头的普通入口用这个，不强制滚动。 */
export const ACCOUNTS_PATH = "/";

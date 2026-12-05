/**
 * 总览页的列表操作：排序 / 筛选 / 汇总 / 分组（R14 T02）。
 *
 * # 为什么和 `overview-model.ts` 分开
 *
 * 行构造负责「一行说什么」，本模块负责「这些行怎么排、留哪些、汇总几个数、分成哪两组」。
 * 入参完全不同（前者是账号 + 快照，后者是构造好的行），拆开后各自都能用固定输入断言；
 * 也避免单文件越过仓库的 500 行结构阈值（`scripts/check-structure.mjs`）。
 *
 * # 口径
 *
 * - **缺失值恒排最后**，不随排序种类变化：没有数据不是「最晚」，排第一屏只会让人误读；
 * - 「需处理优先」= 严重度降序，同级按到期升序（最快到期的先看），缺到期时间排同级最后；
 * - 汇总 pill **永远按全库**统计，不随筛选跳动（否则「共 N 个账号」会跟着筛选变）；
 * - 分组只有两组：「需要处理」（不可折叠）与「状态正常」（可收起）。
 */

import { SEVERITY_RANK, type OverviewSeverity } from "./overview-status";
import type { OverviewRow } from "./overview-model";

/* -------------------------------------------------------------------------- */
/* 排序                                                                        */
/* -------------------------------------------------------------------------- */

/** 6 种排序（规格 §6，顺序即下拉菜单顺序）。 */
export type OverviewSortKey =
  | "needsAction"
  | "expiry"
  | "recentActivity"
  | "name"
  | "credits"
  | "recent";

/** 菜单与触发器文案。 */
export const OVERVIEW_SORT_LABELS: Readonly<Record<OverviewSortKey, string>> = {
  needsAction: "需处理优先",
  expiry: "到期最近",
  recentActivity: "最近活动",
  name: "账号名",
  credits: "积分最高",
  recent: "最近添加",
};

/** 下拉顺序（与规格 §6 列举顺序一致）。 */
export const OVERVIEW_SORT_KEYS: readonly OverviewSortKey[] = [
  "needsAction",
  "expiry",
  "recentActivity",
  "name",
  "credits",
  "recent",
];

/** 缺省排序：先看最需要处理的账号。 */
export const DEFAULT_OVERVIEW_SORT: OverviewSortKey = "needsAction";

/** 稳定的中文名比较（拼音序），并列时用 id 兜底，保证结果可断言。 */
function compareName(left: OverviewRow, right: OverviewRow): number {
  const byName = left.name.localeCompare(right.name, "zh-Hans-CN");
  if (byName !== 0) return byName;
  return left.id.localeCompare(right.id);
}

/** 数值维度：缺失恒排最后；有值时按方向比较。 */
function compareNullable(a: number | null, b: number | null, direction: 1 | -1): number {
  if (a === null && b === null) return 0;
  if (a === null) return 1;
  if (b === null) return -1;
  if (a === b) return 0;
  return a < b ? -direction : direction;
}

/**
 * 排序（不改原数组）。
 *
 * 「需处理优先」不看方向：严重度降序 + 到期升序是固定组合，所以这里直接实现成一条规则，
 * 而不是套一个 `dir` 参数——一个方向翻转会把「最该处理的」翻到最下面，那是 bug 而不是选项。
 * 其余 5 种排序的方向也固定（到期最近 = 升序、最近活动 / 积分最高 / 最近添加 = 降序、账号名 = 拼音升序）。
 */
export function sortOverviewRows(
  rows: readonly OverviewRow[],
  sort: OverviewSortKey,
): OverviewRow[] {
  const next = [...rows];
  switch (sort) {
    case "expiry":
      return next.sort((left, right) => compareNullable(left.expiryAt, right.expiryAt, 1) || compareName(left, right));
    case "recentActivity":
      return next.sort(
        (left, right) => compareNullable(left.lastActivityAt, right.lastActivityAt, -1) || compareName(left, right),
      );
    case "credits":
      return next.sort(
        (left, right) => compareNullable(left.creditValue, right.creditValue, -1) || compareName(left, right),
      );
    case "recent":
      return next.sort(
        (left, right) => compareNullable(left.createdAt, right.createdAt, -1) || compareName(left, right),
      );
    case "name":
      return next.sort(compareName);
    default:
      return next.sort((left, right) => {
        const bySeverity = SEVERITY_RANK[right.severity] - SEVERITY_RANK[left.severity];
        if (bySeverity !== 0) return bySeverity;
        const byExpiry = compareNullable(left.expiryAt, right.expiryAt, 1);
        if (byExpiry !== 0) return byExpiry;
        return compareName(left, right);
      });
  }
}

/* -------------------------------------------------------------------------- */
/* 筛选                                                                        */
/* -------------------------------------------------------------------------- */

/** 顶部筛选：全部 / 只看要处理的 / 国内版 / 国际版。 */
export type OverviewFilter = "all" | "attention" | "cn" | "ai";

/** 按钮顺序（规格 §6）。 */
export const OVERVIEW_FILTERS: readonly OverviewFilter[] = ["all", "attention", "cn", "ai"];

export const OVERVIEW_FILTER_LABELS: Readonly<Record<OverviewFilter, string>> = {
  all: "全部",
  attention: "只看要处理的",
  cn: "国内版",
  ai: "国际版",
};

/** 「只看要处理的」= 严重度不是 `normal`（含信封需开解密、保活关闭 / 排除、积分异常）。 */
export function isAttentionRow(row: OverviewRow): boolean {
  return row.severity !== "normal";
}

/** 按筛选条件过滤（`all` 复制一份，避免调用方误改原数组）。 */
export function filterOverviewRows(rows: readonly OverviewRow[], filter: OverviewFilter): OverviewRow[] {
  switch (filter) {
    case "cn":
      return rows.filter((row) => row.variant === "cn");
    case "ai":
      return rows.filter((row) => row.variant === "ai");
    case "attention":
      return rows.filter(isAttentionRow);
    default:
      return [...rows];
  }
}

/* -------------------------------------------------------------------------- */
/* 分组                                                                        */
/* -------------------------------------------------------------------------- */

/** 两组：需要处理（默认展开、不可折叠）/ 状态正常（默认展开、可收起）。 */
export interface OverviewGroups {
  attention: OverviewRow[];
  normal: OverviewRow[];
}

/**
 * 拆组。
 *
 * 入参应当是**已排序**的行：组内顺序沿用排序结果，两组各自保持同一套排序口径
 * （例如「到期最近」时，正常组也按到期升序，不因为换了组就换一套顺序）。
 */
export function groupOverviewRows(rows: readonly OverviewRow[]): OverviewGroups {
  const attention: OverviewRow[] = [];
  const normal: OverviewRow[] = [];
  for (const row of rows) {
    if (row.needsAction) attention.push(row);
    else normal.push(row);
  }
  return { attention, normal };
}

/* -------------------------------------------------------------------------- */
/* 汇总                                                                        */
/* -------------------------------------------------------------------------- */

/** 顶部 pill 的计数（永远按全库，不随筛选变化）。 */
export interface OverviewSummary {
  total: number;
  /** 需重登（含已确认吊销）。 */
  needsRelogin: number;
  /** 未来 7 天内到期（不含已过期）。 */
  expiring7Days: number;
  /** 积分查询失败（有失败记录 / 上次结果是失败）。 */
  creditAbnormal: number;
  /** 需要处理的账号数（含凭据 / 保活 / 官方客户端占用等所有非正常态）。 */
  needsAction: number;
}

/** 汇总计数（口径固定）。 */
export function summarizeOverview(rows: readonly OverviewRow[]): OverviewSummary {
  let needsRelogin = 0;
  let expiring7Days = 0;
  let creditAbnormal = 0;
  let needsAction = 0;
  for (const row of rows) {
    if (row.severity === "revoked" || row.severity === "relogin") needsRelogin += 1;
    if (row.expiringWithin7Days) expiring7Days += 1;
    if (row.creditFailed) creditAbnormal += 1;
    if (row.needsAction) needsAction += 1;
  }
  return { total: rows.length, needsRelogin, expiring7Days, creditAbnormal, needsAction };
}

/** 汇总 pill 的展示模型（顺序固定：需重登 → 7 天内 → 积分异常 → 共 N）。 */
export interface OverviewPill {
  key: string;
  label: string;
  value: number;
  tone: "danger" | "warning" | "neutral" | "info";
}

/**
 * pill 列表。
 *
 * - 计数为 0 的异常 pill 仍然显示（`需重登 0`），用户要能确认「确实没有」，
 *   与「没统计这一项」区分开；
 * - 全库都正常时补一个蓝色正反馈 pill（规格 #30），文案是「N 个账号都正常」。
 */
export function overviewPills(summary: OverviewSummary): OverviewPill[] {
  const pills: OverviewPill[] = [
    {
      key: "relogin",
      label: "需重登",
      value: summary.needsRelogin,
      tone: summary.needsRelogin > 0 ? "danger" : "neutral",
    },
    {
      key: "expiring",
      label: "7 天内到期",
      value: summary.expiring7Days,
      tone: summary.expiring7Days > 0 ? "warning" : "neutral",
    },
    {
      key: "credit",
      label: "积分异常",
      value: summary.creditAbnormal,
      tone: summary.creditAbnormal > 0 ? "warning" : "neutral",
    },
    { key: "total", label: "共", value: summary.total, tone: "neutral" },
  ];
  if (summary.total > 0 && summary.needsAction === 0) {
    pills.push({ key: "healthy", label: "个账号都正常", value: summary.total, tone: "info" });
  }
  return pills;
}

/** 一行的严重度（供测试与调试读取，避免用例里手抄序号表）。 */
export function rowSeverity(row: OverviewRow): OverviewSeverity {
  return row.severity;
}

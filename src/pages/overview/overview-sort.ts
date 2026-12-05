/**
 * 账号总览的列表操作：排序 / 筛选 / 汇总（纯函数，Q29）。
 *
 * # 为什么和 `overview-model.ts` 分开
 *
 * 行构造（`buildOverviewRow`）负责「一行的每个格子写什么」，本模块负责「这一堆行怎么
 * 排、留哪些、汇总几个数」。两件事的入参完全不同（前者是账号 + 快照，后者是已经构造
 * 好的行），拆开后各自都能用固定 `now` / 固定行断言；也避免单文件超过仓库 500 行门禁
 * （`scripts/check-structure.mjs`）。
 *
 * # 口径
 *
 * - **缺失值恒排最后**，不随方向翻转：没有数据不是「最晚」；
 * - 「需关注」= 需重登 / 已过期 / 7 天内到期 / 积分查询失败；
 * - 汇总行永远按**全库**统计，不受筛选影响（否则「共 N 个账号」会随筛选跳动）。
 */

import type { OverviewRow } from "./overview-model";

/* -------------------------------------------------------------------------- */
/* 排序                                                                        */
/* -------------------------------------------------------------------------- */

/** 可排序的列。至少覆盖：账号名、到期剩余、上次切号、积分。 */
export type OverviewSortKey = "name" | "expiry" | "lastUsed" | "credits" | "refreshed" | "created";

export type SortDirection = "asc" | "desc";

export interface OverviewSort {
  key: OverviewSortKey;
  dir: SortDirection;
}

/** 列头文案（排序按钮的可访问名也用它）。 */
export const OVERVIEW_SORT_LABELS: Record<OverviewSortKey, string> = {
  name: "账号",
  expiry: "到期剩余",
  lastUsed: "上次切号",
  credits: "积分总额",
  refreshed: "上次刷新",
  created: "创建时间",
};

/** 缺省排序：先看「最快到期」，最需要处理的一眼可见。 */
export const DEFAULT_OVERVIEW_SORT: OverviewSort = { key: "expiry", dir: "asc" };

/** 每个维度第一次点下去的默认方向：时间/数量类「越大越靠前」，到期「越近越靠前」。 */
const DEFAULT_DIRECTION: Record<OverviewSortKey, SortDirection> = {
  name: "asc",
  expiry: "asc",
  lastUsed: "desc",
  credits: "desc",
  refreshed: "desc",
  created: "desc",
};

/** 点列头：非当前列 → 切到该列（用默认方向）；当前列 → 只翻转方向。 */
export function nextOverviewSort(current: OverviewSort, key: OverviewSortKey): OverviewSort {
  if (current.key === key) return { key, dir: current.dir === "asc" ? "desc" : "asc" };
  return { key, dir: DEFAULT_DIRECTION[key] };
}

/** 某一维度的排序值；`null` = 该行没有这个数据。 */
function sortValue(row: OverviewRow, key: OverviewSortKey): number | null {
  switch (key) {
    case "expiry":
      return row.expiryAt;
    case "lastUsed":
      return row.lastUsedAt;
    case "credits":
      return row.creditRemainingValue;
    case "refreshed":
      return row.refreshedAt;
    case "created":
      return row.createdAt;
    default:
      return null;
  }
}

/**
 * 排序（不改原数组）。
 *
 * 三条口径：
 * 1. **缺失值恒排最后**，不随方向翻转 —— 「没有数据」不是「最晚/最早」，
 *    否则降序时一屏的「—」会顶到最上面；
 * 2. 同值按显示名（中文排序）再按 id 兜底，保证结果稳定、可断言；
 * 3. 名称列直接用 `localeCompare`（不转数字），其余列按数值比较。
 */
export function sortOverviewRows(rows: readonly OverviewRow[], sort: OverviewSort): OverviewRow[] {
  const factor = sort.dir === "asc" ? 1 : -1;
  return [...rows].sort((left, right) => {
    if (sort.key !== "name") {
      const a = sortValue(left, sort.key);
      const b = sortValue(right, sort.key);
      if (a === null && b !== null) return 1;
      if (a !== null && b === null) return -1;
      if (a !== null && b !== null && a !== b) return (a - b) * factor;
    } else {
      const byName = left.name.localeCompare(right.name, "zh-Hans-CN");
      if (byName !== 0) return byName * factor;
    }
    const tieName = left.name.localeCompare(right.name, "zh-Hans-CN");
    if (tieName !== 0) return tieName;
    return left.id.localeCompare(right.id);
  });
}

/* -------------------------------------------------------------------------- */
/* 筛选                                                                        */
/* -------------------------------------------------------------------------- */

/** 顶部筛选：全部 / 需关注 / 国内版 / 国际版。 */
export type OverviewFilter = "all" | "attention" | "cn" | "ai";

export const OVERVIEW_FILTERS: readonly OverviewFilter[] = ["all", "attention", "cn", "ai"];

export const OVERVIEW_FILTER_LABELS: Record<OverviewFilter, string> = {
  all: "全部",
  attention: "需关注",
  cn: "国内版",
  ai: "国际版",
};

/**
 * 「需关注」= 需重登 **或** 已过期/7 天内到期 **或** 积分失败。
 *
 * 已过期也算关注项（凭据已死，比「快到期」更该处理）；汇总行的「7 天内到期」
 * 只统计**尚未过期**的那部分，两者刻意不同口径：过期的不该被叫「7 天内到期」。
 */
export function isAttentionRow(row: OverviewRow): boolean {
  return row.needsRelogin || row.expired || row.expiringWithin7Days || row.creditFailed;
}

/** 按筛选条件过滤（`all` 直接返回原数组，不复制）。 */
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
/* 汇总                                                                        */
/* -------------------------------------------------------------------------- */

/** 顶部一行汇总的计数。 */
export interface OverviewSummary {
  total: number;
  /** 需重登（含已确认吊销）。 */
  needsRelogin: number;
  /** 未来 7 天内到期（不含已过期）。 */
  expiring7Days: number;
  /** 积分查询失败（有失败记录）。 */
  creditFailed: number;
}

/** 汇总计数（口径固定，不受筛选影响：顶部说的是「全库有多少」）。 */
export function summarizeOverview(rows: readonly OverviewRow[]): OverviewSummary {
  let needsRelogin = 0;
  let expiring7Days = 0;
  let creditFailed = 0;
  for (const row of rows) {
    if (row.needsRelogin) needsRelogin += 1;
    if (row.expiringWithin7Days) expiring7Days += 1;
    if (row.creditFailed) creditFailed += 1;
  }
  return { total: rows.length, needsRelogin, expiring7Days, creditFailed };
}

/** 汇总行文案：「共 N 个账号 · 需重登 X · 7 天内到期 Y · 积分异常 Z」。 */
export function overviewSummaryText(summary: OverviewSummary): string {
  return (
    `共 ${summary.total} 个账号 · 需重登 ${summary.needsRelogin} · ` +
    `7 天内到期 ${summary.expiring7Days} · 积分异常 ${summary.creditFailed}`
  );
}

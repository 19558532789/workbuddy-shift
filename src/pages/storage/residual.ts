/**
 * 「客户端已删除」会话的提示条与批量清理口径（R9-06）。
 *
 * 三个概念必须分清，页面文案与清理目标都从这里取，避免各处自己数：
 * - **软删除（N）**：WorkBuddy 数据库里 `deleted_at` 非空的会话；
 * - **有残留（M）**：上面这些会话里盘上还留着正文 / 索引的条数 —— 只有它们能释放空间；
 * - **残留体积（X）**：这 M 条的 `total()` 之和，只累加**存在**的子项。
 *
 * 实测本机 109 条软删除里 108 条只剩数据库行，所以提示条必须按「M + X」说话，
 * 按 N 说话会让用户以为能腾出几十兆。
 */

import type { StorageCleanTarget, StorageScan, StorageSession } from "@/lib/types";

import { formatBytes } from "./format";

/** 客户端运行时的禁用原因：运行中删文件会被客户端写回，等于白删。 */
export const RESIDUAL_CLEAN_BLOCKED =
  "客户端正在运行：请先退出 WorkBuddy 再清理残留文件（运行中删除会被客户端写回）";

/**
 * R7-07：一条残留文件都没有时的文案（带条数）。
 *
 * 这种情况没有可释放空间，但行本身是可清理的脏数据 —— 所以文案从 R9-06 的
 * 「无需清理」改成「可一键清理」，并配一个删数据库行的按钮。
 */
export function residualRowOnlyNote(count: number): string {
  return `${count} 条仅剩数据库行（0 B），可一键清理`;
}

/**
 * 会话资产还没加载完时的禁用原因。
 *
 * 批量目标来自会话资产（逐条看子项是否存在），没读完就等于「目标为空」，
 * 这时点下去只会得到一条「没有可清理项」的错误。宁可先禁用。
 */
export const RESIDUAL_SESSIONS_LOADING = "正在读取会话资产：读完才能确定清哪几条，请稍候";

/** 清理范围说明：说清「只清文件、不删行、不改删除状态」，避免用户以为在恢复会话。 */
export const RESIDUAL_CLEAN_SCOPE_NOTE =
  "清理只移除残留正文与索引，保留数据库行；不会改变 WorkBuddy 的删除状态";

/**
 * 「清理全部已删除行」的范围说明（R7-05 改法 4 / R7-07）。
 *
 * 这条入口与「清理残留文件」语义相反：它会删数据库行，所以必须单独说明，
 * 并提示「0 B、腾不出空间」——否则用户以为能释放体积。
 */
export const RESIDUAL_ROW_DELETE_SCOPE_NOTE =
  "「清理全部已删除行」删除的是数据库行本身（这些行已经没有文件，0 B、腾不出空间），只清本档位；云端同步开启时可能被重新拉回";

/** 这条会话是否有可清理的残留：客户端已删除，且盘上还有文件。 */
export function isResidualSession(session: StorageSession): boolean {
  return session.rowStatus === "softDeleted" && session.files > 0;
}

/**
 * 「清理残留文件」的批量目标。
 *
 * - 只选 `softDeleted && files > 0`：仅数据库行没有可释放空间，孤儿不是「已删除会话」；
 * - `entries` 只放实际存在的 kind：把缺失子项传给服务端只会换来一条失败记录；
 * - 不带 `deleteRow`：默认不删数据库行，由确认框里的复选框显式打开。
 */
export function residualTargets(sessions: StorageSession[]): StorageCleanTarget[] {
  return sessions.filter(isResidualSession).map((session) => ({
    kind: "session" as const,
    id: session.id,
    entries: session.entries.filter((entry) => entry.exists).map((entry) => entry.kind),
  }));
}

/**
 * 确认框勾选「同时删除数据库行」后重写请求体。
 *
 * 只动 `kind === "session"` 的目标，其它目标（分类、冗余副本）原样保留：
 * 同一批里的非会话目标没有「数据库行」这个概念。
 */
export function withDeleteRow(
  targets: StorageCleanTarget[],
  deleteRow: boolean,
): StorageCleanTarget[] {
  return targets.map((target) => (target.kind === "session" ? { ...target, deleteRow } : target));
}

/** 提示条的派生视图：出现条件、是否有按钮、按钮是否禁用，全部由这里决定。 */
export interface ResidualBannerView {
  /** `softDeleted > 0` 才显示：没有已删除会话时不打扰用户。 */
  visible: boolean;
  /** N：客户端已删除的会话条数。 */
  count: number;
  /** M：其中仍有残留文件的条数。 */
  withFiles: number;
  /** X：残留体积（只含存在的子项）。 */
  bytes: number;
  /** 有残留才给「清理残留文件」按钮；「仅数据库行」没有可释放的东西。 */
  showCleanButton: boolean;
  cleanDisabled: boolean;
  cleanDisabledReason: string | null;
  /** R7-07：`withFiles === 0` 时的说明文案（「N 条仅剩数据库行（0 B），可一键清理」）。 */
  rowOnlyNote: string | null;
  /** R7-07：`withFiles === 0` 时给「一键清理已删除行」入口（删数据库行）。 */
  showRowOnlyButton: boolean;
  rowOnlyDisabled: boolean;
  rowOnlyDisabledReason: string | null;
}

/** 派生提示条所需的额外输入（扫描结果之外的部分）。 */
export interface ResidualBannerInput {
  /**
   * 会话资产是否已加载。
   *
   * 批量目标要逐条看「哪些子项真的存在」，读不到就等于目标为空 —— 此时按钮必须禁用，
   * 否则点下去只会得到一条「没有可清理项」的错误。默认 `true`（已加载）。
   */
  sessionsLoaded?: boolean;
}

/**
 * 从扫描结果派生提示条视图。
 *
 * 纯函数：扫描数据没到（`null`）时一律不显示，避免首帧闪一条「检测到 0 个会话」。
 */
export function residualBanner(
  scan: StorageScan | null,
  input: ResidualBannerInput = {},
): ResidualBannerView {
  const counts = scan?.sessions.counts;
  const count = counts?.softDeleted ?? 0;
  const withFiles = counts?.softDeletedWithFiles ?? 0;
  const bytes = counts?.softDeletedBytes ?? 0;
  const visible = count > 0;
  const showCleanButton = visible && withFiles > 0;
  /**
   * R7-07 / R7-05 改法 4：`withFiles === 0` 时入口从「清文件」换成「清已删除行」；
   * 但这条入口在有残留时也要留着（清单要求「残留提示条 + 动作栏」两个入口），
   * 所以只要有已删除行就一直给按钮，只是文案不同。
   */
  const showRowOnlyButton = visible;
  const running = scan?.clientRunning === true;
  const sessionsLoaded = input.sessionsLoaded ?? true;
  // 客户端运行中的原因优先：那是硬约束，加载中只是还没好。
  const cleanReason = !showCleanButton
    ? null
    : running
      ? RESIDUAL_CLEAN_BLOCKED
      : sessionsLoaded
        ? null
        : RESIDUAL_SESSIONS_LOADING;
  const rowOnlyReason = !showRowOnlyButton
    ? null
    : running
      ? RESIDUAL_CLEAN_BLOCKED
      : sessionsLoaded
        ? null
        : RESIDUAL_SESSIONS_LOADING;
  return {
    visible,
    count,
    withFiles,
    bytes,
    showCleanButton,
    cleanDisabled: cleanReason !== null,
    cleanDisabledReason: cleanReason,
    // R7-07：只剩数据库行时不是「无需清理」，而是「可一键清理」，文案必须带条数。
    rowOnlyNote: visible && withFiles === 0 ? residualRowOnlyNote(count) : null,
    showRowOnlyButton,
    rowOnlyDisabled: rowOnlyReason !== null,
    rowOnlyDisabledReason: rowOnlyReason,
  };
}

/**
 * 提示条正文：
 * - 有残留 → 「检测到 N 个会话已删除；其中 M 个仍有残留文件，占用 X」；
 * - 只剩数据库行 → 「N 条仅剩数据库行（0 B），可一键清理」（R7-07）。
 */
export function residualSummary(view: ResidualBannerView): string {
  if (view.withFiles === 0) return residualRowOnlyNote(view.count);
  return `检测到 ${view.count} 个会话已在 WorkBuddy 中删除；其中 ${view.withFiles} 个仍有残留文件，占用 ${formatBytes(view.bytes)}`;
}

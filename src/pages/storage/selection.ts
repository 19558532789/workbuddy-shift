/**
 * 会话资产行级多选的纯函数（R7-05）。
 *
 * 选择状态是 `Set<string>`（会话 id），与展开态、子项勾选互相独立。所有函数都不持有
 * React 状态，方便单测直接断言集合形状；UI 层只负责把事件翻译成本模块的调用。
 *
 * 两条口径：
 * - 表头「全选」作用于**当前筛选的全部 N 条**，不只 200 条截断内渲染的部分；
 * - 筛选 / 搜索 / 排序变化不清空已选：被筛掉的 id 保留在集合里，UI 另行提示数量。
 */

import type { StorageSession } from "@/lib/types";

/** 反选：可见项翻转，不可见（已被筛掉）的已选项原样保留。 */
export function invertSelection(
  visibleIds: readonly string[],
  selected: ReadonlySet<string>,
): Set<string> {
  const visible = new Set(visibleIds);
  const next = new Set<string>();
  for (const id of visibleIds) {
    if (!selected.has(id)) next.add(id);
  }
  for (const id of selected) {
    if (!visible.has(id)) next.add(id);
  }
  return next;
}

/** 全选当前筛选结果：可见 id 全部纳入，集合外已选项保留。 */
export function selectAllInFilter(
  visible: readonly StorageSession[],
  selected: ReadonlySet<string>,
): Set<string> {
  const next = new Set(selected);
  for (const session of visible) next.add(session.id);
  return next;
}

/** 单行反选（Ctrl/Cmd+Click 与普通点击共用）。 */
export function toggleRow(selected: ReadonlySet<string>, id: string): Set<string> {
  const next = new Set(selected);
  if (next.has(id)) {
    next.delete(id);
  } else {
    next.add(id);
  }
  return next;
}

/**
 * Shift+Click 范围选：以锚点到目标在当前 `shown`（已筛后排）顺序之间的区间并入集合。
 * 锚点缺失 / 不在当前顺序里时退化为只选目标行。区间外的已选项保留。
 */
export function rangeSelect(
  shown: readonly string[],
  anchorId: string | null,
  targetId: string,
  current: ReadonlySet<string>,
): Set<string> {
  const next = new Set(current);
  next.add(targetId);
  const anchor = anchorId ?? targetId;
  const start = shown.indexOf(anchor);
  const end = shown.indexOf(targetId);
  if (start < 0 || end < 0) return next;
  const lo = Math.min(start, end);
  const hi = Math.max(start, end);
  for (let index = lo; index <= hi; index += 1) next.add(shown[index]);
  return next;
}

/**
 * 组内全选 / 取消全选：只动该组的 id。
 *
 * 返回新集合；`allSelected` 为真时把整组移出选择（组头复选框再次点击的语义），
 * 否则整组并入 —— 组外已选项一律保留。
 */
export function toggleGroupSelection(
  selected: ReadonlySet<string>,
  groupIds: readonly string[],
): Set<string> {
  const next = new Set(selected);
  const allSelected = groupIds.length > 0 && groupIds.every((id) => next.has(id));
  for (const id of groupIds) {
    if (allSelected) next.delete(id);
    else next.add(id);
  }
  return next;
}

/** 组内全选：只返回该组会话 id（与整表选择互不串扰）。 */
export function selectGroupIds(group: readonly StorageSession[]): string[] {
  return group.map((session) => session.id);
}

/** 动作栏统计：条数 / 合计字节 / 仅数据库行条数 / 存活会话条数（确认框二次确认用）。 */
export interface SelectionSummary {
  count: number;
  bytes: number;
  /** `files === 0` 的条数：这些行没有可释放的残留文件。 */
  rowOnly: number;
  /** `files > 0` 的条数：「只清残留文件」真正能作用的条数。 */
  filesOnlyCount: number;
  /** `rowStatus === "live"` 的条数：误删存活会话必须在确认框里点出。 */
  liveCount: number;
}

export function summarizeSelection(
  sessions: readonly StorageSession[],
  selected: ReadonlySet<string>,
): SelectionSummary {
  let bytes = 0;
  let rowOnly = 0;
  let filesOnlyCount = 0;
  let liveCount = 0;
  let count = 0;
  for (const session of sessions) {
    if (!selected.has(session.id)) continue;
    count += 1;
    bytes += session.bytes;
    if (session.files === 0) rowOnly += 1;
    else filesOnlyCount += 1;
    if (session.rowStatus === "live") liveCount += 1;
  }
  return { count, bytes, rowOnly, filesOnlyCount, liveCount };
}

/** 已选但不在当前筛选结果内的条数（保留选择、另行提示）。 */
export function hiddenSelectionCount(
  sessions: readonly StorageSession[],
  selected: ReadonlySet<string>,
): number {
  if (selected.size === 0) return 0;
  let visible = 0;
  for (const session of sessions) {
    if (selected.has(session.id)) visible += 1;
  }
  return selected.size - visible;
}

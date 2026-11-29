/**
 * 会话资产的内存排序与分组（R7-08）。
 *
 * 数据已在内存，不新增后端字段；先筛后排，排序 / 分组都不改选择集合。所有比较以 `id`
 * 作为最终 tiebreak，避免同值行在刷新后跳动。分组模式（`project` / `status`）不再套
 * 200 条截断，组头统计等于组内求和。
 *
 * 方向语义（清单 R7-08 改法 2）：
 * - `updatedAt` / `bytes` / `files` / `liveCopies` 两个方向都可选（`isDirectionalKey`）；
 * - `priority` / `project` / `status` / `title` 的顺序由各自规则**固定**，
 *   切升降序不改变它们的次序（否则「清理优先级」被反成「最后清」）。
 */

import type { PersistedPreferenceOptions } from "@/lib/persisted-preference";
import type { StorageSession } from "@/lib/types";

export type SortKey =
  | "updatedAt"
  | "bytes"
  | "priority"
  | "project"
  | "status"
  | "title"
  | "files"
  | "liveCopies";

export type SortDir = "desc" | "asc";

export interface SortPreference {
  key: SortKey;
  dir: SortDir;
}

export const SORT_KEYS: { key: SortKey; label: string; hint: string }[] = [
  { key: "updatedAt", label: "最近更新", hint: "按最后更新时间排序（默认降序）" },
  { key: "bytes", label: "体积", hint: "按资产包体积排序，找占空间大件" },
  { key: "priority", label: "清理优先级", hint: "0 B 软删行 → 正文缺失 → 部分缺失 → 孤儿 → 正常" },
  { key: "project", label: "按项目分组", hint: "按工作目录聚合，组头可全选本组" },
  { key: "status", label: "按状态分组", hint: "按数据库行状态聚合，组头可全选本组" },
  { key: "title", label: "标题", hint: "A→Z；「(无标题)」/「(仅残留文件)」固定置底" },
  { key: "files", label: "文件数", hint: "按文件个数排序" },
  { key: "liveCopies", label: "存活副本", hint: "按同组存活副本数排序" },
];

/** 可翻转方向的键：其余键的次序是规则的一部分，不随升降序变化。 */
const DIRECTIONAL_KEYS: readonly SortKey[] = ["updatedAt", "bytes", "files", "liveCopies"];

/** 分组模式（按组渲染 + 组头全选），与普通列表渲染互斥。 */
const GROUPING_KEYS: readonly SortKey[] = ["project", "status"];

export function isDirectionalKey(key: SortKey): boolean {
  return DIRECTIONAL_KEYS.includes(key);
}

export function isGroupingKey(key: SortKey): boolean {
  return GROUPING_KEYS.includes(key);
}

/** 每个键首次选中时的默认方向：体积 / 文件数 / 副本数看「最大的」，标题看 A→Z。 */
export function defaultDirFor(key: SortKey): SortDir {
  if (key === "title") return "asc";
  if (key === "priority" || key === "project" || key === "status") return "asc";
  return "desc";
}

/** 状态分组顺序（与清单 R7-08 的枚举一致）：存活 → 已删除 → 无行。 */
const STATUS_ORDER: Record<StorageSession["rowStatus"], number> = {
  live: 0,
  softDeleted: 1,
  none: 2,
};

const STATUS_GROUP_LABELS: Record<StorageSession["rowStatus"], string> = {
  live: "存活",
  softDeleted: "已删除",
  none: "无行",
};

/** 空工作目录在「按项目分组」里固定置底：它不是项目，不该占住列表最前。 */
export const NO_PROJECT_LABEL = "（无工作目录）";

/**
 * 优先级档位（固定 5 档，同级按 bytes 降序）：
 * 0 = 0 B 软删行（删了不心疼、也没空间可省，先清掉让列表干净）
 * 1 = 正文缺失 → 2 = 部分缺失 → 3 = 孤儿残留 → 4 = 正常。
 */
export function priorityRank(session: StorageSession): number {
  if (session.rowStatus === "softDeleted" && session.files === 0) return 0;
  if (session.presence === "bodyMissing") return 1;
  if (session.presence === "partial") return 2;
  if (session.presence === "orphan") return 3;
  return 4;
}

/** 标题占位行（无标题 / 仅残留文件）在标题排序里固定置底。 */
export function isPlaceholderTitle(title: string): boolean {
  const trimmed = title.trim();
  return trimmed === "" || trimmed === "（无标题）" || trimmed === "(无标题)" || trimmed === "(仅残留文件)";
}

function compareTitle(a: StorageSession, b: StorageSession): number {
  const aPlaceholder = isPlaceholderTitle(a.title);
  const bPlaceholder = isPlaceholderTitle(b.title);
  if (aPlaceholder !== bPlaceholder) return aPlaceholder ? 1 : -1;
  return a.title.localeCompare(b.title, "zh-CN");
}

/** 工作目录比较：空值置底（升序）。 */
function compareCwd(a: StorageSession, b: StorageSession): number {
  const aCwd = a.cwd.trim();
  const bCwd = b.cwd.trim();
  if (aCwd === "" && bCwd === "") return 0;
  if (aCwd === "") return 1;
  if (bCwd === "") return -1;
  return aCwd.localeCompare(bCwd);
}

function compareByKey(a: StorageSession, b: StorageSession, key: SortKey): number {
  switch (key) {
    case "updatedAt":
      return a.updatedAt - b.updatedAt;
    case "bytes":
      return a.bytes - b.bytes;
    case "files":
      return a.files - b.files;
    case "liveCopies":
      return a.liveCopies - b.liveCopies;
    case "priority": {
      const rankDelta = priorityRank(a) - priorityRank(b);
      if (rankDelta !== 0) return rankDelta;
      // 同档位按 bytes 降序（定义见清单 R7-08 改法 2）。
      return b.bytes - a.bytes;
    }
    case "project":
      return compareCwd(a, b);
    case "status": {
      const delta = STATUS_ORDER[a.rowStatus] - STATUS_ORDER[b.rowStatus];
      if (delta !== 0) return delta;
      return b.bytes - a.bytes;
    }
    case "title":
      return compareTitle(a, b);
  }
}

/**
 * 排序入口：返回新数组，不改原列表。
 *
 * `dir` 只作用于方向可翻转的键（`isDirectionalKey`）；固定顺序的键忽略 `dir`，
 * 保证「清理优先级 / 项目 / 状态 / 标题」的次序与定义一致。
 */
export function sortSessions(
  list: readonly StorageSession[],
  key: SortKey,
  dir: SortDir,
): StorageSession[] {
  const flip = isDirectionalKey(key) && dir === "asc" ? 1 : isDirectionalKey(key) ? -1 : 1;
  return [...list].sort((a, b) => {
    const cmp = compareByKey(a, b, key);
    if (cmp !== 0) return flip * cmp;
    // 最终 tiebreak：id 升序，保证同值行稳定（刷新后不跳动）。
    return a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
  });
}

/** 分组结果：组头「N 条 · X MB」+ 组内会话；组内顺序沿用排序结果。 */
export interface SessionGroup {
  key: string;
  label: string;
  sessions: StorageSession[];
  count: number;
  bytes: number;
  files: number;
  /** 组内 `softDeleted` 条数（组头提示「其中 K 条仅数据库行」用）。 */
  rowOnly: number;
}

/** 分组的键：`project` 用工作目录（空归「（无工作目录）」），`status` 用 rowStatus。 */
function groupKeyOf(session: StorageSession, key: SortKey): string {
  if (key === "project") return session.cwd.trim() === "" ? NO_PROJECT_LABEL : session.cwd;
  if (key === "status") return session.rowStatus;
  // 非分组键：整表一组（单组渲染时不需要组头，调用方按 `isGroupingKey` 决定是否分组）。
  return "";
}

function groupLabelOf(key: SortKey, groupKey: string): string {
  if (key === "status") {
    return STATUS_GROUP_LABELS[groupKey as StorageSession["rowStatus"]] ?? groupKey;
  }
  if (key !== "project") return "全部会话";
  return groupKey || NO_PROJECT_LABEL;
}

/** 按 `project` / `status` 聚合；非分组键返回单组（整表一组）。 */
export function groupSessions(list: readonly StorageSession[], key: SortKey): SessionGroup[] {
  const order: string[] = [];
  const groups = new Map<string, StorageSession[]>();
  for (const session of list) {
    const groupKey = groupKeyOf(session, key);
    const existing = groups.get(groupKey);
    if (existing === undefined) {
      groups.set(groupKey, [session]);
      order.push(groupKey);
    } else {
      existing.push(session);
    }
  }
  return order.map((groupKey) => {
    const sessions = groups.get(groupKey) ?? [];
    const bytes = sessions.reduce((sum, session) => sum + session.bytes, 0);
    const files = sessions.reduce((sum, session) => sum + session.files, 0);
    const rowOnly = sessions.filter((session) => session.files === 0).length;
    return {
      key: groupKey,
      label: groupLabelOf(key, groupKey),
      sessions,
      count: sessions.length,
      bytes,
      files,
      rowOnly,
    };
  });
}

/** 持久化值解析：`key:dir`；非法值返回 null（由持久化层回落默认）。 */
export function parseSortPreference(raw: string): SortPreference | null {
  const [key, dir] = raw.split(":");
  const keyValid = SORT_KEYS.some((item) => item.key === key);
  if (!keyValid || (dir !== "asc" && dir !== "desc")) return null;
  return { key: key as SortKey, dir };
}

export function serializeSortPreference(value: SortPreference): string {
  return `${value.key}:${value.dir}`;
}

export const DEFAULT_SORT_PREFERENCE: SortPreference = { key: "updatedAt", dir: "desc" };

/**
 * 排序偏好的 localStorage 描述（复用 `persisted-preference`，与 `sessions.client` 同风格）。
 * 键 `workbuddy-shift.storage.sort`，值 `key:dir`；损坏 / 缺省回落默认「最近更新 · 降序」。
 */
export const STORAGE_SORT_PREFERENCE: PersistedPreferenceOptions<SortPreference> = {
  key: "workbuddy-shift.storage.sort",
  fallback: DEFAULT_SORT_PREFERENCE,
  parse: parseSortPreference,
  serialize: serializeSortPreference,
  eventName: "workbuddy-shift:storage-sort-changed",
};

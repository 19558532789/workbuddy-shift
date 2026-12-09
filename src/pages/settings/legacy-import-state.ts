import type {
  LegacyGroupClass,
  LegacyGroupPreview,
  LegacyImportSummary,
} from "@/lib/types";

/**
 * 旧版关联导入的**纯展示逻辑**：分类词表、计数装配、能否执行。
 *
 * 抽出来的原因与 `sections.ts` 相同：这些判断既要出现在卡片里，也要被用例直接锁住。
 * 放在组件里就只能靠渲染断言，改一个文案就得改测试。
 */

/** 四类分类 → 界面文案（顺序即展示顺序：先能导的，再跳过的，最后有损的）。 */
export const LEGACY_CLASS_ORDER: LegacyGroupClass[] = [
  "importable",
  "exists",
  "conflict",
  "baselineUnrecoverable",
];

export const LEGACY_CLASS_LABEL: Record<LegacyGroupClass, string> = {
  importable: "可导入",
  exists: "已存在（跳过）",
  conflict: "冲突（整体跳过）",
  baselineUnrecoverable: "历史进度不可恢复",
};

/** 分类的语义色调：可导入=中性强调，已存在=弱，冲突=警告，不可恢复=注意。 */
export const LEGACY_CLASS_TONE: Record<LegacyGroupClass, string> = {
  importable: "text-foreground",
  exists: "text-muted-foreground",
  conflict: "text-amber-600",
  baselineUnrecoverable: "text-amber-600",
};

/** 一类的计数（从汇总里取，避免界面自己再数一遍）。 */
export function classCount(
  summary: LegacyImportSummary,
  groupClass: LegacyGroupClass,
): number {
  switch (groupClass) {
    case "importable":
      return summary.importable;
    case "exists":
      return summary.exists;
    case "conflict":
      return summary.conflict;
    default:
      return summary.baselineUnrecoverable;
  }
}

/** 只返回计数非零的类（空类不占一行，避免「0 组冲突」这类噪音）。 */
export function nonEmptyClasses(summary: LegacyImportSummary): LegacyGroupClass[] {
  return LEGACY_CLASS_ORDER.filter((groupClass) => classCount(summary, groupClass) > 0);
}

/**
 * 本次会写入的组数（按用户的「是否导入历史进度不可恢复的组」选择）。
 *
 * 与 core 的口径一致：`importable` 恒导入；`baselineUnrecoverable` 只在勾选时导入
 * （勾选时也只写成员关系 + 仍能证明的那几对进度）。
 */
export function groupsToImport(
  summary: LegacyImportSummary,
  importUnrecoverable: boolean,
): number {
  return summary.importable + (importUnrecoverable ? summary.baselineUnrecoverable : 0);
}

/**
 * 汇总行里「冲突整组跳过」的文案；`conflict = 0` 时返回 `null`（不渲染该段）。
 *
 * 计数取自后端汇总 `summary.conflict`，前端不另数一遍。冲突组在预览阶段已整组跳过，
 * 永远不会进入提交载荷（载荷只有 `{ importUnrecoverable }`），所以默认折叠冲突组
 * 不会造成误写。
 */
export function conflictSkipLabel(summary: LegacyImportSummary): string | null {
  return summary.conflict > 0 ? `${summary.conflict} 组因冲突整组跳过` : null;
}

/**
 * 确认按钮是否可用：没有任何可写入的组时禁用（点下去必然只得到「0 组」）。
 *
 * 注意 `conflict` / `exists` **不**让按钮可用：它们本来就不写盘，全是这两类时
 * 导入是一次空操作，让用户点只会以为「没生效」。
 */
export function canApply(
  summary: LegacyImportSummary,
  importUnrecoverable: boolean,
): boolean {
  return groupsToImport(summary, importUnrecoverable) > 0;
}

/** 回执里的一句话总结（成功 toast 与卡片正文共用同一句）。 */
export function reportSummaryLine(report: {
  importedGroups: number;
  importedMembers: number;
  skippedGroups: number;
  unrecoverableBaselines: number;
}): string {
  const base = `导入 ${report.importedGroups} 组 / ${report.importedMembers} 个成员，跳过 ${report.skippedGroups} 组`;
  if (report.unrecoverableBaselines <= 0) return base;
  return `${base}；${report.unrecoverableBaselines} 处历史同步进度不可恢复`;
}

// ---------------------------------------------------------------------------
// 列表分组 / 折叠 / 限条数（Q14）
//
// 后端已经把每组分好类（`preview.groups[].class`），界面原先却把四类混在一个平铺列表里：
// 160 组时 141 行「已存在（跳过）」把真正要看的两行信息（本次写入几组、19 组冲突）埋掉。
// 这里把这套「按类分组 → 默认折叠哪些类 → 每类只渲染前 N 条」的判断抽成纯函数，
// 组件只负责渲染，用例直接锁住口径。
// ---------------------------------------------------------------------------

/** 组内默认渲染条数：超过就折到「显示全部 N 组」（四类共用，防「冲突 300 组」再次撑爆）。 */
export const LEGACY_GROUP_PAGE_SIZE = 20;

/**
 * 默认折叠的分类：`exists`（已存在，幂等跳过）与 `conflict`（冲突，整组跳过）都属于
 * 「本次不写盘」的噪音——19 组冲突曾经把整屏撑满，把真正要看的「本次写入几组」埋掉。
 *
 * 折叠不等于藏起来：两类的计数仍出现在上方汇总行（冲突段文案见 [`conflictSkipLabel`]），
 * 汇总行的「查看」按钮会展开冲突分组并滚动定位到它；用户也可以随时手动展开整段。
 *
 * 折叠安全依据：导入提交载荷只有 `{ importUnrecoverable }`，`exists` / `conflict` 组
 * 在预览阶段就被整组跳过、永远不写入，因此默认折叠不会让任何一组被误写。
 *
 * `importable` / `baselineUnrecoverable` 仍默认展开——它们是真的会写盘（或保留成员
 * 关系）的类别，用户必须在动手前看见。不要凭早期「冲突必须默认展开」的旧注释把
 * `conflict` 从这个列表里改回去。
 */
export const LEGACY_CLASS_DEFAULT_COLLAPSED: readonly LegacyGroupClass[] = ["exists", "conflict"];

/**
 * `exists` 类的固定说明。
 *
 * 这一类每行的 `reason` 都是同一句（后端固定文案），逐行重复 141 遍毫无信息量，
 * 折到组标题下面说一次即可。
 */
export const LEGACY_EXISTS_HINT =
  "新库里已有内容一致的组，已跳过（幂等）；这一类不写入任何内容。";

/** 一类分组的界面载体：分类 + 该类全部组（类内保持后端原顺序）。 */
export interface LegacyClassBucket {
  class: LegacyGroupClass;
  label: string;
  groups: LegacyGroupPreview[];
}

/**
 * 按 [`LEGACY_CLASS_ORDER`] 把预览分组，空类不出现。
 *
 * 只做「分桶 + 丢弃空桶」，不排序类内顺序：类内的先后是后端的判断顺序，界面不重排。
 */
export function groupPreviewByClass(groups: LegacyGroupPreview[]): LegacyClassBucket[] {
  const buckets = new Map<LegacyGroupClass, LegacyGroupPreview[]>();
  for (const groupClass of LEGACY_CLASS_ORDER) {
    buckets.set(groupClass, []);
  }
  for (const group of groups) {
    // 后端将来加了新分类时不要静默丢掉这一组：未知类按「冲突」口径落到最后一类会误导，
    // 因此这里显式只认四类，未知值忽略（前端 `LegacyGroupClass` 是四值联合，理论上不可达）。
    const bucket = buckets.get(group.class);
    if (!bucket) continue;
    bucket.push(group);
  }
  return LEGACY_CLASS_ORDER.filter((groupClass) => (buckets.get(groupClass) ?? []).length > 0).map(
    (groupClass) => ({
      class: groupClass,
      label: LEGACY_CLASS_LABEL[groupClass],
      groups: buckets.get(groupClass) ?? [],
    }),
  );
}

/** 一类是否默认展开（由 [`LEGACY_CLASS_DEFAULT_COLLAPSED`] 决定）。 */
export function classDefaultExpanded(groupClass: LegacyGroupClass): boolean {
  return !LEGACY_CLASS_DEFAULT_COLLAPSED.includes(groupClass);
}

/** 按默认口径应当展开的分类（入参是已过滤空类的桶）。 */
export function defaultExpandedClasses(
  buckets: readonly LegacyClassBucket[],
): LegacyGroupClass[] {
  return buckets.filter((bucket) => classDefaultExpanded(bucket.class)).map((bucket) => bucket.class);
}

/**
 * 组内限条数：默认只给前 [`LEGACY_GROUP_PAGE_SIZE`] 条，`showAll` 时全量。
 *
 * 返回 `hidden` 是为了让界面直接说清「还有多少没显示」（按钮文案是「显示全部 N 组」，
 * N 取该类总数，不用再算一遍）。
 */
export function paginateGroups(
  groups: readonly LegacyGroupPreview[],
  showAll: boolean,
): { visible: LegacyGroupPreview[]; hidden: number } {
  if (showAll || groups.length <= LEGACY_GROUP_PAGE_SIZE) {
    return { visible: [...groups], hidden: 0 };
  }
  return {
    visible: groups.slice(0, LEGACY_GROUP_PAGE_SIZE),
    hidden: groups.length - LEGACY_GROUP_PAGE_SIZE,
  };
}


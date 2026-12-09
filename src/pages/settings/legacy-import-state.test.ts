import { describe, expect, it } from "vitest";

import type { LegacyGroupClass, LegacyGroupPreview, LegacyImportSummary } from "@/lib/types";

import {
  LEGACY_GROUP_PAGE_SIZE,
  canApply,
  classCount,
  conflictSkipLabel,
  defaultExpandedClasses,
  groupPreviewByClass,
  groupsToImport,
  nonEmptyClasses,
  paginateGroups,
  reportSummaryLine,
} from "./legacy-import-state";

function summary(overrides: Partial<LegacyImportSummary> = {}): LegacyImportSummary {
  return {
    groups: 0,
    members: 0,
    importable: 0,
    exists: 0,
    conflict: 0,
    baselineUnrecoverable: 0,
    importableMembers: 0,
    recoverableBaselines: 0,
    unrecoverableBaselines: 0,
    ...overrides,
  };
}

/** 一个分类预览行（字段与后端 `LegacyGroupPreview` 一致，只关心用到的几项）。 */
function group(
  groupId: string,
  groupClass: LegacyGroupClass,
  overrides: Partial<LegacyGroupPreview> = {},
): LegacyGroupPreview {
  return {
    groupId,
    variant: "cn",
    createdAt: 0,
    members: 2,
    pairBases: 1,
    recoverableBaselines: 1,
    class: groupClass,
    reason: `${groupId} 的理由`,
    ...overrides,
  };
}

describe("旧版关联导入的展示逻辑", () => {
  it("四类计数从汇总里取，不重数一遍", () => {
    const data = summary({ importable: 2, exists: 1, conflict: 3, baselineUnrecoverable: 4 });
    expect(classCount(data, "importable")).toBe(2);
    expect(classCount(data, "exists")).toBe(1);
    expect(classCount(data, "conflict")).toBe(3);
    expect(classCount(data, "baselineUnrecoverable")).toBe(4);
  });

  it("零计数的分类不占行", () => {
    const data = summary({ importable: 2, conflict: 1 });
    expect(nonEmptyClasses(data)).toEqual(["importable", "conflict"]);
  });

  it("会写入的组数随「是否导入不可恢复组」变化", () => {
    const data = summary({ importable: 2, baselineUnrecoverable: 3 });
    expect(groupsToImport(data, false)).toBe(2);
    expect(groupsToImport(data, true)).toBe(5);
  });

  it("汇总行只在冲突非零时给出「N 组因冲突整组跳过」", () => {
    expect(conflictSkipLabel(summary({ conflict: 19 }))).toBe("19 组因冲突整组跳过");
    expect(conflictSkipLabel(summary({ conflict: 0 }))).toBeNull();
  });

  it("只有已存在/冲突时不允许执行（点下去必然是空操作）", () => {
    const onlySkips = summary({ exists: 4, conflict: 2 });
    expect(canApply(onlySkips, true)).toBe(false);

    const withImportable = summary({ importable: 1, exists: 4 });
    expect(canApply(withImportable, false)).toBe(true);
  });

  it("不勾选时不可恢复组不让按钮变可用", () => {
    const data = summary({ baselineUnrecoverable: 2 });
    expect(canApply(data, false)).toBe(false);
    expect(canApply(data, true)).toBe(true);
  });

  it("回执文案把不可恢复的进度说清楚", () => {
    expect(
      reportSummaryLine({
        importedGroups: 2,
        importedMembers: 5,
        skippedGroups: 1,
        unrecoverableBaselines: 0,
      }),
    ).toBe("导入 2 组 / 5 个成员，跳过 1 组");
    expect(
      reportSummaryLine({
        importedGroups: 2,
        importedMembers: 5,
        skippedGroups: 1,
        unrecoverableBaselines: 3,
      }),
    ).toContain("3 处历史同步进度不可恢复");
  });
});

describe("旧版关联预览的分组展示（Q14）", () => {
  it("按 LEGACY_CLASS_ORDER 分组，空类不出现", () => {
    const buckets = groupPreviewByClass([
      group("g-c1", "conflict"),
      group("g-i1", "importable"),
      group("g-b1", "baselineUnrecoverable"),
    ]);
    expect(buckets.map((bucket) => bucket.class)).toEqual([
      "importable",
      "conflict",
      "baselineUnrecoverable",
    ]);
    expect(buckets.map((bucket) => bucket.label)).toEqual([
      "可导入",
      "冲突（整体跳过）",
      "历史进度不可恢复",
    ]);
    // 四类里没有内容的 `exists` 不产生小节。
    expect(buckets.some((bucket) => bucket.class === "exists")).toBe(false);
  });

  it("160 组（141 已存在 / 19 冲突）只分成两个桶，且类内保持后端原顺序", () => {
    const groups: LegacyGroupPreview[] = [];
    for (let index = 0; index < 19; index += 1) {
      groups.push(group(`conflict-${String(index).padStart(2, "0")}`, "conflict"));
    }
    for (let index = 0; index < 141; index += 1) {
      groups.push(group(`exists-${String(index).padStart(3, "0")}`, "exists"));
    }

    const buckets = groupPreviewByClass(groups);
    expect(buckets).toHaveLength(2);
    const exists = buckets.find((bucket) => bucket.class === "exists");
    const conflict = buckets.find((bucket) => bucket.class === "conflict");
    expect(exists?.groups).toHaveLength(141);
    expect(conflict?.groups).toHaveLength(19);
    // 顺序沿用 `LEGACY_CLASS_ORDER`：已存在（跳过）在冲突之前，但组内不重排。
    expect(buckets.map((bucket) => bucket.class)).toEqual(["exists", "conflict"]);
    expect(conflict?.groups[0]?.groupId).toBe("conflict-00");
    expect(exists?.groups[0]?.groupId).toBe("exists-000");
    expect(exists?.groups[140]?.groupId).toBe("exists-140");
  });

  it("空输入返回空数组（不渲染任何小节）", () => {
    expect(groupPreviewByClass([])).toEqual([]);
  });

  it("默认折叠「已存在」与「冲突」，只展开可导入与不可恢复两类", () => {
    const buckets = groupPreviewByClass([
      group("g-i1", "importable"),
      group("g-e1", "exists"),
      group("g-c1", "conflict"),
      group("g-b1", "baselineUnrecoverable"),
    ]);
    const expanded = defaultExpandedClasses(buckets);
    expect(expanded).toEqual(["importable", "baselineUnrecoverable"]);
    // 冲突组整组跳过、永不写入：默认折叠，但汇总行计数 + 「查看」按钮仍能定位到它。
    expect(expanded).not.toContain("conflict");
    expect(expanded).not.toContain("exists");
  });

  it("组内默认只渲染前 20 条，其余折到「显示全部」", () => {
    expect(LEGACY_GROUP_PAGE_SIZE).toBe(20);
    const many = Array.from({ length: 141 }, (_, index) => group(`exists-${index}`, "exists"));

    const collapsed = paginateGroups(many, false);
    expect(collapsed.visible).toHaveLength(20);
    expect(collapsed.hidden).toBe(121);

    const expanded = paginateGroups(many, true);
    expect(expanded.visible).toHaveLength(141);
    expect(expanded.hidden).toBe(0);

    // 类内条数不超过上限时不需要「显示全部」。
    const few = paginateGroups(many.slice(0, 20), false);
    expect(few.visible).toHaveLength(20);
    expect(few.hidden).toBe(0);
  });

  it("限条数不改动入参数组（界面可能重复渲染同一份 preview）", () => {
    const many = Array.from({ length: 25 }, (_, index) => group(`g-${index}`, "conflict"));
    const before = many.length;
    paginateGroups(many, false);
    expect(many).toHaveLength(before);
    expect(many[0]?.groupId).toBe("g-0");
  });
});

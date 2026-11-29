import { describe, expect, it } from "vitest";

import type { StorageSession } from "@/lib/types";

import {
  hiddenSelectionCount,
  invertSelection,
  rangeSelect,
  selectAllInFilter,
  selectGroupIds,
  summarizeSelection,
  toggleGroupSelection,
  toggleRow,
} from "./selection";

/** 测试数据全部本地构造，不读真实 `~/.workbuddy`。 */
function makeSession(id: string, overrides: Partial<StorageSession> = {}): StorageSession {
  return {
    id,
    uid: "u-1",
    title: `标题 ${id}`,
    cwd: "D:/proj",
    updatedAt: 1_700_000_000_000,
    variant: "cn",
    rowStatus: "live",
    presence: "present",
    redundant: false,
    groupId: null,
    liveCopies: 1,
    bytes: 1024,
    files: 2,
    entries: [],
    ...overrides,
  };
}

const LIST = ["s1", "s2", "s3", "s4", "s5"];

describe("toggleRow", () => {
  it("未选 → 选中；已选 → 取消；不动其它项", () => {
    const first = toggleRow(new Set(), "s2");
    expect([...first]).toEqual(["s2"]);
    const second = toggleRow(first, "s2");
    expect(second.size).toBe(0);

    const keep = toggleRow(new Set(["s1", "s3"]), "s3");
    expect([...keep]).toEqual(["s1"]);
  });

  it("返回新集合，不改入参（React state 需要新引用）", () => {
    const current = new Set(["s1"]);
    const next = toggleRow(current, "s2");
    expect(current).toEqual(new Set(["s1"]));
    expect(next).not.toBe(current);
  });
});

describe("selectAllInFilter", () => {
  it("把当前筛选的全部 N 条纳入，并保留筛选外的已选项", () => {
    const visible = LIST.map((id) => makeSession(id));
    const next = selectAllInFilter(visible, new Set(["hidden-1", "s1"]));
    expect(next.size).toBe(6);
    expect([...next].sort()).toEqual(["hidden-1", "s1", "s2", "s3", "s4", "s5"]);
  });

  it("作用域是传入的全部筛选结果，与渲染截断无关（250 条全进）", () => {
    const visible = Array.from({ length: 250 }, (_, index) => makeSession(`s${index}`));
    const next = selectAllInFilter(visible, new Set());
    expect(next.size).toBe(250);
  });

  it("筛选结果为空时不清掉已有选择", () => {
    const next = selectAllInFilter([], new Set(["s1"]));
    expect([...next]).toEqual(["s1"]);
  });
});

describe("rangeSelect", () => {
  it("向前范围（锚点在上）：区间内全部并入，区间外保留", () => {
    const next = rangeSelect(LIST, "s2", "s4", new Set(["outside"]));
    expect([...next].sort()).toEqual(["outside", "s2", "s3", "s4"]);
  });

  it("向后范围（锚点在下）：同样按 `shown` 顺序取区间", () => {
    const next = rangeSelect(LIST, "s4", "s2", new Set());
    expect([...next].sort()).toEqual(["s2", "s3", "s4"]);
  });

  it("锚点缺失时退化为只选目标行", () => {
    expect([...rangeSelect(LIST, null, "s3", new Set())]).toEqual(["s3"]);
  });

  it("锚点不在当前顺序里（已被筛掉）时只选目标行，不猜区间", () => {
    expect([...rangeSelect(LIST, "gone", "s3", new Set())]).toEqual(["s3"]);
  });

  it("范围来自当前 `shown` 顺序（排序变化后区间跟着变）", () => {
    const reordered = ["s5", "s4", "s3", "s2", "s1"];
    const next = rangeSelect(reordered, "s5", "s3", new Set());
    expect([...next].sort()).toEqual(["s3", "s4", "s5"]);
  });
});

describe("invertSelection", () => {
  it("可见项翻转，筛选外已选项原样保留", () => {
    const next = invertSelection(["s1", "s2"], new Set(["s2", "s3", "hidden"]));
    // s1 未选 → 选中；s2 已选 → 取消；s3 不在可见内 → 保留；hidden 保留。
    expect([...next].sort()).toEqual(["hidden", "s1", "s3"]);
  });

  it("可见项全选时反选得到空集（但仍保留筛选外选择）", () => {
    const next = invertSelection(["s1", "s2"], new Set(["s1", "s2", "hidden"]));
    expect([...next]).toEqual(["hidden"]);
  });
});

describe("toggleGroupSelection", () => {
  it("组内未全选 → 整组并入，组外保留", () => {
    const next = toggleGroupSelection(new Set(["other", "g1"]), ["g1", "g2", "g3"]);
    expect([...next].sort()).toEqual(["g1", "g2", "g3", "other"]);
  });

  it("组内已全选 → 整组移出，组外保留", () => {
    const next = toggleGroupSelection(new Set(["g1", "g2", "other"]), ["g1", "g2"]);
    expect([...next]).toEqual(["other"]);
  });

  it("空组不改变选择（避免组头误点清空）", () => {
    const next = toggleGroupSelection(new Set(["a"]), []);
    expect([...next]).toEqual(["a"]);
  });

  it("selectGroupIds 只返回该组 id", () => {
    const group = [makeSession("g1"), makeSession("g2")];
    expect(selectGroupIds(group)).toEqual(["g1", "g2"]);
  });
});

describe("summarizeSelection", () => {
  const sessions: StorageSession[] = [
    makeSession("with-files", { bytes: 100 * 1024, files: 3, rowStatus: "softDeleted" }),
    makeSession("row-only", { bytes: 0, files: 0, rowStatus: "softDeleted" }),
    makeSession("live-row-only", { bytes: 0, files: 0, rowStatus: "live" }),
    makeSession("unselected", { bytes: 999, files: 9, rowStatus: "live" }),
  ];

  it("统计条数 / 合计字节 / 仅行数 / 可清文件数 / 存活条数，只算选中项", () => {
    const summary = summarizeSelection(
      sessions,
      new Set(["with-files", "row-only", "live-row-only"]),
    );
    expect(summary.count).toBe(3);
    expect(summary.bytes).toBe(100 * 1024);
    expect(summary.rowOnly).toBe(2);
    expect(summary.filesOnlyCount).toBe(1);
    expect(summary.liveCount).toBe(1);
  });

  it("空选择全为 0（动作栏据此不渲染）", () => {
    expect(summarizeSelection(sessions, new Set())).toEqual({
      count: 0,
      bytes: 0,
      rowOnly: 0,
      filesOnlyCount: 0,
      liveCount: 0,
    });
  });

  it("已选但已被筛掉的 id 不计入统计（由 hiddenSelectionCount 单独提示）", () => {
    const summary = summarizeSelection(sessions, new Set(["gone", "row-only"]));
    expect(summary.count).toBe(1);
    expect(hiddenSelectionCount(sessions, new Set(["gone", "row-only"]))).toBe(1);
  });
});

describe("hiddenSelectionCount", () => {
  it("无选择时为 0；全部可见时为 0", () => {
    const visible = [makeSession("s1"), makeSession("s2")];
    expect(hiddenSelectionCount(visible, new Set())).toBe(0);
    expect(hiddenSelectionCount(visible, new Set(["s1", "s2"]))).toBe(0);
  });

  it("筛选后仍保留的已选项计入「未显示」", () => {
    const visible = [makeSession("s1")];
    expect(hiddenSelectionCount(visible, new Set(["s1", "s2", "s3"]))).toBe(2);
  });
});

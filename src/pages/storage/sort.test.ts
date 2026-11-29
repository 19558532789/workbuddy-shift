import { describe, expect, it } from "vitest";

import { readPreference } from "@/lib/persisted-preference";
import type { StorageSession } from "@/lib/types";

import {
  DEFAULT_SORT_PREFERENCE,
  NO_PROJECT_LABEL,
  SORT_KEYS,
  STORAGE_SORT_PREFERENCE,
  defaultDirFor,
  groupSessions,
  isDirectionalKey,
  isGroupingKey,
  isPlaceholderTitle,
  parseSortPreference,
  priorityRank,
  serializeSortPreference,
  sortSessions,
  type SortDir,
} from "./sort";

/** 测试数据全部本地构造（不读真实 `~/.workbuddy`）。 */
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

/**
 * 覆盖 5 个优先级档位 + 空 cwd + 两个占位标题的样本。
 *
 * | id | 优先级 | presence/rowStatus | bytes | files | liveCopies | cwd |
 * | a  | 4 | present / live        | 4000 | 40 | 3 | D:/proj-a |
 * | b  | 1 | bodyMissing / softDel | 1000 | 10 | 1 | D:/proj-b |
 * | c  | 0 | bodyMissing / softDel + 0 文件 | 2000 | 0 | 2 | （空） |
 * | d  | 3 | orphan / none         | 9000 | 90 | 1 | D:/proj-a |
 * | e  | 2 | partial / live        |  500 |  5 | 4 | D:/proj-c |
 */
function sample(): StorageSession[] {
  return [
    makeSession("a", {
      title: "Alpha",
      updatedAt: 500,
      bytes: 4000,
      files: 40,
      liveCopies: 3,
      cwd: "D:/proj-a",
      rowStatus: "live",
      presence: "present",
    }),
    makeSession("b", {
      title: "(无标题)",
      updatedAt: 300,
      bytes: 1000,
      files: 10,
      liveCopies: 1,
      cwd: "D:/proj-b",
      rowStatus: "softDeleted",
      presence: "bodyMissing",
    }),
    makeSession("c", {
      title: "bravo",
      updatedAt: 100,
      bytes: 2000,
      files: 0,
      liveCopies: 2,
      cwd: "",
      rowStatus: "softDeleted",
      presence: "bodyMissing",
    }),
    makeSession("d", {
      title: "(仅残留文件)",
      updatedAt: 400,
      bytes: 9000,
      files: 90,
      liveCopies: 1,
      cwd: "D:/proj-a",
      rowStatus: "none",
      presence: "orphan",
    }),
    makeSession("e", {
      title: "Charlie",
      updatedAt: 200,
      bytes: 500,
      files: 5,
      liveCopies: 4,
      cwd: "D:/proj-c",
      rowStatus: "live",
      presence: "partial",
    }),
  ];
}

function ids(list: readonly StorageSession[]): string[] {
  return list.map((session) => session.id);
}

describe("priorityRank（R7-08 五档）", () => {
  it("0 B 软删行 → 正文缺失 → 部分缺失 → 孤儿 → 正常", () => {
    expect(priorityRank(makeSession("x", { rowStatus: "softDeleted", files: 0 }))).toBe(0);
    expect(priorityRank(makeSession("x", { rowStatus: "live", presence: "bodyMissing" }))).toBe(1);
    expect(priorityRank(makeSession("x", { rowStatus: "live", presence: "partial" }))).toBe(2);
    expect(priorityRank(makeSession("x", { rowStatus: "none", presence: "orphan" }))).toBe(3);
    expect(priorityRank(makeSession("x", { rowStatus: "live", presence: "present" }))).toBe(4);
  });

  it("软删但有文件的行不占 0 档（它有可释放空间，按 presence 归位）", () => {
    expect(priorityRank(makeSession("x", { rowStatus: "softDeleted", files: 3, presence: "present" }))).toBe(4);
    expect(priorityRank(makeSession("x", { rowStatus: "softDeleted", files: 3, presence: "partial" }))).toBe(2);
  });

  it("五档各自与样本行吻合", () => {
    expect(sample().map((session) => priorityRank(session))).toEqual([4, 1, 0, 3, 2]);
  });
});

describe("sortSessions 顺序快照", () => {
  it("updatedAt：默认降序 = 新→旧，升序反过来", () => {
    expect(ids(sortSessions(sample(), "updatedAt", "desc"))).toEqual(["a", "d", "b", "e", "c"]);
    expect(ids(sortSessions(sample(), "updatedAt", "asc"))).toEqual(["c", "e", "b", "d", "a"]);
  });

  it("bytes：降序 = 大→小（找占空间大件）", () => {
    expect(ids(sortSessions(sample(), "bytes", "desc"))).toEqual(["d", "a", "c", "b", "e"]);
    expect(ids(sortSessions(sample(), "bytes", "asc"))).toEqual(["e", "b", "c", "a", "d"]);
  });

  it("files / liveCopies：降序；同值按 id 升序", () => {
    expect(ids(sortSessions(sample(), "files", "desc"))).toEqual(["d", "a", "b", "e", "c"]);
    // b 与 d 的 liveCopies 同为 1 → id 升序，b 在前。
    expect(ids(sortSessions(sample(), "liveCopies", "desc"))).toEqual(["e", "a", "c", "b", "d"]);
  });

  it("priority：固定档位顺序，同级按 bytes 降序；方向参数不改变结果", () => {
    const expected = ["c", "b", "e", "d", "a"];
    expect(ids(sortSessions(sample(), "priority", "desc"))).toEqual(expected);
    expect(ids(sortSessions(sample(), "priority", "asc"))).toEqual(expected);
  });

  it("project：按 cwd 聚合，空 cwd 置底；同级按 id 升序", () => {
    const expected = ["a", "d", "b", "e", "c"];
    expect(ids(sortSessions(sample(), "project", "asc"))).toEqual(expected);
    expect(ids(sortSessions(sample(), "project", "desc"))).toEqual(expected);
  });

  it("status：存活 → 已删除 → 无行，组内 bytes 降序", () => {
    const expected = ["a", "e", "c", "b", "d"];
    expect(ids(sortSessions(sample(), "status", "asc"))).toEqual(expected);
    expect(ids(sortSessions(sample(), "status", "desc"))).toEqual(expected);
  });

  it("title：A→Z，占位标题固定置底（空标题优先于括号占位）", () => {
    const list = [
      makeSession("t1", { title: "B-title" }),
      makeSession("t2", { title: "(无标题)" }),
      makeSession("t3", { title: "A-title" }),
      makeSession("t4", { title: "C-title" }),
      makeSession("t5", { title: "(仅残留文件)" }),
      makeSession("t6", { title: "" }),
    ];
    // 真实标题 A→Z 在前；占位行按 localeCompare 排在后面（"" < "(仅残留文件)" < "(无标题)"）。
    expect(ids(sortSessions(list, "title", "asc"))).toEqual(["t3", "t1", "t4", "t6", "t5", "t2"]);
    // 方向参数对标题无效（定义就是 A→Z）。
    expect(ids(sortSessions(list, "title", "desc"))).toEqual(["t3", "t1", "t4", "t6", "t5", "t2"]);
  });

  it("占位标题识别：空 / 全角括号 / 半角括号三种写法", () => {
    expect(isPlaceholderTitle("")).toBe(true);
    expect(isPlaceholderTitle("   ")).toBe(true);
    expect(isPlaceholderTitle("(无标题)")).toBe(true);
    expect(isPlaceholderTitle("（无标题）")).toBe(true);
    expect(isPlaceholderTitle("(仅残留文件)")).toBe(true);
    expect(isPlaceholderTitle("正常标题")).toBe(false);
  });
});

describe("sortSessions 稳定性与完整性", () => {
  it("同值时以 id 作为最终 tiebreak（两个方向都按 id 升序）", () => {
    const list = [makeSession("s2", { bytes: 100 }), makeSession("s1", { bytes: 100 })];
    expect(ids(sortSessions(list, "bytes", "desc"))).toEqual(["s1", "s2"]);
    expect(ids(sortSessions(list, "bytes", "asc"))).toEqual(["s1", "s2"]);
  });

  it("不丢行、不重复：每种键 × 两个方向，长度与 id 集合都不变", () => {
    const list = sample();
    const expectedIds = [...ids(list)].sort();
    for (const { key } of SORT_KEYS) {
      for (const dir of ["asc", "desc"] as SortDir[]) {
        const sorted = sortSessions(list, key, dir);
        expect(sorted).toHaveLength(list.length);
        expect([...ids(sorted)].sort()).toEqual(expectedIds);
        expect(new Set(ids(sorted)).size).toBe(list.length);
      }
    }
  });

  it("755 条真实量级下仍无丢行 / 重复", () => {
    const list = Array.from({ length: 755 }, (_, index) =>
      makeSession(`s${String(index).padStart(3, "0")}`, {
        bytes: index % 17,
        files: index % 5,
        updatedAt: index % 23,
        cwd: index % 3 === 0 ? "" : `D:/p${index % 7}`,
        rowStatus: index % 4 === 0 ? "softDeleted" : index % 4 === 1 ? "none" : "live",
      }),
    );
    for (const { key } of SORT_KEYS) {
      const sorted = sortSessions(list, key, "desc");
      expect(sorted).toHaveLength(755);
      expect(new Set(ids(sorted)).size).toBe(755);
    }
  });

  it("返回新数组，不改入参顺序（先筛后排）", () => {
    const list = sample();
    const before = ids(list);
    sortSessions(list, "bytes", "desc");
    expect(ids(list)).toEqual(before);
  });
});

describe("groupSessions", () => {
  it("project：组头统计等于组内求和，空 cwd 归「（无工作目录）」", () => {
    const list = sortSessions(sample(), "project", "asc");
    const groups = groupSessions(list, "project");
    expect(groups.map((group) => group.key)).toEqual([
      "D:/proj-a",
      "D:/proj-b",
      "D:/proj-c",
      NO_PROJECT_LABEL,
    ]);
    expect(groups.map((group) => group.count)).toEqual([2, 1, 1, 1]);

    for (const group of groups) {
      expect(group.bytes).toBe(group.sessions.reduce((sum, session) => sum + session.bytes, 0));
      expect(group.files).toBe(group.sessions.reduce((sum, session) => sum + session.files, 0));
      expect(group.rowOnly).toBe(group.sessions.filter((session) => session.files === 0).length);
    }
    // 组头字节之和 = 整表求和（证明没有漏算或重复）。
    expect(groups.reduce((sum, group) => sum + group.bytes, 0)).toBe(
      list.reduce((sum, session) => sum + session.bytes, 0),
    );
    expect(groups.reduce((sum, group) => sum + group.count, 0)).toBe(list.length);
  });

  it("project：组内顺序沿用排序结果，组头标签就是 cwd", () => {
    const groups = groupSessions(sortSessions(sample(), "project", "asc"), "project");
    const projA = groups.find((group) => group.key === "D:/proj-a");
    expect(projA?.sessions.map((session) => session.id)).toEqual(["a", "d"]);
    expect(projA?.label).toBe("D:/proj-a");
  });

  it("status：三组（存活 / 已删除 / 无行），组内 bytes 降序", () => {
    const groups = groupSessions(sortSessions(sample(), "status", "asc"), "status");
    expect(groups.map((group) => group.label)).toEqual(["存活", "已删除", "无行"]);
    expect(groups.map((group) => group.sessions.map((session) => session.id))).toEqual([
      ["a", "e"],
      ["c", "b"],
      ["d"],
    ]);
    expect(groups[1].rowOnly).toBe(1);
  });

  it("非分组键只返回一组（整表一组）", () => {
    const groups = groupSessions(sample(), "bytes");
    expect(groups).toHaveLength(1);
    expect(groups[0].count).toBe(5);
  });
});

describe("排序偏好持久化", () => {
  it("键名与「sessions.client」同风格：`workbuddy-shift.storage.sort`，值 `key:dir`", () => {
    expect(STORAGE_SORT_PREFERENCE.key).toBe("workbuddy-shift.storage.sort");
    expect(serializeSortPreference({ key: "bytes", dir: "asc" })).toBe("bytes:asc");
    expect(parseSortPreference("bytes:asc")).toEqual({ key: "bytes", dir: "asc" });
  });

  it("写入后重新读取一致（序列化 → 解析往返）", () => {
    for (const { key } of SORT_KEYS) {
      for (const dir of ["asc", "desc"] as SortDir[]) {
        const raw = serializeSortPreference({ key, dir });
        expect(parseSortPreference(raw)).toEqual({ key, dir });
      }
    }
  });

  it("损坏 / 缺省值回落默认「最近更新 · 降序」", () => {
    expect(parseSortPreference("")).toBeNull();
    expect(parseSortPreference("bogus:asc")).toBeNull();
    expect(parseSortPreference("bytes")).toBeNull();
    expect(parseSortPreference("bytes:up")).toBeNull();
    expect(DEFAULT_SORT_PREFERENCE).toEqual({ key: "updatedAt", dir: "desc" });
    // node 环境下没有 localStorage：readPreference 直接给 fallback。
    expect(readPreference(STORAGE_SORT_PREFERENCE)).toEqual(DEFAULT_SORT_PREFERENCE);
  });

  it("默认方向：体积类看「大的在前」，标题看 A→Z，固定顺序键默认升序", () => {
    expect(defaultDirFor("updatedAt")).toBe("desc");
    expect(defaultDirFor("bytes")).toBe("desc");
    expect(defaultDirFor("files")).toBe("desc");
    expect(defaultDirFor("liveCopies")).toBe("desc");
    expect(defaultDirFor("title")).toBe("asc");
    expect(defaultDirFor("priority")).toBe("asc");
  });

  it("键的能力划分：可翻转方向 / 分组模式", () => {
    expect(isDirectionalKey("bytes")).toBe(true);
    expect(isDirectionalKey("priority")).toBe(false);
    expect(isDirectionalKey("title")).toBe(false);
    expect(isGroupingKey("project")).toBe(true);
    expect(isGroupingKey("status")).toBe(true);
    expect(isGroupingKey("bytes")).toBe(false);
  });
});

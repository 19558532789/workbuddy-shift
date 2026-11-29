import { describe, expect, it } from "vitest";

import type { StorageSession } from "@/lib/types";

import {
  batchSessionPathsTargets,
  filesOnlyBatchDisabledReason,
  filesOnlyDisabledReason,
  hasCleanableTarget,
  sessionPathsTarget,
  softDeletedRowTargets,
  summarizeSkipped,
} from "./clean-targets";
import { selectAllInFilter } from "./selection";

/** 测试数据全部本地构造（不读真实 `~/.workbuddy`）。 */
function makeSession(id: string, overrides: Partial<StorageSession> = {}): StorageSession {
  return {
    id,
    uid: "u-1",
    title: `标题 ${id}`,
    cwd: "D:/proj",
    updatedAt: 1_700_000_000_000,
    variant: "cn",
    rowStatus: "softDeleted",
    presence: "partial",
    redundant: false,
    groupId: null,
    liveCopies: 1,
    bytes: 2048,
    files: 2,
    entries: [
      {
        kind: "body",
        label: "正文",
        path: `projects/ws/${id}.jsonl`,
        bytes: 2048,
        files: 1,
        exists: true,
        // 指纹：必须原样带到 target 里（后端严格比对，填 0 会被判 fingerprint-mismatch）。
        mtimeMs: 1_700_000_123_456,
      },
      {
        kind: "artifact-index",
        label: "产物索引",
        path: `artifact-index/${id}.json`,
        bytes: 0,
        files: 0,
        exists: false,
        // 不存在的子项不会被提交（`paths` 只收 `exists === true`），扫描对它也没有观测值；
        // 这里的 0 只表示「没有观测」，不承载「0 = 未提供」的语义 —— 契约里 mtime 是硬指纹。
        mtimeMs: 0,
      },
    ],
    ...overrides,
  };
}

describe("sessionPathsTarget 形状（清单 5.1）", () => {
  it("删行模式：deleteRow=true，带行指纹与存在的子项路径", () => {
    const target = sessionPathsTarget(makeSession("s1"), "deleteRow");
    expect(target.kind).toBe("sessionPaths");
    expect(target.id).toBe("s1");
    expect(target.variant).toBe("cn");
    expect(target.deleteRow).toBe(true);
    expect(target.rowGuard).toEqual({ updatedAt: 1_700_000_000_000, deletedAt: 0 });
    expect(target.paths).toEqual([
      {
        kind: "body",
        path: "projects/ws/s1.jsonl",
        bytes: 2048,
        files: 1,
        // 指纹来自 entry.mtimeMs（后端严格比对），不是常量 0。
        mtimeMs: 1_700_000_123_456,
      },
    ]);
  });

  it("paths[].mtimeMs 来自 entry，不是常量 0（每条子项各自的 mtime）", () => {
    const target = sessionPathsTarget(
      makeSession("s1", {
        entries: [
          {
            kind: "body",
            label: "正文",
            path: "projects/ws/s1.jsonl",
            bytes: 10,
            files: 1,
            exists: true,
            mtimeMs: 1_700_000_111_111,
          },
          {
            kind: "file-history",
            label: "文件历史",
            path: "file-history/s1/",
            bytes: 20,
            files: 3,
            exists: true,
            mtimeMs: 1_700_000_222_222,
          },
        ],
      }),
      "deleteRow",
    );
    expect(target.paths.map((path) => path.mtimeMs)).toEqual([
      1_700_000_111_111, 1_700_000_222_222,
    ]);
    expect(target.paths.every((path) => path.mtimeMs !== 0)).toBe(true);
  });

  it("只清文件模式：deleteRow=false，路径同上", () => {
    const target = sessionPathsTarget(makeSession("s1"), "filesOnly");
    expect(target.deleteRow).toBe(false);
    expect(target.paths).toHaveLength(1);
  });

  it("路径只列实际存在的子项：缺失子项不提交（避免换来一条 skipped）", () => {
    const target = sessionPathsTarget(makeSession("s1"), "deleteRow");
    expect(target.paths.map((path) => path.kind)).toEqual(["body"]);
  });

  it("服务端回传的 rowGuard 原样透传（5.3 契约）", () => {
    const target = sessionPathsTarget(
      makeSession("s1", { rowGuard: { updatedAt: 1795873544502, deletedAt: 1795873544600 } }),
      "deleteRow",
    );
    expect(target.rowGuard).toEqual({ updatedAt: 1795873544502, deletedAt: 1795873544600 });
  });

  it("软删行的 rowGuard.deletedAt 不被改写为 0（回退只在字段缺失时生效）", () => {
    const withGuard = sessionPathsTarget(
      makeSession("s1", { rowGuard: { updatedAt: 1, deletedAt: 1795873544600 } }),
      "filesOnly",
    );
    expect(withGuard.rowGuard?.deletedAt).toBe(1795873544600);

    const withoutGuard = sessionPathsTarget(makeSession("s1"), "filesOnly");
    // 旧服务端 / 字段缺失时才回退：updatedAt 取列表值，deletedAt 按「不确定」写 0。
    expect(withoutGuard.rowGuard).toEqual({ updatedAt: 1_700_000_000_000, deletedAt: 0 });
  });

  it("档位归一：未知 / 缺省按国内版，`ai` 原样透传", () => {
    expect(sessionPathsTarget(makeSession("s1", { variant: "db" }), "deleteRow").variant).toBe("cn");
    expect(sessionPathsTarget(makeSession("s1", { variant: "" }), "deleteRow").variant).toBe("cn");
    expect(sessionPathsTarget(makeSession("s1", { variant: "ai" }), "deleteRow").variant).toBe("ai");
  });
});

describe("batchSessionPathsTargets", () => {
  const sessions = [
    makeSession("s1"),
    makeSession("s2", { files: 0, bytes: 0, entries: [] }),
    makeSession("s3", { rowStatus: "live", files: 4 }),
  ];

  it("只收选中项，一条会话一个 target（同档位合并成一次请求）", () => {
    const targets = batchSessionPathsTargets(sessions, new Set(["s1", "s3"]), "deleteRow");
    expect(targets).toHaveLength(2);
    expect(targets.map((target) => (target.kind === "sessionPaths" ? target.id : ""))).toEqual([
      "s1",
      "s3",
    ]);
  });

  it("只清残留文件：跳过 0 B 行（它们没有可移的文件）", () => {
    const targets = batchSessionPathsTargets(
      sessions,
      new Set(["s1", "s2", "s3"]),
      "filesOnly",
    );
    expect(targets.map((target) => (target.kind === "sessionPaths" ? target.id : ""))).toEqual([
      "s1",
      "s3",
    ]);
    for (const target of targets) {
      expect(target.kind === "sessionPaths" ? target.deleteRow : true).toBe(false);
    }
  });

  it("删会话模式：0 B 行也在内（提交过去就是「删行、没有文件可移」）", () => {
    const targets = batchSessionPathsTargets(sessions, new Set(["s2"]), "deleteRow");
    expect(targets).toHaveLength(1);
    expect(targets[0]).toMatchObject({ id: "s2", deleteRow: true, paths: [] });
  });

  it("空选择 → 空目标（调用方据此提示，不发请求）", () => {
    expect(batchSessionPathsTargets(sessions, new Set(), "deleteRow")).toEqual([]);
  });

  it("孤儿行（无数据库行）不被静默丢弃：提交过去是「移文件、删行 0 条」", () => {
    // B 轨口径：rowStatus === "none" 的 target 会记 skipped{reason:"row-not-found"}，
    // 文件照常进回收站。前端若在这里把它过滤掉，用户全选后就会少删一批且无提示。
    const orphan = makeSession("orphan", { rowStatus: "none", presence: "orphan", files: 1 });
    const targets = batchSessionPathsTargets([orphan], new Set(["orphan"]), "deleteRow");
    expect(targets).toHaveLength(1);
    expect(targets[0]).toMatchObject({
      kind: "sessionPaths",
      id: "orphan",
      deleteRow: true,
      // 没有行 → 没有 rowGuard，回退 deletedAt: 0（后端据此判 row-not-found）。
      rowGuard: { updatedAt: 1_700_000_000_000, deletedAt: 0 },
    });
  });
});

describe("200 条渲染截断下的「全选筛选结果」", () => {
  /** 250 条：超过列表 200 条渲染截断，但全选必须覆盖全部筛选结果。 */
  const many = Array.from({ length: 250 }, (_, index) => makeSession(`s${index}`));

  it("全选生成 250 个 target（不是 200 个）", () => {
    const selected = selectAllInFilter(many, new Set());
    expect(selected.size).toBe(250);
    const targets = batchSessionPathsTargets(many, selected, "deleteRow");
    expect(targets).toHaveLength(250);
    expect(new Set(targets.map((target) => (target.kind === "sessionPaths" ? target.id : ""))).size).toBe(
      250,
    );
  });

  it("只清残留文件时按文件过滤，但仍是「全部 250 条里符合条件的」", () => {
    const withFiles = many.map((session, index) =>
      index % 5 === 0 ? { ...session, files: 0, bytes: 0, entries: [] } : session,
    );
    const selected = selectAllInFilter(withFiles, new Set());
    const targets = batchSessionPathsTargets(withFiles, selected, "filesOnly");
    // 250 / 5 = 50 条 0 B 行被跳过，剩 200 条。
    expect(targets).toHaveLength(200);
  });
});

describe("按路径指纹清理「全部已删除行」", () => {
  it("只含 softDeleted，且一律 deleteRow: true", () => {
    const sessions = [
      makeSession("soft-1"),
      makeSession("soft-2", { files: 0, entries: [] }),
      makeSession("orphan", { rowStatus: "none", presence: "orphan" }),
      makeSession("live", { rowStatus: "live" }),
    ];
    const targets = softDeletedRowTargets(sessions);
    expect(targets.map((target) => (target.kind === "sessionPaths" ? target.id : ""))).toEqual([
      "soft-1",
      "soft-2",
    ]);
    for (const target of targets) {
      expect(target.kind === "sessionPaths" ? target.deleteRow : false).toBe(true);
    }
  });
});

describe("禁用原因", () => {
  it("单行「只清残留文件」：0 B 行禁用并说明原因", () => {
    expect(filesOnlyDisabledReason(makeSession("s1"))).toBeNull();
    expect(filesOnlyDisabledReason(makeSession("s1", { files: 0 }))).toContain("仅剩数据库行");
  });

  it("批量「只清残留文件」：选中项全是 0 B 行时禁用并指向删行按钮", () => {
    expect(filesOnlyBatchDisabledReason(1)).toBeNull();
    const reason = filesOnlyBatchDisabledReason(0);
    expect(reason).toContain("0 B");
    expect(reason).toContain("删除会话（含数据库行）");
  });

  it("hasCleanableTarget：删行对任何行成立，清文件只对 files > 0 成立", () => {
    const rowOnly = makeSession("s1", { files: 0, entries: [] });
    expect(hasCleanableTarget(rowOnly, "deleteRow")).toBe(true);
    expect(hasCleanableTarget(rowOnly, "filesOnly")).toBe(false);
    expect(hasCleanableTarget(makeSession("s2"), "filesOnly")).toBe(true);
  });
});

describe("skipped 提示（5.2 的两种形状）", () => {
  it("没有跳过项时返回 null（不弹多余提示）", () => {
    expect(summarizeSkipped([])).toBeNull();
  });

  it("路径级：指纹不符的文件数", () => {
    expect(
      summarizeSkipped([
        { path: "projects/ws/s1.jsonl", reason: "fingerprint-mismatch" },
        { path: "file-history/s1/", reason: "fingerprint-mismatch" },
      ]),
    ).toBe("2 个文件已变化（指纹不符，未清理）");
  });

  it("行级：row-not-found / row-unavailable 也算「行未删除」", () => {
    expect(
      summarizeSkipped([
        { sessionId: "orphan", reason: "row-not-found" },
        { sessionId: "s9", reason: "row-unavailable", detail: "no sessions table" },
      ]),
    ).toBe("2 条数据库行未删除（已被客户端改动或本就不存在）");
  });

  it("两种形状混在一起时分别计数（不要假设 path 一定存在）", () => {
    expect(
      summarizeSkipped([
        { path: "projects/ws/s1.jsonl", reason: "fingerprint-mismatch" },
        { sessionId: "s2", reason: "row-guard-mismatch" },
      ]),
    ).toBe("1 个文件已变化（指纹不符，未清理）；1 条数据库行未删除（已被客户端改动或本就不存在）");
  });
});

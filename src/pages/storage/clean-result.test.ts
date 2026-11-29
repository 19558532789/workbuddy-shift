import { describe, expect, it } from "vitest";

import type { StorageCleanResult, StorageCleanSkipped } from "@/lib/types";

import { describeCleanResult, describeOrphanRisk, summarizeSkipped } from "./clean-result";

/**
 * 清理结果的文案派生（R7-05 / R7-06）。
 *
 * 原因码全部来自 B 轨 `76f0734` 的实现清单：
 * - 路径级：missing-path / out-of-root / shape-mismatch / kind-mismatch / missing /
 *   symlink / fingerprint-mismatch
 * - 行级：row-guard-mismatch / row-not-found / row-unavailable
 */

function result(overrides: Partial<StorageCleanResult> = {}): StorageCleanResult {
  return {
    dryRun: false,
    trashId: "20261129-120000",
    moved: 3,
    deletedRows: 0,
    bytes: 2048,
    files: 3,
    failures: [],
    warnings: [],
    labels: [],
    note: null,
    manifest: "manifests/20261129-120000.json",
    sessionIds: [],
    movedSessionIds: [],
    skipped: [],
    reusedBackup: null,
    ...overrides,
  };
}

describe("summarizeSkipped", () => {
  it("没有跳过项时返回 null（不弹多余提示）", () => {
    expect(summarizeSkipped([])).toBeNull();
  });

  it("指纹不符：说「已变化、未清理」，不是笼统的「失败」", () => {
    expect(
      summarizeSkipped([
        { path: "projects/ws/s1.jsonl", reason: "fingerprint-mismatch" },
        { path: "file-history/s1/", reason: "fingerprint-mismatch" },
      ]),
    ).toBe("2 个文件已变化（列表加载后被改动过），未清理");
  });

  it("形状 / 安全校验拦截的路径单独成句（不与指纹混淆）", () => {
    const skipped: StorageCleanSkipped[] = [
      { path: "logs/x.log", reason: "shape-mismatch" },
      { path: "../outside.jsonl", reason: "out-of-root" },
      { path: "", reason: "missing-path" },
      { path: "projects/ws/s2.jsonl", reason: "symlink" },
    ];
    expect(summarizeSkipped(skipped)).toBe("4 个路径未通过形状 / 安全校验，未清理");
  });

  it("row-not-found + 文件已移走 → 说「已清理」，不能说「未清理」", () => {
    expect(
      summarizeSkipped([{ sessionId: "orphan", reason: "row-not-found" }], ["orphan"]),
    ).toBe("1 条会话本来就没有数据库行，残留文件已清理");
  });

  it("row-not-found + 文件也没移走 → 明确说「未能移动」", () => {
    expect(summarizeSkipped([{ sessionId: "orphan", reason: "row-not-found" }], [])).toBe(
      "1 条会话本来就没有数据库行，残留文件也未能移动",
    );
  });

  it("row-guard-mismatch / row-unavailable 归为「行未删除」", () => {
    expect(
      summarizeSkipped([
        { sessionId: "s1", reason: "row-guard-mismatch" },
        { sessionId: "s2", reason: "row-unavailable", detail: "no sessions table" },
      ]),
    ).toBe("2 条会话在列表加载后被客户端改动或数据库不可读，未删除数据库行");
  });

  it("两种形状混在一起时按各自口径分别计数，顺序稳定", () => {
    expect(
      summarizeSkipped(
        [
          { path: "projects/ws/s1.jsonl", reason: "fingerprint-mismatch" },
          { sessionId: "orphan", reason: "row-not-found" },
          { sessionId: "s2", reason: "row-guard-mismatch" },
        ],
        ["orphan"],
      ),
    ).toBe(
      "1 个文件已变化（列表加载后被改动过），未清理；1 条会话本来就没有数据库行，残留文件已清理；1 条会话在列表加载后被客户端改动或数据库不可读，未删除数据库行",
    );
  });

  it("未知原因码回落成「N 项被跳过」，不抛错、不渲染 undefined（wire 上 reason 是 string）", () => {
    expect(summarizeSkipped([{ path: "x", reason: "brand-new-reason-from-core" }])).toBe(
      "1 个路径未通过形状 / 安全校验，未清理",
    );
    expect(
      summarizeSkipped([{ sessionId: "s9", reason: "brand-new-reason" }]),
    ).toBe("1 条会话在列表加载后被客户端改动或数据库不可读，未删除数据库行");
  });
});

describe("describeOrphanRisk（行删了但文件还在）", () => {
  it("没有删行 → 不会产生孤儿，返回 null", () => {
    expect(
      describeOrphanRisk({
        sessionIds: [],
        failures: [{ path: "projects/ws/s1.jsonl", error: "EBUSY" }],
      }),
    ).toBeNull();
  });

  it("删了行但没有文件失败 → null", () => {
    expect(describeOrphanRisk({ sessionIds: ["s1"], failures: [] })).toBeNull();
  });

  it("只有行级失败（不是文件失败）→ null", () => {
    expect(
      describeOrphanRisk({ sessionIds: ["s1"], failures: [{ sessionId: "s2", error: "locked" }] }),
    ).toBeNull();
  });

  it("行删成功 + 文件失败 → 说明刷新后会以「仅残留文件」出现并给出下一步", () => {
    const note = describeOrphanRisk({
      sessionIds: ["s1"],
      failures: [
        { path: "projects/ws/s1.jsonl", error: "EBUSY" },
        { path: "file-history/s1/", error: "EPERM" },
        { sessionId: "s9", error: "database is locked" },
      ],
    });
    expect(note).toContain("2 个文件未能移动");
    expect(note).toContain("仅残留文件");
    expect(note).toContain("只清残留文件");
  });
});

describe("describeCleanResult", () => {
  it("全成功时没有任何额外说明（保持一次干净的 success toast）", () => {
    expect(describeCleanResult(result({ moved: 5, sessionIds: ["s1"] }))).toEqual([]);
  });

  it("跳过项与孤儿风险各一句，按顺序拼给同一条提示", () => {
    const notes = describeCleanResult(
      result({
        skipped: [{ sessionId: "orphan", reason: "row-not-found" }],
        movedSessionIds: ["orphan"],
        sessionIds: ["s1"],
        failures: [{ path: "projects/ws/s1.jsonl", error: "EBUSY" }],
      }),
    );
    expect(notes).toHaveLength(2);
    expect(notes[0]).toContain("残留文件已清理");
    expect(notes[1]).toContain("1 个文件未能移动");
  });
});

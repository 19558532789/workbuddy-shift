import { describe, expect, it } from "vitest";

import type { StorageScan, StorageSession } from "@/lib/types";

import {
  RESIDUAL_CLEAN_BLOCKED,
  RESIDUAL_ROW_ONLY_NOTE,
  RESIDUAL_SESSIONS_LOADING,
  isResidualSession,
  residualBanner,
  residualSummary,
  residualTargets,
  withDeleteRow,
} from "./residual";

/** 116 KB：本机实测「有残留」的那一条会话的体积，用真实数字做断言更有说服力。 */
const RESIDUAL_BYTES = 116 * 1024;

function makeScan(
  counts: Partial<StorageScan["sessions"]["counts"]>,
  clientRunning = false,
): StorageScan {
  return {
    generatedAt: 1,
    variant: "cn",
    cached: false,
    roots: [],
    totals: { bytes: 0, files: 0 },
    categories: [],
    sessions: {
      counts: {
        live: 0,
        softDeleted: 0,
        orphan: 0,
        redundant: 0,
        present: 0,
        partial: 0,
        bodyMissing: 0,
        softDeletedBytes: 0,
        softDeletedWithFiles: 0,
        ...counts,
      },
      bytes: 0,
      files: 0,
    },
    trash: { entries: 0, bytes: 0, files: 0 },
    clientRunning,
    warnings: [],
  };
}

function makeSession(
  id: string,
  rowStatus: StorageSession["rowStatus"],
  files: number,
  existing: StorageSession["entries"],
): StorageSession {
  return {
    id,
    uid: "u1",
    title: `标题 ${id}`,
    cwd: "D:/proj",
    updatedAt: 2,
    variant: "cn",
    rowStatus,
    presence: rowStatus === "none" ? "orphan" : "partial",
    redundant: false,
    groupId: null,
    liveCopies: 1,
    bytes: files > 0 ? RESIDUAL_BYTES : 0,
    files,
    entries: existing,
  };
}

const BODY_ENTRY: StorageSession["entries"][number] = {
  kind: "body",
  label: "正文",
  path: "projects/ws/with-files.jsonl",
  bytes: RESIDUAL_BYTES,
  files: 1,
  exists: true,
};

const MISSING_ENTRY: StorageSession["entries"][number] = {
  kind: "sidecar",
  label: "附属",
  path: "projects/ws/with-files/subagents",
  bytes: 0,
  files: 0,
  exists: false,
};

/** 样本：一条已删除且有残留、一条已删除但只剩数据库行、一条孤儿、一条存活。 */
function sampleSessions(): StorageSession[] {
  return [
    makeSession("with-files", "softDeleted", 1, [BODY_ENTRY, MISSING_ENTRY]),
    makeSession("row-only", "softDeleted", 0, []),
    makeSession("orphan", "none", 1, [{ ...BODY_ENTRY, path: "projects/ws/orphan.jsonl" }]),
    makeSession("live", "live", 1, [{ ...BODY_ENTRY, path: "projects/ws/live.jsonl" }]),
  ];
}

describe("「客户端已删除」提示条", () => {
  it("扫描结果还没到、或没有已删除会话时不显示", () => {
    expect(residualBanner(null).visible).toBe(false);
    expect(residualBanner(makeScan({ live: 743 })).visible).toBe(false);
    expect(residualBanner(makeScan({ live: 743 })).showCleanButton).toBe(false);
    expect(residualBanner(makeScan({ live: 743 })).rowOnlyNote).toBeNull();
  });

  it("有残留时给按钮、不禁用，摘要按「条数 + 有残留条数 + 体积」说话", () => {
    const view = residualBanner(
      makeScan({ softDeleted: 109, softDeletedWithFiles: 1, softDeletedBytes: RESIDUAL_BYTES }),
    );
    expect(view.visible).toBe(true);
    expect(view.showCleanButton).toBe(true);
    expect(view.cleanDisabled).toBe(false);
    expect(view.cleanDisabledReason).toBeNull();
    expect(view.rowOnlyNote).toBeNull();
    expect(residualSummary(view)).toBe(
      "检测到 109 个会话已在 WorkBuddy 中删除；其中 1 个仍有残留文件，占用 116 KB",
    );
  });

  it("只剩数据库行时不出按钮，只留一句「无需清理」", () => {
    const view = residualBanner(makeScan({ softDeleted: 109, softDeletedWithFiles: 0 }));
    expect(view.visible).toBe(true);
    expect(view.showCleanButton).toBe(false);
    expect(view.cleanDisabled).toBe(false);
    expect(view.rowOnlyNote).toBe(RESIDUAL_ROW_ONLY_NOTE);
  });

  it("客户端运行时禁用按钮并给出原因", () => {
    const view = residualBanner(
      makeScan({ softDeleted: 109, softDeletedWithFiles: 1, softDeletedBytes: RESIDUAL_BYTES }, true),
    );
    expect(view.showCleanButton).toBe(true);
    expect(view.cleanDisabled).toBe(true);
    expect(view.cleanDisabledReason).toBe(RESIDUAL_CLEAN_BLOCKED);
    expect(view.cleanDisabledReason).toContain("退出");
  });

  it("会话资产没加载完时先禁用（这时算不出要清哪几条）", () => {
    // 本机实测口径：109 条软删除里只有 1 条还有文件（116 KB）。
    const scan = makeScan({
      softDeleted: 109,
      softDeletedWithFiles: 1,
      softDeletedBytes: RESIDUAL_BYTES,
    });
    const loading = residualBanner(scan, { sessionsLoaded: false });
    expect(loading.showCleanButton).toBe(true);
    expect(loading.cleanDisabled).toBe(true);
    expect(loading.cleanDisabledReason).toBe(RESIDUAL_SESSIONS_LOADING);

    // 加载完就恢复可点。
    expect(residualBanner(scan, { sessionsLoaded: true }).cleanDisabled).toBe(false);
  });

  it("运行中的说明优先于「加载中」：硬约束不该被覆盖", () => {
    const view = residualBanner(
      makeScan({ softDeleted: 109, softDeletedWithFiles: 1 }, true),
      { sessionsLoaded: false },
    );
    expect(view.cleanDisabledReason).toBe(RESIDUAL_CLEAN_BLOCKED);
  });
});

describe("批量清理目标", () => {
  it("只含「已删除且有残留」的会话，孤儿与仅数据库行都不纳入", () => {
    const sessions = sampleSessions();
    expect(sessions.filter(isResidualSession).map((item) => item.id)).toEqual(["with-files"]);

    const targets = residualTargets(sessions);
    expect(targets).toHaveLength(1);
    expect(targets[0]).toMatchObject({ kind: "session", id: "with-files" });
  });

  it("entries 只放实际存在的子项：缺失的子项不发给服务端", () => {
    const targets = residualTargets(sampleSessions());
    expect(targets[0]).toMatchObject({ entries: ["body"] });
    const entries = targets[0].kind === "session" ? (targets[0].entries ?? []) : [];
    expect(entries).not.toContain("sidecar");
  });

  it("默认不删数据库行：请求体里不出现 deleteRow", () => {
    const targets = residualTargets(sampleSessions());
    for (const target of targets) {
      expect(target.kind === "session" ? target.deleteRow : undefined).toBeUndefined();
    }
  });

  it("勾选「同时删除数据库行」后，本批会话目标带 deleteRow: true", () => {
    const targets = withDeleteRow(residualTargets(sampleSessions()), true);
    expect(targets[0]).toMatchObject({ kind: "session", id: "with-files", deleteRow: true });

    // 取消勾选要能改回去（用户可能先勾后取消）。
    const reverted = withDeleteRow(targets, false);
    expect(reverted[0]).toMatchObject({ kind: "session", id: "with-files", deleteRow: false });
  });

  it("非会话目标不受复选框影响（分类 / 冗余副本没有数据库行）", () => {
    const targets = withDeleteRow(
      [{ kind: "category", id: "sessions" }, { kind: "redundantAll" }],
      true,
    );
    expect(targets).toEqual([{ kind: "category", id: "sessions" }, { kind: "redundantAll" }]);
  });
});

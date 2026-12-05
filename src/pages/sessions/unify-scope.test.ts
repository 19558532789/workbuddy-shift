import { describe, expect, it } from "vitest";

import type {
  SessionGroupClient,
  SessionGroupDetail,
  SessionGroupMemberDetail,
  SessionGroupPairPreview,
  SessionGroupUnifyPlan,
} from "@/lib/types";
import {
  divergenceCountsText,
  extraLinesOfMember,
  isCommonMember,
  keptBranchesOf,
  remainingBranchesAfterUnify,
  remainingBranchesToast,
  unifyConfirmText,
  unifyKeptNotice,
  writtenMemberIds,
} from "./unify-scope";

/**
 * 「以此为准」前后说明的单测（issue #75 / T09）。
 *
 * 这几句话是用户点确认前**唯一**的依据：说少了（没提哪份不会被覆盖）、说错了
 * （把共同旧版说成独有分支、把跳过的目标算成已同步），用户就会带着错误预期确认，
 * 而这一步会覆盖会话正文。因此逐句断言字符串，不做模糊匹配。
 */

function member(memberId: string, accountName: string, extra: Partial<SessionGroupMemberDetail> = {}): SessionGroupMemberDetail {
  return {
    memberId,
    accountId: `account-${memberId}`,
    uid: `uid-${memberId}`,
    sessionId: `session-${memberId}`,
    accountName,
    variant: "cn",
    linkState: "active",
    versionStatus: "latest",
    title: "会话标题",
    projectLabel: "项目 A",
    updatedAt: 1,
    recordCount: 12,
    contentState: "ready",
    reason: "",
    canBeSource: true,
    ...extra,
  };
}

/** 三成员两支的标准现场：A 为共同旧版，B / C 各有一条独立分支。 */
function detailWithTwoBranches(overrides: Partial<SessionGroupDetail> = {}): SessionGroupDetail {
  return {
    key: "workbuddy:all:g-1",
    client: "workbuddy" as SessionGroupClient,
    variantScope: null,
    groupId: "g-1",
    groupVariant: "cn",
    title: "会话标题",
    projectLabel: "项目 A",
    latestActivityAt: 1,
    memberCount: 3,
    activeMemberCount: 3,
    accountNames: ["账号A", "账号B", "账号C"],
    summaryStatus: "diverge",
    summaryText: "存在分歧",
    safeSourceMemberId: null,
    hasSafeSource: false,
    members: [member("a", "账号A"), member("b", "账号B"), member("c", "账号C")],
    addTargets: [],
    divergence: {
      commonMemberIds: ["a"],
      commonLines: 12,
      branches: [["b"], ["c"]],
      branchExtraLines: [3, 5],
    },
    ...overrides,
  } as SessionGroupDetail;
}

function plan(
  sourceMemberId: string,
  targets: SessionGroupUnifyPlan["targets"],
): Pick<SessionGroupUnifyPlan, "sourceMemberId" | "targets"> {
  return { sourceMemberId, targets };
}

function preview(
  verdict: SessionGroupPairPreview["verdict"],
  modes: SessionGroupPairPreview["availableModes"],
): SessionGroupPairPreview {
  return {
    client: "workbuddy",
    variantScope: null,
    groupId: "g-1",
    sourceMemberId: "b",
    targetMemberId: "x",
    verdict,
    availableModes: modes,
    previewToken: verdict === "identical" ? null : "token",
    reason: "",
    recordCount: null,
    extraTargetCount: 0,
  };
}

describe("divergenceCountsText / extraLinesOfMember", () => {
  it("按分支下标取条数：共同旧版 0 条，分支各按 branchExtraLines", () => {
    const detail = detailWithTwoBranches();
    expect(extraLinesOfMember(detail, "a")).toBe(0);
    expect(extraLinesOfMember(detail, "b")).toBe(3);
    expect(extraLinesOfMember(detail, "c")).toBe(5);
    expect(isCommonMember(detail, "a")).toBe(true);
    expect(isCommonMember(detail, "b")).toBe(false);
  });

  it("没有分歧 / 老后端缺 branchExtraLines 时一律 0，不编数字", () => {
    const plain = detailWithTwoBranches({ divergence: undefined, summaryStatus: "latest" });
    expect(extraLinesOfMember(plain, "b")).toBe(0);
    const legacy = detailWithTwoBranches({
      divergence: { commonMemberIds: ["a"], branches: [["b"], ["c"]] },
    });
    expect(extraLinesOfMember(legacy, "b")).toBe(0);
    expect(divergenceCountsText(12, 3)).toBe("共同 12 条 · 本份多 3 条");
    expect(divergenceCountsText(null, 0)).toBe("本份多 0 条");
    expect(divergenceCountsText(12, 0)).toBe("共同 12 条 · 本份多 0 条");
  });
});

describe("keptBranchesOf / unifyConfirmText", () => {
  it("未覆盖的独立分支只算「确实有独有记录且本次不写」的那一份", () => {
    const detail = detailWithTwoBranches();
    // 来源是 B（分支 1），C 因为判不了先后拿不到预览 → 不会被覆盖。
    const kept = keptBranchesOf({
      detail,
      plan: plan("b", [
        { memberId: "a", accountName: "账号A", preview: preview("fastForward", ["fastForward"]), error: null },
        { memberId: "c", accountName: "账号C", preview: null, error: "无法确认先后" },
      ]),
    });
    expect(kept).toEqual([{ memberId: "c", accountName: "账号C", extraLines: 5 }]);
    expect(unifyConfirmText({ syncCount: 1, kept })).toBe(
      "本次会同步 1 份；不会覆盖「账号C」——它有 5 条独有记录",
    );
  });

  it("内容相同的目标不算「不会覆盖」：它没有独有记录", () => {
    const detail = detailWithTwoBranches();
    const kept = keptBranchesOf({
      detail,
      plan: plan("b", [
        { memberId: "a", accountName: "账号A", preview: preview("identical", []), error: null },
        { memberId: "c", accountName: "账号C", preview: preview("fastForward", ["fastForward"]), error: null },
      ]),
    });
    expect(kept).toEqual([]);
    expect(unifyConfirmText({ syncCount: 1, kept })).toBe("本次会同步 1 份；不会改动其它账号的内容");
  });

  it("多条未覆盖分支时逐条列出条数", () => {
    const detail = detailWithTwoBranches();
    const kept = keptBranchesOf({
      detail,
      plan: plan("a", [
        { memberId: "b", accountName: "账号B", preview: null, error: "无法确认先后" },
        { memberId: "c", accountName: "账号C", preview: null, error: "无法确认先后" },
      ]),
    });
    expect(unifyKeptNotice(kept)).toBe("不会覆盖 「账号B」（3 条独有记录）、「账号C」（5 条独有记录）");
    expect(unifyConfirmText({ syncCount: 0, kept })).toContain("本次会同步 0 份");
  });

  it("没有未覆盖分支时不出现「不会覆盖」那半句", () => {
    expect(unifyKeptNotice([])).toBeNull();
  });

  it("「会同步 N 份」只数真正会写入的目标：写不了的那份不能算进去", () => {
    // 线上现场：来源 = 分支 1，另一个分支拿不到核对凭据（diverge 时 token 为 null），
    // 于是「会同步 2 份」与「不会覆盖 C」同时出现在一句话里 —— 自相矛盾。
    const plan2 = plan("b", [
      { memberId: "a", accountName: "账号A", preview: preview("fastForward", ["fastForward"]), error: null },
      { memberId: "c", accountName: "账号C", preview: preview("diverge", []), error: null },
    ]);
    expect([...writtenMemberIds(plan2)]).toEqual(["a"]);
    const kept = keptBranchesOf({ detail: detailWithTwoBranches(), plan: plan2 });
    expect(unifyConfirmText({ syncCount: writtenMemberIds(plan2).size, kept })).toBe(
      "本次会同步 1 份；不会覆盖「账号C」——它有 5 条独有记录",
    );
  });

  it("预览失败 / 已一致的目标不算「会写入」", () => {
    const plan3 = plan("a", [
      { memberId: "b", accountName: "账号B", preview: null, error: "预览失败" },
      { memberId: "c", accountName: "账号C", preview: preview("identical", []), error: null },
    ]);
    expect([...writtenMemberIds(plan3)]).toEqual([]);
    expect(writtenMemberIds(plan("a", [
      { memberId: "b", accountName: "账号B", preview: preview("ahead", ["unifyOverwrite"]), error: null },
    ])).size).toBe(1);
  });
});

describe("remainingBranchesAfterUnify", () => {
  it("统一后仍独立的分支：来源所在的那条要排除，其余按条数报", () => {
    const detail = detailWithTwoBranches();
    const remaining = remainingBranchesAfterUnify(detail, "b");
    expect(remaining).toEqual([{ memberId: "c", accountName: "账号C", extraLines: 5 }]);
    expect(remainingBranchesToast(remaining)).toBe("仍有 1 个独立分支（账号C，独有 5 条），未被修改");
  });

  it("统一后已无分歧：不补任何提示", () => {
    const detail = detailWithTwoBranches({ divergence: undefined, summaryStatus: "latest" });
    expect(remainingBranchesAfterUnify(detail, "b")).toEqual([]);
    expect(remainingBranchesToast([])).toBeNull();
  });

  it("两条分支都还在时逐条列出", () => {
    const remaining = remainingBranchesAfterUnify(detailWithTwoBranches(), "a");
    expect(remainingBranchesToast(remaining)).toBe(
      "仍有 2 个独立分支（账号B，独有 3 条 / 账号C，独有 5 条），未被修改",
    );
  });
});

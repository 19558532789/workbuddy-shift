import { describe, expect, it } from "vitest";

import type {
  SessionGroupUnifyPlan,
  SessionSyncMode,
  SessionSyncVerdict,
} from "@/lib/types";

import { overwriteList, unchangedTargets } from "./unify-lists";

/**
 * 「以此账号为准」确认框清单的纯函数单测（ISS-07-B2）。
 *
 * 钉住四件最容易回退的事：
 * 1. diverge / ahead 走覆盖现有内容；fastForward 走追加同步；
 * 2. identical 进「不受影响」，不进覆盖清单；
 * 3. unknown（无任何可写模式）被阻塞清单收走，这里不补覆盖模式；
 * 4. 清单逐名列账号名，不只给个数。
 */

function target(
  memberId: string,
  accountName: string,
  verdict: SessionSyncVerdict,
  modes: SessionSyncMode[],
) {
  return {
    memberId,
    accountName,
    error: null,
    preview: {
      client: "workbuddy" as const,
      variantScope: null,
      groupId: "g-1",
      sourceMemberId: "m-src",
      targetMemberId: memberId,
      verdict,
      availableModes: modes,
      previewToken: "tok",
      reason: "",
      recordCount: null,
      extraTargetCount: 0,
    },
  };
}

function plan(targets: ReturnType<typeof target>[]): SessionGroupUnifyPlan {
  return {
    client: "workbuddy",
    groupId: "g-1",
    sourceMemberId: "m-src",
    sourceName: "来源账号",
    targets,
  };
}

describe("overwriteList（覆盖清单）", () => {
  it("diverge / ahead 标为覆盖现有内容，逐名列账号", () => {
    const entries = overwriteList(plan([
      target("m-a", "分叉账号", "diverge", ["unifyOverwrite"]),
      target("m-b", "领先账号", "ahead", ["overwrite"]),
    ]));

    expect(entries).toEqual([
      { memberId: "m-a", accountName: "分叉账号", action: "覆盖现有内容" },
      { memberId: "m-b", accountName: "领先账号", action: "覆盖现有内容" },
    ]);
  });

  it("fastForward 只追加、不覆盖，不进覆盖清单", () => {
    const entries = overwriteList(plan([
      target("m-c", "落后账号", "fastForward", ["fastForward"]),
    ]));

    expect(entries).toEqual([]);
  });

  it("identical 不进覆盖清单；unknown 无模式也不被补覆盖", () => {
    const entries = overwriteList(plan([
      target("m-d", "一致账号", "identical", []),
      target("m-e", "无法判定账号", "unknown", []),
    ]));

    expect(entries).toEqual([]);
  });
});

describe("unchangedTargets（不受影响清单）", () => {
  it("只收 identical 目标的账号名", () => {
    const names = unchangedTargets(plan([
      target("m-d", "一致账号", "identical", []),
      target("m-a", "分叉账号", "diverge", ["unifyOverwrite"]),
    ]));

    expect(names).toEqual(["一致账号"]);
  });
});

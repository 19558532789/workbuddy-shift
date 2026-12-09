import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { SessionGroupSummary } from "@/lib/types";

import { SessionGroupCard } from "./group-list";

/**
 * 会话组列表卡单测（ISS-07-A）。
 *
 * 钉住「条数取最新副本」这一行：列表卡的 N 条内容取活动时间最新的代表副本，
 * 不代表所有账号内容一致——必须在卡片上注明，避免用户以为内容已全部对齐。
 */

const group: SessionGroupSummary = {
  key: "g-1",
  client: "workbuddy",
  variantScope: null,
  groupId: "g-1",
  groupVariant: "cn",
  title: "测试会话",
  projectLabel: "未归属项目",
  latestActivityAt: 1700000000000,
  memberCount: 2,
  activeMemberCount: 2,
  accountNames: ["账号一", "账号二"],
  summaryStatus: "latest",
  summaryText: "内容一致",
  safeSourceMemberId: null,
  hasSafeSource: true,
  recordCount: 5,
};

describe("SessionGroupCard（条数口径注明）", () => {
  it("卡片注明条数取最新副本，不代表全部一致", () => {
    const html = renderToStaticMarkup(
      <SessionGroupCard
        group={group}
        selected={false}
        onSelect={() => {}}
        onRequestDelete={() => {}}
        selection={{ enabled: false, checkedIds: new Set(), onToggle: () => {} }}
      />,
    );

    expect(html).toContain("条数取最新副本");
    expect(html).toContain("5 条内容");
  });
});

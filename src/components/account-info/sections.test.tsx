import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { AccountMeta, CreditExpiry, CreditResource, TravelStatus } from "@/lib/types";

import { renewalStatusRows } from "./renewal-status";
import {
  AccountHealthSection,
  checkinStateText,
  CreditsSummarySection,
  DiagnosticsSection,
  lastUsedText,
  QuickActionsSection,
  RecentUsageSection,
  RenewalStatusSection,
  travelStateText,
} from "./sections";

/**
 * Q10 / Q18 区块渲染（`renderToStaticMarkup`，与仓库其它组件测试同一套 node 环境）。
 *
 * 断言的是「改前没有、改后有」的那几个点：三行续期状态的文案、积分摘要与诊断的
 * 默认收起、快捷动作的三个入口，以及缺失值不渲染成 `NaN` / `Invalid Date`。
 */

const NOW = new Date("2026-12-05T14:56:00").getTime();
const HOUR = 3_600_000;
const DAY = 86_400_000;

function account(overrides: Partial<AccountMeta> = {}): AccountMeta {
  return {
    id: "acc-1",
    uid: "u-1",
    email: "user@example.com",
    nickname: "灰太狼",
    enterpriseName: null,
    expiresAt: null,
    refreshExpiresAt: null,
    refreshedAt: null,
    createdAt: null,
    needsRelogin: false,
    needsReloginReason: null,
    ...overrides,
  };
}

function resource(overrides: Partial<CreditResource> = {}): CreditResource {
  return {
    packageCode: "pkg",
    packageName: "积分包",
    total: 2000,
    remaining: 1500,
    used: 500,
    status: 1,
    expireAt: NOW + 10 * DAY,
    expired: false,
    expiringSoon: false,
    ...overrides,
  };
}

function markup(element: ReturnType<typeof createElement>): string {
  return renderToStaticMarkup(element);
}

describe("RenewalStatusSection（Q10）", () => {
  const rows = renewalStatusRows(
    account({ refreshedAt: NOW - 62 * HOUR, expiresAt: NOW + 609 * HOUR, refreshExpiresAt: NOW + 27 * DAY }),
    NOW,
    7,
  );

  it("三行都是「绝对时刻（相对时长）」双写法", () => {
    const html = markup(
      createElement(RenewalStatusSection, { rows, needsRelogin: false, riskNotes: [] }),
    );
    expect(html).toContain("本工具上次刷新");
    expect(html).toContain("登录凭据到期");
    expect(html).toContain("刷新凭据到期");
    expect(html).toContain("(2 天 14 小时前)");
    expect(html).toContain("(还剩 25 天)");
    expect(html).toContain("(还剩 27 天)");
    expect(html).toContain("官方客户端可能已单独续期");
  });

  it("字段缺失时显示「未知」，不出现 NaN / Invalid Date", () => {
    const emptyRows = renewalStatusRows(account(), NOW, 7);
    const html = markup(
      createElement(RenewalStatusSection, { rows: emptyRows, needsRelogin: false, riskNotes: [] }),
    );
    expect(html.match(/未知/g)?.length).toBe(3);
    expect(html).not.toContain("NaN");
    expect(html).not.toContain("Invalid Date");
  });

  it("needsRelogin 时徽标覆盖成「需重新登录」", () => {
    const html = markup(
      createElement(RenewalStatusSection, { rows, needsRelogin: true, riskNotes: [] }),
    );
    expect(html).toContain("需重新登录");
  });
});

describe("AccountHealthSection（Q18）", () => {
  it("健康（>= keepalive_days）时整块不渲染", () => {
    expect(markup(createElement(AccountHealthSection, { summary: null }))).toBe("");
  });

  it("临近到期给 warning 徽标与「还剩」原文", () => {
    const html = markup(
      createElement(AccountHealthSection, {
        summary: {
          tone: "warning",
          label: "临近到期",
          detail: "登录凭据还剩 6 天（本工具默认每 7 天至少续期一次）。",
          overridesRenewalTone: false,
        },
      }),
    );
    expect(html).toContain("账号健康");
    expect(html).toContain("临近到期");
    expect(html).toContain("还剩 6 天");
  });

  it("需重新登录给 danger 徽标 + 后端原因原文", () => {
    const html = markup(
      createElement(AccountHealthSection, {
        summary: {
          tone: "danger",
          label: "需重新登录",
          detail: "refresh token 已失效（12153）",
          overridesRenewalTone: true,
        },
      }),
    );
    expect(html).toContain("需重新登录");
    expect(html).toContain("refresh token 已失效（12153）");
  });
});

describe("CreditsSummarySection（Q18）", () => {
  const credit: CreditExpiry = {
    ok: true,
    totalRemaining: 4200,
    resources: [resource({ remaining: 1500 }), resource({ remaining: 2000 }), resource({ remaining: 700 })],
  };

  it("摘要常显：总剩余 + 积分包数量", () => {
    const html = markup(
      createElement(CreditsSummarySection, {
        credit,
        open: false,
        onOpenChange: () => {},
      }),
    );
    expect(html).toContain("4,200 积分 · 3 个积分包");
  });

  it("默认收起时不渲染明细，展开后给全部积分包（卡片只列前 2 个）", () => {
    const collapsed = markup(
      createElement(CreditsSummarySection, { credit, open: false, onOpenChange: () => {} }),
    );
    // 收起时只有摘要行（4,200），明细里的 2,000 / 700 一个都不渲染。
    expect(collapsed).not.toContain("2,000");
    const expanded = markup(
      createElement(CreditsSummarySection, { credit, open: true, onOpenChange: () => {} }),
    );
    // 卡片只列前 2 个，弹窗展开后三个都在。
    expect(expanded).toContain("1,500");
    expect(expanded).toContain("2,000");
    expect(expanded).toContain("700");
  });

  it("未加载时写「积分未加载」，不显示成 0", () => {
    const html = markup(
      createElement(CreditsSummarySection, { open: false, onOpenChange: () => {} }),
    );
    expect(html).toContain("积分未加载");
    expect(html).not.toContain("0 积分");
  });

  it("查询失败时展示后端错误原文", () => {
    const html = markup(
      createElement(CreditsSummarySection, {
        credit: { ok: false, error: "积分接口返回 429" },
        open: false,
        onOpenChange: () => {},
      }),
    );
    expect(html).toContain("积分接口返回 429");
  });
});

describe("DiagnosticsSection（Q18）", () => {
  it("默认收起：不渲染内部 ID；展开后给出 ID 与创建时间", () => {
    const collapsed = markup(
      createElement(DiagnosticsSection, {
        account: account({ createdAt: new Date(2026, 10, 1, 9, 30).getTime() }),
        open: false,
        onOpenChange: () => {},
      }),
    );
    expect(collapsed).not.toContain("acc-1");
    const expanded = markup(
      createElement(DiagnosticsSection, {
        account: account({ createdAt: new Date(2026, 10, 1, 9, 30).getTime() }),
        open: true,
        onOpenChange: () => {},
      }),
    );
    expect(expanded).toContain("acc-1");
    expect(expanded).toContain("2026/11/01 09:30");
  });
});

describe("QuickActionsSection（Q18）", () => {
  it("三个动作都渲染，且有 handler 时可点", () => {
    const html = markup(
      createElement(QuickActionsSection, {
        busy: null,
        onRefreshToken: () => {},
        onRefreshCredits: () => {},
        onRelogin: () => {},
      }),
    );
    expect(html).toContain("立即续期");
    expect(html).toContain("刷新积分");
    expect(html).toContain("重新登录");
    // 静态标记里「禁用」体现为 disabled=""（类名里的 disabled: 前缀不算）。
    expect(html).not.toContain('disabled=""');
  });

  it("没有 handler 时置灰（不静默失效）", () => {
    const html = markup(createElement(QuickActionsSection, { busy: null }));
    expect(html.match(/disabled=""/g)?.length).toBe(3);
  });
});

describe("RecentUsageSection（Q18）", () => {
  const travel: TravelStatus = { label: "finished", rewardCredit: 50, locationName: "大理" };

  it("无记录写「从未使用」，签到 / 旅行有明确文案", () => {
    const html = markup(
      createElement(RecentUsageSection, {
        account: account(),
        now: NOW,
        todayCheckedIn: false,
        travelStatus: travel,
      }),
    );
    expect(html).toContain("从未使用");
    expect(html).toContain("今日未签到");
    expect(html).toContain("已结束 · 大理 · +50");
  });

  it("有记录时给相对时长 + 来源端", () => {
    const html = markup(
      createElement(RecentUsageSection, {
        account: account({ lastUsedAt: NOW - 3 * HOUR, lastUsedClient: "vscode" }),
        now: NOW,
        todayCheckedIn: true,
      }),
    );
    expect(html).toContain("3 小时前 · VS Code 插件");
    expect(html).toContain("今日已签到");
    expect(html).toContain("旅行状态未获取");
  });

  it("文案函数对缺失值不抛异常", () => {
    expect(lastUsedText(account({ lastUsedAt: null }), NOW)).toBe("从未使用");
    expect(checkinStateText(undefined)).toBe("签到状态未知");
    expect(travelStateText(undefined)).toBe("旅行状态未获取");
  });
});

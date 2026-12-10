import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import type { AccountMeta, RenewalAccountOwnership } from "@/lib/types";

import { RenewalOwnerStrip } from "./renewal-owner-strip";

/**
 * 账号卡上方的所有权徽标（2026-12-10 实机三条反馈的回归）：
 * 1. 「官方客户端持有」在卡片上只出现一次（徽标 / 原因 / 恢复步骤不再三连重复）；
 * 2. 有登录态快照时不给「尝试安全交接」——该动作对信封账号必然失败；
 * 3. 信封账号没有快照时直接给 OAuth，而不是一个点了就报错的按钮。
 */
function account(overrides: Partial<AccountMeta> = {}): AccountMeta {
  return {
    id: "acc-1",
    uid: "uid-1",
    email: null,
    nickname: "测试账号",
    enterpriseName: null,
    expiresAt: null,
    refreshExpiresAt: null,
    refreshedAt: null,
    createdAt: null,
    needsRelogin: false,
    needsReloginReason: null,
    credentialKind: "envelope",
    ...overrides,
  } as AccountMeta;
}

function entry(overrides: Partial<RenewalAccountOwnership> = {}): RenewalAccountOwnership {
  return {
    accountId: "acc-1",
    owner: "official_client",
    generation: 1,
    allowed: false,
    reason: "official_client_owned",
    recovery: "该账号的凭据已交给官方客户端。",
    updatedAt: null,
    updatedBy: null,
    rtJtiPrefix: null,
    ...overrides,
  };
}

function render(ownership: RenewalAccountOwnership, target = account()): string {
  return renderToStaticMarkup(
    createElement(RenewalOwnerStrip, {
      account: target,
      role: "primary",
      entry: ownership,
      claiming: false,
      onClaim: vi.fn(),
      onRelogin: vi.fn(),
    }),
  );
}

describe("RenewalOwnerStrip：文案去重与动作选择", () => {
  it("有登录态快照：只说一次「官方客户端持有」，不再给安全交接按钮", () => {
    const html = render(
      entry({
        handoffAvailable: true,
        recovery: "已保存客户端登录态快照：切回时按快照恢复，无需重新授权。",
      }),
    );
    expect((html.match(/官方客户端持有/g) ?? []).length).toBe(1);
    expect(html).toContain("可切回");
    expect(html).toContain("无需重新授权");
    expect(html).not.toContain("尝试安全交接");
  });

  it("信封账号没有快照：直接给 OAuth，不给必然失败的安全交接", () => {
    const html = render(entry());
    expect((html.match(/官方客户端持有/g) ?? []).length).toBe(1);
    expect(html).toContain("重新登录（OAuth）");
    expect(html).not.toContain("尝试安全交接");
  });

  it("客户端正在使用的账号：中性提示，不给 OAuth 按钮", () => {
    const html = render(entry({ live: true }));
    expect(html).toContain("官方客户端正在使用");
    expect(html).not.toContain("重新登录（OAuth）");
    expect(html).not.toContain("尝试安全交接");
  });

  it("明文账号没有快照：保留安全交接动作", () => {
    const html = render(entry(), account({ credentialKind: "plain" }));
    expect(html).toContain("尝试安全交接");
  });
});

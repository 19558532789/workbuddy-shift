import { describe, expect, it } from "vitest";

import { classifyCreditFailure } from "@/lib/api/credit-failure";
import type { AccountMeta, CreditExpiry } from "@/lib/types";
import type { CreditFailureState } from "@/stores/accounts";

import { buildOverviewRow } from "./overview-model";
import { credentialExpiryState, expiryRatio, expiryText, expiryTitle } from "./overview-fields";

/** 固定本地时刻（避开真实时钟）：2026-12-10 03:21。 */
const LOCAL_NOW = new Date(2026, 11, 10, 3, 21).getTime();
const HOUR = 3_600_000;

function account(overrides: Partial<AccountMeta> = {}): AccountMeta {
  return {
    id: "acc",
    uid: "uid-acc",
    email: "acc@example.com",
    nickname: "acc",
    enterpriseName: null,
    expiresAt: null,
    refreshExpiresAt: null,
    refreshedAt: null,
    createdAt: null,
    needsRelogin: false,
    needsReloginReason: null,
    credentialKind: "plain",
    ...overrides,
  } as AccountMeta;
}

function credit(overrides: Partial<CreditExpiry> = {}): CreditExpiry {
  return { ok: true, totalRemaining: 1200, totalCapacity: 2000, resources: [], ...overrides } as CreditExpiry;
}

function failure(overrides: Partial<CreditFailureState> = {}): CreditFailureState {
  return {
    kind: "network",
    message: classifyCreditFailure(new Error("error sending request")).message,
    detail: "error sending request for url (https://example.invalid)",
    at: LOCAL_NOW - 60_000,
    attempts: 3,
    nextRetryAt: LOCAL_NOW + 120_000,
    ...overrides,
  };
}

describe("ISS-13 天数 = 本地日历日差（与 shortDate 同源）", () => {
  it("同一天的两个时刻配同一个天数：01/06 08:00 与 01/06 20:00 都是 27 天", () => {
    const morning = new Date(2027, 0, 6, 8, 0).getTime();
    const evening = new Date(2027, 0, 6, 20, 0).getTime();
    expect(expiryText(morning, LOCAL_NOW)).toBe("还剩 27 天");
    expect(expiryText(evening, LOCAL_NOW)).toBe("还剩 27 天");
  });

  it("相邻两天配不同天数：01/05 = 26 天，01/06 = 27 天（旧毫秒四舍五入会把 01/05 算成 27、01/06 20:00 算成 28）", () => {
    const earlier = new Date(2027, 0, 5, 20, 0).getTime();
    const later = new Date(2027, 0, 6, 8, 0).getTime();
    expect(expiryText(earlier, LOCAL_NOW)).toBe("还剩 26 天");
    expect(expiryText(later, LOCAL_NOW)).toBe("还剩 27 天");
  });

  it("跨月：12/31 → 01/01 按日历日差；当天晚些时候仍走 <24h 小时分支", () => {
    const monthEnd = new Date(2026, 11, 31, 3, 21).getTime();
    expect(expiryText(new Date(2027, 0, 1, 20, 0).getTime(), monthEnd)).toBe("还剩 1 天");
    expect(expiryText(new Date(2026, 11, 31, 20, 0).getTime(), monthEnd)).toBe("还剩 16 小时");
  });

  it("跨年：2026-12-31 → 2027-01-01 / 01-02 天数连续，不被年份边界打乱", () => {
    const yearEnd = new Date(2026, 11, 31, 12, 0).getTime();
    expect(expiryText(new Date(2027, 0, 1, 12, 0).getTime(), yearEnd)).toBe("还剩 1 天");
    expect(expiryText(new Date(2027, 0, 2, 12, 0).getTime(), yearEnd)).toBe("还剩 2 天");
  });

  it("<24 小时仍退到小时 / 分钟分支，不按整天算", () => {
    expect(expiryText(new Date(2026, 11, 10, 20, 0).getTime(), LOCAL_NOW)).toBe("还剩 16 小时");
    expect(expiryText(new Date(2026, 11, 10, 3, 51).getTime(), LOCAL_NOW)).toBe("还剩 30 分钟");
  });

  it("已过期：不足一天给小时，满一天按日历日差算天数", () => {
    expect(expiryText(new Date(2026, 11, 9, 20, 0).getTime(), LOCAL_NOW)).toBe("已过期 7 小时");
    expect(expiryText(new Date(2026, 11, 8, 20, 0).getTime(), LOCAL_NOW)).toBe("已过期 2 天");
  });

  it("缺时间 / 非法时刻不出现 NaN / 1970", () => {
    expect(expiryText(null, LOCAL_NOW)).toBe("到期时间未知");
    expect(expiryText(Number.NaN, LOCAL_NOW)).toBe("到期时间未知");
    expect(expiryRatio(null, LOCAL_NOW)).toBeNull();
  });
});

describe("ISS-12 状态优先：吊销 / 待确认账号不上倒计时", () => {
  it("已确认吊销：到期列写「凭据已吊销」，细条与内联日期隐藏，原始时间与检查时刻进 tooltip，expiresAt 不清空", () => {
    const expiresAt = new Date(2027, 0, 5, 20, 0).getTime();
    const revoked = account({
      needsRelogin: true,
      needsReloginConfirmed: true,
      expiresAt,
      lastCheckedAt: LOCAL_NOW - 3 * HOUR,
    });
    expect(credentialExpiryState(revoked)).toBe("revoked");
    const row = buildOverviewRow(revoked, credit(), undefined, LOCAL_NOW);
    expect(row.expiryText).toBe("凭据已吊销");
    expect(row.expiryText).not.toMatch(/还剩 \d+/);
    expect(row.expiryDate).toBeNull();
    expect(row.expiryRatio).toBeNull();
    // 诊断信息保留：原始到期时刻仍在行上，只是不作为剩余时长展示。
    expect(row.expiryAt).toBe(expiresAt);
    expect(row.expiryTitle).toContain("本地记录的凭据到期时间");
    expect(row.expiryTitle).toContain("01/05");
    expect(row.expiryTitle).toContain("因凭据已吊销不再有效");
    expect(row.expiryTitle).toContain("最近检查：3 小时前");
  });

  it("未确认（可能是网络 / 5xx）：写「凭据状态待确认」，不得出现「已吊销」", () => {
    const pending = account({
      needsRelogin: true,
      expiresAt: new Date(2027, 0, 6, 8, 0).getTime(),
      lastCheckedAt: LOCAL_NOW - 30 * 60_000,
    });
    expect(credentialExpiryState(pending)).toBe("pending");
    const row = buildOverviewRow(pending, credit(), undefined, LOCAL_NOW);
    expect(row.expiryText).toBe("凭据状态待确认");
    expect(row.expiryText).not.toContain("已吊销");
    expect(row.expiryTitle).toContain("凭据状态待确认");
    expect(row.expiryTitle).not.toContain("已吊销");
  });

  it("积分 401 与凭据失效是两件事：同一行各说各的，不合并成一句", () => {
    const row = buildOverviewRow(
      account({
        needsRelogin: true,
        needsReloginConfirmed: true,
        expiresAt: new Date(2027, 0, 5, 20, 0).getTime(),
      }),
      undefined,
      failure({ kind: "unauthorized", message: "登录状态异常，需要重新登录" }),
      LOCAL_NOW,
    );
    expect(row.expiryText).toBe("凭据已吊销");
    expect(row.creditText).toBe("积分 401");
    expect(row.creditTitle).toContain("登录状态异常，需要重新登录");
  });

  it("tooltip 语义：正常账号写明这是本地记录的到期时间，并附最近检查时刻", () => {
    const row = buildOverviewRow(
      account({ expiresAt: new Date(2027, 0, 6, 20, 0).getTime(), lastCheckedAt: LOCAL_NOW - HOUR }),
      credit(),
      undefined,
      LOCAL_NOW,
    );
    expect(row.expiryTitle).toContain("本地记录的凭据到期时间");
    expect(row.expiryTitle).toContain("01/06");
    expect(row.expiryTitle).toContain("最近检查：1 小时前");
  });
});

describe("expiryTitle 纯函数兜底", () => {
  it("吊销态无到期时间时不编造日期，只给状态说明", () => {
    const title = expiryTitle("revoked", null, null, LOCAL_NOW - 2 * HOUR, LOCAL_NOW);
    expect(title).toContain("账号库里没有记录到期时间");
    expect(title).toContain("因凭据已吊销不再有效");
    expect(title).toContain("最近检查：2 小时前");
  });

  it("待确认态不写「已失效」，只说状态待确认", () => {
    const title = expiryTitle(
      "pending",
      new Date(2027, 0, 6, 8, 0).getTime(),
      null,
      null,
      LOCAL_NOW,
    );
    expect(title).toContain("凭据状态待确认");
    expect(title).not.toContain("已吊销");
    expect(title).not.toContain("已失效");
  });
});

import { describe, expect, it } from "vitest";

import type { AccountMeta } from "@/lib/types";

import {
  accountHealthSummary,
  DEFAULT_KEEPALIVE_DAYS,
  ENVELOPE_HEALTH_LABEL,
  expiryTone,
  formatElapsedSince,
  formatExpiryRemaining,
  formatStatusClock,
  renewalRiskNotes,
  renewalStatusRows,
} from "./renewal-status";

/**
 * Q10 续期状态 / Q18 健康摘要的判定（纯函数）。
 *
 * 覆盖点直接对着问题清单的验收标准：
 * - 灰太狼弹窗「2 天 14 小时前 / 还剩 25 天 / 还剩 27 天」，且无警告色；
 * - 剩 6 天 → 注意，剩 2 天 → 警告，已过期 → 危险（阈值与卡片徽标同源 `keepalive_days`）；
 * - `needsRelogin` 覆盖以上状态；
 * - 任一字段缺失显示「未知」，不出现 `NaN` / `Invalid Date`。
 */

const NOW = new Date("2026-12-05T14:56:00").getTime();
const HOUR = 3_600_000;
const DAY = 86_400_000;

function account(overrides: Partial<AccountMeta> = {}): AccountMeta {
  return {
    id: "acc-1",
    uid: "u-1",
    email: "user@example.com",
    nickname: "测试账号",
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

describe("formatElapsedSince", () => {
  it("分钟 / 小时 / 天+小时三档都向下取整", () => {
    expect(formatElapsedSince(NOW - 30_000, NOW)).toBe("刚刚");
    expect(formatElapsedSince(NOW - 5 * 60_000, NOW)).toBe("5 分钟前");
    expect(formatElapsedSince(NOW - (59 * 60_000 + 59_000), NOW)).toBe("59 分钟前");
    expect(formatElapsedSince(NOW - (5 * HOUR + 59 * 60_000), NOW)).toBe("5 小时前");
    expect(formatElapsedSince(NOW - (23 * HOUR + 59 * 60_000), NOW)).toBe("23 小时前");
    // 灰太狼：63 小时前 = 2 天 14 小时
    expect(formatElapsedSince(NOW - (62 * HOUR + 30 * 60_000), NOW)).toBe("2 天 14 小时前");
  });

  it("缺失 / 0 / 非法值返回 null（调用方显示「未知」，不出现 NaN）", () => {
    expect(formatElapsedSince(null, NOW)).toBeNull();
    expect(formatElapsedSince(undefined, NOW)).toBeNull();
    expect(formatElapsedSince(0, NOW)).toBeNull();
    expect(formatElapsedSince(Number.NaN, NOW)).toBeNull();
  });

  it("时钟回拨按「刚刚」处理，不出现负数时长", () => {
    expect(formatElapsedSince(NOW + 5 * HOUR, NOW)).toBe("刚刚");
  });
});

describe("formatExpiryRemaining", () => {
  it("< 48h 用小时、>= 48h 用天，一律向下取整", () => {
    expect(formatExpiryRemaining(NOW + 30_000, NOW)).toBe("还剩 1 分钟");
    expect(formatExpiryRemaining(NOW + 45 * 60_000, NOW)).toBe("还剩 45 分钟");
    expect(formatExpiryRemaining(NOW + 5 * HOUR, NOW)).toBe("还剩 5 小时");
    expect(formatExpiryRemaining(NOW + 47 * HOUR, NOW)).toBe("还剩 47 小时");
    // 灰太狼：登录凭据剩 609h ≈ 25.4 天 → 25 天；刷新凭据剩 27 天
    expect(formatExpiryRemaining(NOW + 609 * HOUR, NOW)).toBe("还剩 25 天");
    expect(formatExpiryRemaining(NOW + 27 * DAY, NOW)).toBe("还剩 27 天");
  });

  it("已过期给「已过期 N 天 / N 小时 / 已过期」", () => {
    expect(formatExpiryRemaining(NOW - 10_000, NOW)).toBe("已过期");
    expect(formatExpiryRemaining(NOW - 3 * HOUR, NOW)).toBe("已过期 3 小时");
    expect(formatExpiryRemaining(NOW - 2 * DAY, NOW)).toBe("已过期 2 天");
  });

  it("缺失返回 null", () => {
    expect(formatExpiryRemaining(null, NOW)).toBeNull();
    expect(formatExpiryRemaining(0, NOW)).toBeNull();
  });
});

describe("formatStatusClock", () => {
  it("本地时区的 YYYY-MM-DD HH:mm，缺失返回 null（不渲染 Invalid Date）", () => {
    const ts = new Date(2026, 11, 2, 20, 14).getTime();
    expect(formatStatusClock(ts)).toBe("2026-12-02 20:14");
    expect(formatStatusClock(null)).toBeNull();
    expect(formatStatusClock(0)).toBeNull();
    expect(formatStatusClock(Number.NaN)).toBeNull();
  });
});

describe("expiryTone（与 Q9 卡片徽标同一套阈值）", () => {
  it("默认 7 天：>=7 中性、<7 注意、<3 警告、已过期危险", () => {
    expect(expiryTone(NOW + 25 * DAY, NOW, DEFAULT_KEEPALIVE_DAYS)).toBe("neutral");
    expect(expiryTone(NOW + 7 * DAY, NOW, DEFAULT_KEEPALIVE_DAYS)).toBe("neutral");
    expect(expiryTone(NOW + 6 * DAY, NOW, DEFAULT_KEEPALIVE_DAYS)).toBe("warning");
    expect(expiryTone(NOW + 3 * DAY, NOW, DEFAULT_KEEPALIVE_DAYS)).toBe("warning");
    expect(expiryTone(NOW + 2 * DAY, NOW, DEFAULT_KEEPALIVE_DAYS)).toBe("danger");
    expect(expiryTone(NOW - HOUR, NOW, DEFAULT_KEEPALIVE_DAYS)).toBe("danger");
  });

  it("阈值跟着 keepalive_days 走；关闭保活（<=0）只保留「已过期 = 危险」", () => {
    expect(expiryTone(NOW + 20 * DAY, NOW, 30)).toBe("warning");
    // 阈值 2 天：剩 4 天中性、剩 1 天已是「不足阈值」→ 危险
    expect(expiryTone(NOW + 4 * DAY, NOW, 2)).toBe("neutral");
    expect(expiryTone(NOW + DAY, NOW, 2)).toBe("danger");
    expect(expiryTone(NOW + 2 * DAY, NOW, 0)).toBe("neutral");
    expect(expiryTone(NOW - DAY, NOW, 0)).toBe("danger");
    expect(expiryTone(NOW + 2 * DAY, NOW, null)).toBe("danger");
  });

  it("缺失到期时间一律中性（不猜风险）", () => {
    expect(expiryTone(null, NOW, DEFAULT_KEEPALIVE_DAYS)).toBe("neutral");
    expect(expiryTone(0, NOW, DEFAULT_KEEPALIVE_DAYS)).toBe("neutral");
  });
});

describe("renewalStatusRows", () => {
  it("三行固定顺序：本工具上次刷新 / 登录凭据到期 / 刷新凭据到期", () => {
    const rows = renewalStatusRows(account({ refreshedAt: NOW - 62 * HOUR }), NOW, 7);
    expect(rows.map((row) => row.label)).toEqual([
      "本工具上次刷新",
      "登录凭据到期",
      "刷新凭据到期",
    ]);
    expect(rows[0].relative).toBe("2 天 14 小时前");
  });

  it("灰太狼形态：剩 609h / 27 天都不上警告色", () => {
    const rows = renewalStatusRows(
      account({ refreshedAt: NOW - 63 * HOUR, expiresAt: NOW + 609 * HOUR, refreshExpiresAt: NOW + 27 * DAY }),
      NOW,
      7,
    );
    expect(rows[0].tone).toBe("neutral");
    expect(rows[1].relative).toBe("还剩 25 天");
    expect(rows[1].tone).toBe("neutral");
    expect(rows[2].relative).toBe("还剩 27 天");
    expect(rows[2].tone).toBe("neutral");
  });

  it("字段缺失时保留三行、显示「未知」（clock/relative 都是 null）", () => {
    const rows = renewalStatusRows(account(), NOW, 7);
    expect(rows).toHaveLength(3);
    for (const row of rows) {
      expect(row.clock).toBeNull();
      expect(row.relative).toBeNull();
      expect(row.tone).toBe("neutral");
      expect(row.missingHint.length).toBeGreaterThan(0);
    }
  });

  it("刷新时间只认 refreshedAt，不拿 createdAt 冒充（与卡片徽标的兜底刻意不同）", () => {
    const rows = renewalStatusRows(account({ createdAt: NOW - 30 * DAY }), NOW, 7);
    expect(rows[0].clock).toBeNull();
    expect(rows[0].relative).toBeNull();
  });
});

describe("ISS-12 续期状态三行：状态优先，不上倒计时", () => {
  it("已确认吊销：到期行写「凭据已吊销」，clock 仍保留原始到期时刻（诊断信息不清空）", () => {
    const rows = renewalStatusRows(
      account({
        needsRelogin: true,
        needsReloginConfirmed: true,
        expiresAt: NOW + 27 * DAY,
        refreshExpiresAt: NOW + 30 * DAY,
      }),
      NOW,
      7,
    );
    expect(rows[1].relative).toBe("凭据已吊销");
    expect(rows[2].relative).toBe("凭据已吊销");
    expect(rows[1].relative).not.toMatch(/还剩 \d+/);
    expect(rows[1].clock).toBe(formatStatusClock(NOW + 27 * DAY));
  });

  it("未确认（可能是网络 / 5xx）：写「凭据状态待确认」，不得出现「已吊销」", () => {
    const rows = renewalStatusRows(account({ needsRelogin: true, expiresAt: NOW + 27 * DAY }), NOW, 7);
    expect(rows[1].relative).toBe("凭据状态待确认");
    expect(rows[1].relative).not.toContain("已吊销");
  });
});

describe("accountHealthSummary（阈值 = keepalive_days，健康不显示）", () => {
  const ok = (overrides: Partial<AccountMeta> = {}) =>
    account({ expiresAt: NOW + 20 * DAY, refreshExpiresAt: NOW + 27 * DAY, ...overrides });

  it("≥ keepalive_days 天：返回 null，整块不渲染", () => {
    expect(accountHealthSummary(ok(), NOW, 7)).toBeNull();
    // 恰好 7 天仍然不显示（边界在「<」上）。
    expect(accountHealthSummary(account({ expiresAt: NOW + 7 * DAY }), NOW, 7)).toBeNull();
    // 配置未加载按出厂 7 天。
    expect(accountHealthSummary(ok(), NOW, null)).toBeNull();
  });

  it("< keepalive_days 天 → warning，< 3 天 → danger，已过期 → danger", () => {
    const warn = accountHealthSummary(account({ expiresAt: NOW + 6 * DAY }), NOW, 7);
    expect(warn?.tone).toBe("warning");
    expect(warn?.label).toBe("临近到期");
    expect(warn?.detail).toContain("登录凭据还剩 6 天");

    const soon = accountHealthSummary(account({ expiresAt: NOW + 2 * DAY }), NOW, 7);
    expect(soon?.tone).toBe("danger");
    expect(soon?.label).toBe("即将到期");
    expect(soon?.detail).toContain("需要重新登录");

    const expired = accountHealthSummary(account({ expiresAt: NOW - 2 * DAY }), NOW, 7);
    expect(expired?.tone).toBe("danger");
    expect(expired?.label).toBe("凭据已过期");
    expect(expired?.detail).toContain("登录凭据已过期 2 天");
  });

  it("阈值跟着 keepalive_days 走：30 天阈值下剩 20 天也算 warning", () => {
    expect(accountHealthSummary(ok(), NOW, 30)?.tone).toBe("warning");
    // 保活关闭（<=0）不再按天数吵，只有已过期才报。
    expect(accountHealthSummary(ok(), NOW, 0)).toBeNull();
    expect(accountHealthSummary(account({ expiresAt: NOW - HOUR }), NOW, 0)?.tone).toBe("danger");
  });

  it("两条到期时间里取更早的那条", () => {
    const summary = accountHealthSummary(
      account({ expiresAt: NOW + 20 * DAY, refreshExpiresAt: NOW + 2 * DAY }),
      NOW,
      7,
    );
    expect(summary?.tone).toBe("danger");
    expect(summary?.detail).toContain("刷新凭据");
  });

  it("需重新登录：带后端原因原文，并覆盖续期状态色", () => {
    const summary = accountHealthSummary(
      account({ needsRelogin: true, needsReloginReason: "refresh token 已失效（12153）" }),
      NOW,
      7,
    );
    expect(summary?.tone).toBe("danger");
    expect(summary?.label).toBe("需重新登录");
    expect(summary?.detail).toBe("refresh token 已失效（12153）");
    expect(summary?.overridesRenewalTone).toBe(true);
  });

  it("信封凭据：说「无法自动续期」，不当成失效", () => {
    const summary = accountHealthSummary(
      account({ credentialKind: "envelope", needsRelogin: true, needsReloginReason: "x" }),
      NOW,
      7,
    );
    expect(summary?.label).toBe(ENVELOPE_HEALTH_LABEL);
    expect(summary?.tone).toBe("neutral");
    expect(summary?.overridesRenewalTone).toBe(false);
  });

  it("无凭据（missing）按需重新登录处理", () => {
    const summary = accountHealthSummary(account({ credentialKind: "missing" }), NOW, 7);
    expect(summary?.label).toBe("需重新登录");
    expect(summary?.overridesRenewalTone).toBe(true);
  });

  it("续期暂时失败：展示后端全文案；但凭据已过期时以到期为准", () => {
    const failureOnly = accountHealthSummary(
      account({ refreshFailureReason: "续期成功，但账号库写入失败：磁盘空间不足" }),
      NOW,
      7,
    );
    expect(failureOnly?.tone).toBe("warning");
    expect(failureOnly?.label).toBe("续期暂时失败");
    expect(failureOnly?.detail).toBe("续期成功，但账号库写入失败：磁盘空间不足");

    const expired = accountHealthSummary(
      account({ expiresAt: NOW - DAY, refreshFailureReason: "网络超时" }),
      NOW,
      7,
    );
    expect(expired?.tone).toBe("danger");
    expect(expired?.label).toBe("凭据已过期");
  });
});

describe("renewalRiskNotes", () => {
  it("三层说明分开，第二句带实际天数", () => {
    const notes = renewalRiskNotes(7);
    expect(notes[0]).toContain("刷新凭据到期");
    expect(notes[1]).toContain("每 7 天");
    expect(notes[2]).toContain("不做保证");
  });

  it("保活关闭时如实说明，不假装还会自动续期", () => {
    const notes = renewalRiskNotes(0);
    expect(notes[1]).toContain("已关闭");
    expect(notes[1]).not.toContain("每 0 天");
  });

  it("配置未加载（null）按出厂默认 7 天", () => {
    expect(renewalRiskNotes(null)[1]).toContain("每 7 天");
  });
});

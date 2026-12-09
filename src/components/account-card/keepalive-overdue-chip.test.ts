/**
 * Q9 验收矩阵：卡片徽标与 core（`overdue_from_expiry` / `keepalive_overdue_accounts`）、
 * 托盘（`src-tauri/src/tray/tests/misc.rs`）**逐条同表**。
 *
 * 三处对同一输入必须给出同一结论：剩 25 天不报 / 剩 6 天 warning / 剩 2 天 danger /
 * 已过期 danger / `expiresAt` 缺失退化且不出现 NaN / `keepalive_days <= 0` 不报。
 */
import { describe, expect, it } from "vitest";

import type { AccountMeta, CheckinConfig } from "@/lib/types";

import {
  KEEPALIVE_LAST_CHECKED_HINT,
  KEEPALIVE_OVERDUE_HINT,
  keepaliveOverdueChip,
} from "./keepalive-overdue-chip";

const NOW = 1_800_000_000_000;
const HOUR = 3_600_000;
const DAY = 24 * HOUR;

function account(patch: Partial<AccountMeta> = {}): AccountMeta {
  return {
    id: "account-1",
    uid: "uid-1",
    email: null,
    nickname: null,
    enterpriseName: null,
    expiresAt: null,
    refreshExpiresAt: null,
    refreshedAt: NOW - 150 * HOUR,
    createdAt: null,
    needsRelogin: false,
    needsReloginReason: null,
    ...patch,
  };
}

function config(patch: Partial<CheckinConfig> = {}): CheckinConfig {
  return {
    enabled: true,
    checkin_start: "",
    checkin_end: "",
    keepalive_days: 7,
    keepalive_max_idle_hours: 72,
    keepalive_shard_days: 7,
    keepalive_only_when_due: false,
    lazy_refresh_hours: 24,
    ...patch,
  };
}

describe("keepaliveOverdueChip 到期判据（Q9）", () => {
  it("does not flag a healthy account that only the official client renewed", () => {
    // 灰太狼那个现场：剩 609 小时（约 25 天）、本工具 63 小时没续期。
    // 旧判据会说「已 63 小时未续期」，到期判据一个字都不说。
    expect(
      keepaliveOverdueChip(
        account({ expiresAt: NOW + 609 * HOUR, refreshedAt: NOW - 63 * HOUR }),
        config(),
        NOW,
      ),
    ).toBeNull();
  });

  it("flags six days remaining as a warning", () => {
    expect(keepaliveOverdueChip(account({ expiresAt: NOW + 6 * DAY }), config(), NOW)).toEqual({
      label: "还剩 6 天到期",
      hint: KEEPALIVE_OVERDUE_HINT,
      level: "warning",
      criterion: "expiry",
    });
  });

  it("flags two days remaining as a danger", () => {
    expect(keepaliveOverdueChip(account({ expiresAt: NOW + 2 * DAY }), config(), NOW)).toEqual({
      label: "还剩 2 天到期",
      hint: KEEPALIVE_OVERDUE_HINT,
      level: "danger",
      criterion: "expiry",
    });
  });

  it("flags an expired account as a danger with the elapsed time", () => {
    const chip = keepaliveOverdueChip(account({ expiresAt: NOW - 2 * DAY }), config(), NOW);
    expect(chip?.label).toBe("已过期 2 天");
    expect(chip?.level).toBe("danger");
    expect(chip?.criterion).toBe("expiry");
  });

  it("keeps the 7-day and 3-day boundaries on the same side as core", () => {
    // 正好 7 天 = 阈值 → 不报；正好 3 天 → warning（danger 是「不足 3 天」）。
    expect(keepaliveOverdueChip(account({ expiresAt: NOW + 7 * DAY }), config(), NOW)).toBeNull();
    expect(
      keepaliveOverdueChip(account({ expiresAt: NOW + 3 * DAY }), config(), NOW)?.level,
    ).toBe("warning");
    // 不足 48 小时按小时表达（与 Q10 弹窗同一个取整口径）。
    expect(
      keepaliveOverdueChip(account({ expiresAt: NOW + 36 * HOUR }), config(), NOW)?.label,
    ).toBe("还剩 36 小时到期");
  });

  it("follows the configured threshold instead of a hardcoded week", () => {
    // keepalive_days = 14：剩 10 天也要提示（仍是 warning，不到 3 天）。
    expect(
      keepaliveOverdueChip(account({ expiresAt: NOW + 10 * DAY }), config({ keepalive_days: 14 }), NOW),
    ).toMatchObject({ label: "还剩 10 天到期", level: "warning" });
  });

  it("never reports while background keepalive is disabled", () => {
    expect(keepaliveOverdueChip(account(), config({ keepalive_days: 0 }), NOW)).toBeNull();
    expect(
      keepaliveOverdueChip(
        account({ expiresAt: NOW - 2 * DAY }),
        config({ keepalive_days: 0 }),
        NOW,
      ),
    ).toBeNull();
  });

  it("does not duplicate the needs-relogin warning", () => {
    expect(
      keepaliveOverdueChip(
        account({ needsRelogin: true, needsReloginReason: "revoked", expiresAt: NOW - DAY }),
        config(),
        NOW,
      ),
    ).toBeNull();
  });
});

describe("keepaliveOverdueChip 退化判据（expiresAt 缺失）", () => {
  it("falls back to the idle criterion with the same text as before", () => {
    expect(keepaliveOverdueChip(account(), config(), NOW)).toEqual({
      label: "已 150 小时未续期",
      hint: KEEPALIVE_OVERDUE_HINT,
      level: "warning",
      criterion: "idle",
    });
  });

  it("clears the fallback warning when the account was just renewed", () => {
    expect(
      keepaliveOverdueChip(account({ refreshedAt: NOW - HOUR }), config(), NOW),
    ).toBeNull();
  });

  it("uses at least a six-hour idle threshold (legacy floor)", () => {
    expect(
      keepaliveOverdueChip(
        account({ refreshedAt: NOW - 5 * HOUR }),
        config({ keepalive_max_idle_hours: 1 }),
        NOW,
      ),
    ).toBeNull();
    expect(
      keepaliveOverdueChip(
        account({ refreshedAt: NOW - 6 * HOUR }),
        config({ keepalive_max_idle_hours: 1 }),
        NOW,
      )?.label,
    ).toBe("已 6 小时未续期");
  });

  it("flags missing renewal timestamps as unknown without producing NaN", () => {
    const chip = keepaliveOverdueChip(
      account({ refreshedAt: null, createdAt: null }),
      config(),
      NOW,
    );
    expect(chip).toEqual({
      label: "续期时间未知",
      hint: KEEPALIVE_OVERDUE_HINT,
      level: "warning",
      criterion: "idle",
    });
    expect(chip?.label).not.toContain("NaN");
  });

  it("never derives idle hours from createdAt (R14 线上：信封账号显示 408 小时)", () => {
    // 现场：信封凭据 → expiresAt 为空；kept_plaintext 不推进 refreshedAt → 为 null；
    // createdAt 是 17 天前。旧实现兜底 createdAt，于是显示「已 408 小时未续期」，
    // 而那只是账号年龄。现在必须只说「续期时间未知」，不得编造小时数。
    const chip = keepaliveOverdueChip(
      account({ refreshedAt: null, createdAt: NOW - 17 * DAY }),
      config(),
      NOW,
    );
    expect(chip).toMatchObject({ label: "续期时间未知", level: "warning" });
    expect(chip?.label).not.toMatch(/408|小时未续期/);
  });

  it("says when the account was last checked instead of a bare unknown", () => {
    // 现场（2026-12-06）：信封账号没有 expiresAt，refreshedAt 永远为空，但后台每 15 分钟
    // 都会检查它一次。旧文案只说「续期时间未知」，用户看不出后台还在不在管这个号。
    const chip = keepaliveOverdueChip(
      account({ refreshedAt: null, lastCheckedAt: NOW - 3 * HOUR }),
      config(),
      NOW,
    );
    expect(chip).toEqual({
      label: "最近检查：3 小时前",
      hint: KEEPALIVE_LAST_CHECKED_HINT,
      level: "warning",
      criterion: "idle",
    });
  });

  it("formats the last-check age in minutes, hours and days", () => {
    const label = (offsetMs: number) =>
      keepaliveOverdueChip(
        account({ refreshedAt: null, lastCheckedAt: NOW - offsetMs }),
        config(),
        NOW,
      )?.label;
    expect(label(30_000)).toBe("最近检查：刚刚");
    expect(label(5 * 60_000)).toBe("最近检查：5 分钟前");
    expect(label(47 * HOUR)).toBe("最近检查：47 小时前");
    expect(label(50 * HOUR)).toBe("最近检查：2 天前");
    // 时间戳在未来（时钟回拨）：压成「刚刚」，不出现负数。
    expect(label(-2 * HOUR)).toBe("最近检查：刚刚");
  });

  it("prefers the renewal timestamp over the check timestamp", () => {
    // refreshedAt 可用时它才是「闲置多久」的正解，不能被检查时间顶替。
    const chip = keepaliveOverdueChip(
      account({ refreshedAt: NOW - 6 * HOUR, lastCheckedAt: NOW - HOUR }),
      config({ keepalive_max_idle_hours: 1 }),
      NOW,
    );
    expect(chip?.label).toBe("已 6 小时未续期");
  });

  it("does not fall back when only-when-due is on", () => {
    // 开启「仅在临期时续期」后闲置维度不参与续期：拿它提醒只会变成噪音
    // （与 core 的 `overdue_row` 同一分支）。
    expect(
      keepaliveOverdueChip(account(), config({ keepalive_only_when_due: true }), NOW),
    ).toBeNull();
    // 到期路径不受这个开关影响。
    expect(
      keepaliveOverdueChip(
        account({ expiresAt: NOW + 2 * DAY, refreshedAt: NOW - 63 * HOUR }),
        config({ keepalive_only_when_due: true }),
        NOW,
      )?.level,
    ).toBe("danger");
  });

  it("stays silent without a usable clock", () => {
    expect(keepaliveOverdueChip(account({ expiresAt: NOW + 2 * DAY }), config(), NaN)).toBeNull();
  });
});

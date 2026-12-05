import { afterEach, beforeEach, describe, expect, it } from "vitest";

import {
  DEFAULT_CREDIT_BAR_PALETTE,
  DEFAULT_URGENT_WINDOW_DAYS,
  CreditBarPalettePreference,
  URGENT_WINDOW_MS,
  URGENT_WINDOW_OPTIONS,
  creditBarTone,
  creditBarTones,
  getCreditBarPalette,
  getUrgentWindowDays,
  isUrgentExpiry,
  setCreditBarPalette,
  setUrgentWindowDays,
  urgentWindowMs,
} from "@/lib/credit-bar-palette";
import type { CreditResource } from "@/lib/types";

describe("积分条配色偏好", () => {
  const store = new Map<string, string>();
  const originalLocalStorage = globalThis.localStorage;
  const originalWindow = globalThis.window;

  const fakeLocalStorage = {
    getItem: (key: string) => store.get(key) ?? null,
    setItem: (key: string, val: string) => {
      store.set(key, String(val));
    },
    removeItem: (key: string) => {
      store.delete(key);
    },
    clear: () => store.clear(),
    get length() {
      return store.size;
    },
    key: (index: number) => Array.from(store.keys())[index] ?? null,
  };

  beforeEach(() => {
    store.clear();
    Object.defineProperty(globalThis, "localStorage", { value: fakeLocalStorage, writable: true, configurable: true });
    Object.defineProperty(globalThis, "window", { value: new EventTarget(), writable: true, configurable: true });
  });

  afterEach(() => {
    store.clear();
    Object.defineProperty(globalThis, "localStorage", { value: originalLocalStorage, writable: true, configurable: true });
    Object.defineProperty(globalThis, "window", { value: originalWindow, writable: true, configurable: true });
  });

  it("缺省时默认是 theme（不改动 0.5.0 的既有观感）", () => {
    expect(DEFAULT_CREDIT_BAR_PALETTE).toBe("theme");
    expect(CreditBarPalettePreference.fallback).toBe("theme");
    expect(getCreditBarPalette()).toBe("theme");
  });

  it("非法值、大小写变体与空字符串一律回退 theme", () => {
    for (const raw of ["rainbow", "", "THEME", "Traffic", " theme", "theme ", "null", "{}"]) {
      store.set(CreditBarPalettePreference.key, raw);
      expect(getCreditBarPalette()).toBe("theme");
    }
  });

  it("写入 traffic 后能原样读回，再写回 theme 同样生效", () => {
    setCreditBarPalette("traffic");
    expect(store.get(CreditBarPalettePreference.key)).toBe("traffic");
    expect(getCreditBarPalette()).toBe("traffic");
    setCreditBarPalette("theme");
    expect(getCreditBarPalette()).toBe("theme");
  });

  it("key 使用 workbuddy-shift. 前缀，eventName 使用 workbuddy-shift: 前缀", () => {
    expect(CreditBarPalettePreference.key).toBe("workbuddy-shift.credit.palette");
    expect(CreditBarPalettePreference.eventName).toBe("workbuddy-shift:credit-palette-changed");
  });

  it("theme 的正常色是主题蓝，traffic 的正常色是数据系列绿；两套的临期橙与过期红相同", () => {
    expect(creditBarTones("theme").normal).toBe("bg-[var(--data-series-blue)]");
    expect(creditBarTones("traffic").normal).toBe("bg-[var(--data-series-green)]/75");
    // 两种正常态都必须是 token，不允许出现调色板色阶类（否则深色/换主题要逐处改组件）。
    for (const tone of [creditBarTones("theme").normal, creditBarTones("traffic").normal]) {
      expect(tone).toContain("var(--data-series-");
    }
    expect(creditBarTones("theme").expiringSoon).toBe("bg-orange-500/80");
    expect(creditBarTones("traffic").expiringSoon).toBe(creditBarTones("theme").expiringSoon);
    expect(creditBarTones("theme").expired).toBe("bg-red-600/60 dark:bg-red-400/60");
    expect(creditBarTones("traffic").expired).toBe(creditBarTones("theme").expired);
  });

  it("三态类名都是字面量（不含模板拼接痕迹，Tailwind 才能扫描到）", () => {
    for (const palette of ["theme", "traffic"] as const) {
      const tones = creditBarTones(palette);
      for (const tone of [tones.normal, tones.expiringSoon, tones.expired]) {
        expect(tone.startsWith("bg-")).toBe(true);
        expect(tone).not.toContain("${");
      }
    }
  });
});

const NOW = new Date(2026, 11, 1, 12, 0, 0).getTime();
const HOUR = 60 * 60 * 1000;

function resource(expireAt: number | null, expiringSoon = false): CreditResource {
  return {
    packageCode: "pkg",
    packageName: "包",
    total: 100,
    remaining: 100,
    used: 0,
    status: 0,
    startAt: NOW - 24 * HOUR,
    expireAt,
    expired: false,
    expiringSoon,
  };
}

/**
 * 三档条色的唯一实现：积分明细页与账号卡片共用。
 *
 * 账号卡片此前只认后端的 `expired` / `expiringSoon`，于是「24 小时内到期」永远
 * 不会变红——这正是用户 2026-12-01 反馈「账号卡片颜色和积分统计不一致」的原因。
 */
describe("积分条三档配色", () => {
  it("24 小时内到期 → 红，哪怕后端没标 expiringSoon", () => {
    const tones = creditBarTones("traffic");
    expect(creditBarTone(resource(NOW + 1 * HOUR), tones, NOW)).toBe(tones.expired);
    expect(creditBarTone(resource(NOW + 23 * HOUR), tones, NOW)).toBe(tones.expired);
  });

  it("恰好 24 小时算紧急，超过 1 秒就不算", () => {
    const tones = creditBarTones("traffic");
    expect(URGENT_WINDOW_MS).toBe(24 * HOUR);
    expect(creditBarTone(resource(NOW + 24 * HOUR), tones, NOW)).toBe(tones.expired);
    // 超出 1 秒即退出红色档；没有后端 expiringSoon 标记时落回正常色。
    expect(creditBarTone(resource(NOW + 24 * HOUR + 1000), tones, NOW)).toBe(tones.normal);
    expect(creditBarTone(resource(NOW + 24 * HOUR + 1000, true), tones, NOW)).toBe(tones.expiringSoon);
  });

  it("7 天内到期（后端 expiringSoon）→ 橙", () => {
    const tones = creditBarTones("traffic");
    expect(creditBarTone(resource(NOW + 3 * 24 * HOUR, true), tones, NOW)).toBe(tones.expiringSoon);
  });

  it("其余（含长期包）→ 正常色：跟着设置变，未使用的包不再是灰色", () => {
    for (const palette of ["theme", "traffic"] as const) {
      const tones = creditBarTones(palette);
      expect(creditBarTone(resource(NOW + 10 * 24 * HOUR), tones, NOW)).toBe(tones.normal);
      expect(creditBarTone(resource(null), tones, NOW)).toBe(tones.normal);
      expect(creditBarTone(resource(Number.NaN), tones, NOW)).toBe(tones.normal);
    }
  });

  it("长期包与非法到期时间永远不算紧急", () => {
    expect(isUrgentExpiry(resource(null), NOW)).toBe(false);
    expect(isUrgentExpiry(resource(Number.NaN), NOW)).toBe(false);
  });
});

/**
 * 紧急窗口偏好（Q21）：1 / 3 / 7 天，默认 1 天（= 改造前写死的 24 小时）。
 *
 * 三条断言各守一件事：默认窗口与改造前一致（老用户行为不变）、档位真的改变判定边界、
 * 非法值回默认（否则手改坏了会让所有包都变红或永远不红）。
 */
describe("紧急窗口偏好", () => {
  const store = new Map<string, string>();
  const originalLocalStorage = globalThis.localStorage;
  const originalWindow = globalThis.window;
  const STORAGE_KEY = "workbuddy-shift.credit.urgent-window-days";

  const fakeLocalStorage = {
    getItem: (key: string) => store.get(key) ?? null,
    setItem: (key: string, val: string) => {
      store.set(key, String(val));
    },
    removeItem: (key: string) => {
      store.delete(key);
    },
    clear: () => store.clear(),
    get length() {
      return store.size;
    },
    key: (index: number) => Array.from(store.keys())[index] ?? null,
  };

  beforeEach(() => {
    store.clear();
    Object.defineProperty(globalThis, "localStorage", { value: fakeLocalStorage, writable: true, configurable: true });
    Object.defineProperty(globalThis, "window", { value: new EventTarget(), writable: true, configurable: true });
  });

  afterEach(() => {
    store.clear();
    Object.defineProperty(globalThis, "localStorage", { value: originalLocalStorage, writable: true, configurable: true });
    Object.defineProperty(globalThis, "window", { value: originalWindow, writable: true, configurable: true });
  });

  it("默认 1 天：与改造前写死的 24 小时完全等价", () => {
    expect(DEFAULT_URGENT_WINDOW_DAYS).toBe(1);
    expect(URGENT_WINDOW_OPTIONS).toEqual([1, 3, 7]);
    expect(getUrgentWindowDays()).toBe(1);
    expect(urgentWindowMs()).toBe(URGENT_WINDOW_MS);
    expect(urgentWindowMs()).toBe(24 * HOUR);
  });

  it("选 3 天后 3 天内到期变红，以前不红的 2 天档现在红了", () => {
    const tones = creditBarTones("traffic");
    expect(isUrgentExpiry(resource(NOW + 2 * 24 * HOUR), NOW)).toBe(false);
    setUrgentWindowDays(3);
    expect(getUrgentWindowDays()).toBe(3);
    expect(isUrgentExpiry(resource(NOW + 2 * 24 * HOUR), NOW)).toBe(true);
    expect(creditBarTone(resource(NOW + 2 * 24 * HOUR), tones, NOW)).toBe(tones.expired);
    // 边界：恰好 3 天算紧急，多 1 秒就不算（与改造前「恰好满窗口算紧急」一致）。
    expect(isUrgentExpiry(resource(NOW + 3 * 24 * HOUR), NOW)).toBe(true);
    expect(isUrgentExpiry(resource(NOW + 3 * 24 * HOUR + 1000), NOW)).toBe(false);
  });

  it("选 7 天后 7 天内到期变红；非法值回默认 1 天", () => {
    setUrgentWindowDays(7);
    expect(isUrgentExpiry(resource(NOW + 6 * 24 * HOUR), NOW)).toBe(true);
    for (const invalid of ["0", "2", "30", "7d", "", "ALL"]) {
      store.set(STORAGE_KEY, invalid);
      expect(getUrgentWindowDays()).toBe(1);
    }
  });

  it("显式传入 windowMs 时不受偏好影响（纯函数调用方可控）", () => {
    setUrgentWindowDays(7);
    expect(isUrgentExpiry(resource(NOW + 2 * 24 * HOUR), NOW, 24 * HOUR)).toBe(false);
    expect(creditBarTone(resource(NOW + 2 * 24 * HOUR), creditBarTones("theme"), NOW, 24 * HOUR)).toBe(
      creditBarTones("theme").normal,
    );
  });
});


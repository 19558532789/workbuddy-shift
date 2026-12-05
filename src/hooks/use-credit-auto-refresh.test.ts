import { afterEach, beforeEach, describe, expect, it } from "vitest";

import { CREDIT_RETRY_DELAYS_MS } from "@/lib/api/credit-failure";
import {
  CREDIT_REFRESH_INTERVAL_MS,
  CREDIT_REFRESH_INTERVAL_OPTIONS,
  CREDIT_RETRY_TICK_MS,
  DEFAULT_CREDIT_REFRESH_INTERVAL,
  creditRefreshIntervalMs,
  getCreditRefreshInterval,
  resolveCreditRefreshAction,
  setCreditRefreshInterval,
} from "./use-credit-auto-refresh";
import { WORKBUDDY_STATUS_REFRESH_INTERVAL_MS } from "./use-workbuddy-status-refresh";

describe("可见性轮询的间隔与刷新计划", () => {
  it("积分刷新间隔的**默认**值保持 30 分钟", () => {
    expect(CREDIT_REFRESH_INTERVAL_MS).toBe(30 * 60 * 1000);
    expect(DEFAULT_CREDIT_REFRESH_INTERVAL).toBe(30);
    expect(CREDIT_REFRESH_INTERVAL_OPTIONS).toEqual([10, 30, 60, "off"]);
  });

  it("失败退避的检查周期必须短于第一档退避（否则「1 分钟内自动恢复」做不到）", () => {
    expect(CREDIT_RETRY_TICK_MS).toBeLessThan(CREDIT_RETRY_DELAYS_MS[0]);
    expect(CREDIT_RETRY_TICK_MS).toBeGreaterThan(0);
  });

  it("WorkBuddy 状态刷新间隔保持 60 秒", () => {
    expect(WORKBUDDY_STATUS_REFRESH_INTERVAL_MS).toBe(60 * 1000);
  });

  it("从未刷新过时进入可见只补拉缺失积分", () => {
    expect(resolveCreditRefreshAction(0, 1_700_000_000_000)).toBe("ensure");
  });

  it("距上次刷新不足一个间隔时切回页面不重复请求", () => {
    const now = 1_700_000_000_000;
    expect(resolveCreditRefreshAction(now - CREDIT_REFRESH_INTERVAL_MS + 1, now)).toBe("none");
  });

  it("距上次刷新满一个间隔时静默刷新", () => {
    const now = 1_700_000_000_000;
    expect(resolveCreditRefreshAction(now - CREDIT_REFRESH_INTERVAL_MS, now)).toBe("refresh");
    expect(resolveCreditRefreshAction(now - CREDIT_REFRESH_INTERVAL_MS * 2, now)).toBe("refresh");
  });

  /**
   * 「关闭」的语义边界：`Number.POSITIVE_INFINITY` 表示不自动刷新——只有从未拉取过
   * （`lastRefreshAt === 0`）才会 ensure 一次，界面上不会永远空白，但也不会再自动发请求。
   */
  it("关闭自动刷新后，只有首屏补拉，不再按间隔刷新", () => {
    const now = 1_700_000_000_000;
    expect(resolveCreditRefreshAction(0, now, Number.POSITIVE_INFINITY)).toBe("ensure");
    expect(resolveCreditRefreshAction(now - 24 * 60 * 60 * 1000, now, Number.POSITIVE_INFINITY)).toBe("none");
  });
});

/**
 * 积分刷新间隔偏好（Q21）：10 / 30 / 60 分钟 / 关闭。
 *
 * 运行环境是 node（见 `vitest.config.ts`），没有 jsdom；按 `persisted-preference.test.ts`
 * 的既有做法注入假 `localStorage` 与 `window`。
 */
describe("积分刷新间隔偏好（getCreditRefreshInterval / setCreditRefreshInterval）", () => {
  const store = new Map<string, string>();
  const originalLocalStorage = globalThis.localStorage;
  const originalWindow = globalThis.window;
  const STORAGE_KEY = "workbuddy-shift.credit.refresh-interval";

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

  it("缺省时是 30 分钟（与改造前一致）", () => {
    expect(getCreditRefreshInterval()).toBe(30);
    expect(creditRefreshIntervalMs()).toBe(30 * 60 * 1000);
  });

  it("四个档位都能读回，并映射成正确的毫秒（关闭 = 0）", () => {
    for (const option of CREDIT_REFRESH_INTERVAL_OPTIONS) {
      store.set(STORAGE_KEY, String(option));
      expect(getCreditRefreshInterval()).toBe(option);
      expect(creditRefreshIntervalMs(option)).toBe(option === "off" ? 0 : option * 60 * 1000);
    }
  });

  it("非法值回退 30 分钟（不让手改坏的值变成一个几乎不停的定时器）", () => {
    for (const invalid of ["5", "OFF", "off ", "30m", "", "{}", "null", "1"]) {
      store.set(STORAGE_KEY, invalid);
      expect(getCreditRefreshInterval()).toBe(30);
    }
  });

  it("setCreditRefreshInterval 落盘原文，关闭档位读回 off", () => {
    setCreditRefreshInterval("off");
    expect(store.get(STORAGE_KEY)).toBe("off");
    expect(getCreditRefreshInterval()).toBe("off");
    setCreditRefreshInterval(10);
    expect(store.get(STORAGE_KEY)).toBe("10");
    expect(getCreditRefreshInterval()).toBe(10);
  });
});


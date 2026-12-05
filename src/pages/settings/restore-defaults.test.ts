import { afterEach, beforeEach, describe, expect, it } from "vitest";

import {
  RESET_ALL_BACKEND_CONFIGS,
  RESET_ALL_FRONTEND_PREFERENCES,
  RESET_ALL_UNTOUCHED,
  RESTORE_UNTOUCHED_SUMMARY,
  resetFrontendPreferences,
  stripDefaults,
} from "./restore-defaults";
import { SETTINGS_SECTIONS } from "./sections";

/**
 * Q22 全局恢复的「9 项前端偏好」是不是真的被逐项写回默认值。
 *
 * 这一组用例存在的唯一理由：`RESET_ALL_FRONTEND_PREFERENCES` 是给用户看的清单，
 * 真正写入的是 `resetFrontendPreferences()`。两处各写一份必然漂移，而漂移的症状是
 * 「恢复了，但主题 / 每页条数还是旧的」——用户会以为恢复功能坏了。
 * 所以这里按 localStorage 的实际键逐项断言，键名同时是跨版本契约。
 *
 * 运行环境是 node（`vitest.config.ts`），没有 jsdom：按 `persisted-preference.test.ts`
 * 的既有做法注入假 `localStorage` 与 `window`。
 */
describe("全局恢复的前端偏好", () => {
  const store = new Map<string, string>();
  const originalLocalStorage = globalThis.localStorage;
  const originalWindow = globalThis.window;
  const originalDocument = globalThis.document;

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

  /**
   * 假的 `window`：事件订阅照旧（`persisted-preference` 靠它广播），另外补上
   * `matchMedia` —— `setThemePreference` 会顺带 `applyTheme`，node 环境里没有这个 API。
   * 系统主题判定与本次断言无关，固定返回「浅色」即可。
   */
  function fakeWindow(): EventTarget & { matchMedia: (query: string) => unknown } {
    const win = new EventTarget() as EventTarget & { matchMedia: (query: string) => unknown };
    win.matchMedia = () => ({ matches: false, addEventListener: () => {}, removeEventListener: () => {} });
    return win;
  }

  /** 假的 `document`：`applyTheme` 会切 `documentElement` 的 `dark` 类。 */
  const fakeDocument = { documentElement: { classList: { toggle: () => {} } } };

  beforeEach(() => {
    store.clear();
    Object.defineProperty(globalThis, "localStorage", { value: fakeLocalStorage, writable: true, configurable: true });
    Object.defineProperty(globalThis, "window", { value: fakeWindow(), writable: true, configurable: true });
    Object.defineProperty(globalThis, "document", { value: fakeDocument, writable: true, configurable: true });
  });

  afterEach(() => {
    store.clear();
    Object.defineProperty(globalThis, "localStorage", { value: originalLocalStorage, writable: true, configurable: true });
    Object.defineProperty(globalThis, "window", { value: originalWindow, writable: true, configurable: true });
    Object.defineProperty(globalThis, "document", { value: originalDocument, writable: true, configurable: true });
  });

  it("清单是四份后端配置 + 9 项前端偏好，且不含页面筛选类偏好", () => {
    expect(RESET_ALL_BACKEND_CONFIGS).toEqual(["自动签到", "派猫猫旅行", "自动轮换", "限额监听"]);
    expect(RESET_ALL_FRONTEND_PREFERENCES).toHaveLength(9);
    expect(RESET_ALL_FRONTEND_PREFERENCES).toEqual([
      "主题",
      "紧凑模式",
      "排序",
      "积分条配色",
      "积分刷新间隔",
      "批量刷新并发数",
      "批量刷新抖动区间",
      "会话每页",
      "紧急窗口",
    ]);
    // 明确不含的项里必须写清「页面筛选类偏好」，否则用户会以为搜索词也被重置。
    expect(RESET_ALL_UNTOUCHED).toContain("账号库与凭据");
    expect(RESET_ALL_UNTOUCHED.some((item) => item.includes("页面筛选"))).toBe(true);
    // 卡片级恢复的「不会改动」摘要必须提到账号库：这是用户唯一的顾虑。
    expect(RESTORE_UNTOUCHED_SUMMARY).toContain("账号库");
  });

  it("先把 9 项偏好都改成非默认值，再 reset 后逐一回到默认（不刷新页面）", () => {
    // ① 先写一份「用户改过」的现场（含 Q20 的 1 并发 + 0 抖动这对排障档）。
    store.set("workbuddy-shift.theme", "dark");
    store.set("workbuddy-shift.compact", "0");
    store.set("workbuddy-shift.storage.sort", "bytes:asc");
    store.set("workbuddy-shift.credit.palette", "traffic");
    store.set("workbuddy-shift.credit.refresh-interval", "off");
    store.set("workbuddy-shift.credit.batch-concurrency", "1");
    store.set("workbuddy-shift.credit.batch-jitter", "0-0");
    store.set("workbuddy-shift.sessions.page-size", "all");
    store.set("workbuddy-shift.credit.urgent-window-days", "7");

    resetFrontendPreferences();

    // ② 逐项回默认：主题 system / 紧凑开启 / 最近更新降序 / 主题蓝 / 30 分钟 /
    //    3 并发 / 200–600 ms 抖动 / 每页 8 / 1 天。
    expect(store.get("workbuddy-shift.theme")).toBe("system");
    expect(store.get("workbuddy-shift.compact")).toBe("1");
    expect(store.get("workbuddy-shift.storage.sort")).toBe("updatedAt:desc");
    expect(store.get("workbuddy-shift.credit.palette")).toBe("theme");
    expect(store.get("workbuddy-shift.credit.refresh-interval")).toBe("30");
    expect(store.get("workbuddy-shift.credit.batch-concurrency")).toBe("3");
    expect(store.get("workbuddy-shift.credit.batch-jitter")).toBe("200-600");
    expect(store.get("workbuddy-shift.sessions.page-size")).toBe("8");
    expect(store.get("workbuddy-shift.credit.urgent-window-days")).toBe("1");
  });

  it("reset 会广播同页事件（其它页面不刷新即可看到新值）", () => {
    const events: string[] = [];
    const record = (event: Event) => events.push(event.type);
    globalThis.window.addEventListener("workbuddy-shift:theme-changed", record);
    globalThis.window.addEventListener("workbuddy-shift:credit-refresh-interval-changed", record);
    globalThis.window.addEventListener("workbuddy-shift:credit-urgent-window-changed", record);
    globalThis.window.addEventListener("workbuddy-shift:credit-batch-concurrency-changed", record);
    globalThis.window.addEventListener("workbuddy-shift:credit-batch-jitter-changed", record);
    try {
      resetFrontendPreferences();
      expect(events).toContain("workbuddy-shift:theme-changed");
      expect(events).toContain("workbuddy-shift:credit-refresh-interval-changed");
      expect(events).toContain("workbuddy-shift:credit-urgent-window-changed");
      // Q20 的两项同样要广播：外观卡那两个下拉在不刷新页面时要立刻显示默认值。
      expect(events).toContain("workbuddy-shift:credit-batch-concurrency-changed");
      expect(events).toContain("workbuddy-shift:credit-batch-jitter-changed");
    } finally {
      globalThis.window.removeEventListener("workbuddy-shift:theme-changed", record);
      globalThis.window.removeEventListener("workbuddy-shift:credit-refresh-interval-changed", record);
      globalThis.window.removeEventListener("workbuddy-shift:credit-urgent-window-changed", record);
      globalThis.window.removeEventListener("workbuddy-shift:credit-batch-concurrency-changed", record);
      globalThis.window.removeEventListener("workbuddy-shift:credit-batch-jitter-changed", record);
    }
  });
});

/** `stripDefaults` 是「恢复默认」的回填口径：`defaults` 不能被当成配置本体写回去。 */
describe("stripDefaults", () => {
  it("只去掉 defaults 本身，其余字段原样保留", () => {
    const config = { enabled: true, keepalive_days: 7, defaults: { enabled: false, keepalive_days: 7 } };
    const stripped = stripDefaults(config);
    expect(stripped).toEqual({ enabled: true, keepalive_days: 7 });
    expect("defaults" in stripped).toBe(false);
  });
});

/**
 * R14 T24：五项偏好迁到「请求节奏」节之后，Q22 全局恢复必须仍然覆盖它们。
 *
 * 「迁移」最容易漏的不是渲染，而是恢复清单：偏好从外观卡里搬走了，清单若没跟着对，
 * 用户点「恢复所有设置」后这五项仍是旧值，而界面（新卡）看起来一切正常。
 * 这里直接拿注册表的行标题比对清单——两处都是用户可见文字，漂移会立刻失败。
 */
describe("请求节奏与全局恢复清单", () => {
  it("请求节奏卡的五项都在「9 项前端偏好」清单里", () => {
    const section = SETTINGS_SECTIONS.find((entry) => entry.id === "settings-request-rhythm");
    expect(section?.rows).toHaveLength(5);
    for (const row of section?.rows ?? []) {
      expect(RESET_ALL_FRONTEND_PREFERENCES, `「${row}」不在全局恢复清单里`).toContain(row);
    }
  });
});

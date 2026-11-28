import { afterEach, beforeEach, describe, expect, it } from "vitest";

import {
  isToolEnabled,
  isToolExplicitlyDisabled,
  setToolEnabled,
  toolViewVisible,
} from "./supported-tools";

/**
 * 数据视图（关联会话 / Token 统计 / 积分统计）的过滤口径（P-03b）。
 *
 * 核心区别：`isToolEnabled` 回答「入口要不要出现」（走默认值 + 迁移回退），
 * `isToolExplicitlyDisabled` 回答「用户是不是亲手把它关了」（只读原始存储）。
 * 混用会把默认关闭的 JetBrains 的历史数据一起删掉。
 *
 * 运行环境是 `node`（见 `vitest.config.ts`），没有 jsdom；按本仓既有做法注入假
 * `localStorage` 与 `window`。
 */
describe("isToolExplicitlyDisabled（数据视图口径）", () => {
  const store = new Map<string, string>();
  const originalLocalStorage = globalThis.localStorage;
  const originalWindow = globalThis.window;
  const KEY_CN = "workbuddy-shift.tools.workbuddy";
  const KEY_AI = "workbuddy-shift.tools.workbuddyAi";
  const KEY_JB = "workbuddy-shift.tools.jetbrains";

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

  it("键缺失不算关闭：默认关闭的 JetBrains 也只是入口不出现", () => {
    expect(store.size).toBe(0);
    expect(isToolExplicitlyDisabled("jetbrains")).toBe(false);
    expect(isToolExplicitlyDisabled("workbuddy")).toBe(false);
    // 同一时刻的入口判定仍是「默认关闭」——两条判定刻意分开。
    expect(isToolEnabled("jetbrains")).toBe(false);
    expect(isToolEnabled("workbuddy")).toBe(true);
  });

  it('只有 "0" 才算显式关闭', () => {
    store.set(KEY_JB, "0");
    expect(isToolExplicitlyDisabled("jetbrains")).toBe(true);
    store.set(KEY_JB, "1");
    expect(isToolExplicitlyDisabled("jetbrains")).toBe(false);
    // 没写过的键不会被别的工具状态带偏。
    expect(isToolExplicitlyDisabled("workbuddy")).toBe(false);
  });

  it("损坏值（空串 / true / 大小写 / 带空格）都不算关闭", () => {
    for (const raw of ["", "true", "FALSE", "null", "0 ", " 0"]) {
      store.set(KEY_JB, raw);
      expect(isToolExplicitlyDisabled("jetbrains")).toBe(false);
    }
  });

  it("存储不可用（隐私模式）时视为未关闭，不抛出", () => {
    Object.defineProperty(globalThis, "localStorage", {
      value: {
        getItem: () => {
          throw new Error("SecurityError: Access is denied");
        },
      },
      writable: true,
      configurable: true,
    });
    expect(() => isToolExplicitlyDisabled("workbuddy")).not.toThrow();
    expect(isToolExplicitlyDisabled("workbuddy")).toBe(false);
  });

  it("国际版键缺失时不继承旧 workbuddy 的关闭状态（视图口径只看对国际版的显式操作）", () => {
    // 入口口径要回退（避免升级后国际版入口复活），数据视图口径不回退：
    // 旧版只有一个 WorkBuddy 开关，用户从没对「国际版」这个工具做过显式操作。
    store.set(KEY_CN, "0");
    expect(isToolEnabled("workbuddyAi")).toBe(false);
    expect(isToolExplicitlyDisabled("workbuddyAi")).toBe(false);
    expect(isToolExplicitlyDisabled("workbuddy")).toBe(true);
  });

  it('setToolEnabled(false) 落盘 "0"，随即被判定为显式关闭；再打开即恢复', () => {
    setToolEnabled("workbuddyAi", false);
    expect(store.get(KEY_AI)).toBe("0");
    expect(isToolExplicitlyDisabled("workbuddyAi")).toBe(true);
    setToolEnabled("workbuddyAi", true);
    expect(store.get(KEY_AI)).toBe("1");
    expect(isToolExplicitlyDisabled("workbuddyAi")).toBe(false);
  });

  it("toolViewVisible：只有 true 才隐藏，快照缺失 / 其它值都保留", () => {
    expect(toolViewVisible(undefined, "jetbrains")).toBe(true);
    expect(toolViewVisible({}, "jetbrains")).toBe(true);
    expect(toolViewVisible({ jetbrains: false }, "jetbrains")).toBe(true);
    expect(toolViewVisible({ jetbrains: true }, "jetbrains")).toBe(false);
  });
});

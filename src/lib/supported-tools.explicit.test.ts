import { afterEach, beforeEach, describe, expect, it } from "vitest";

import {
  isToolEnabled,
  isToolExplicitlyDisabled,
  resolveToolState,
  setToolEnabled,
  toolViewVisible,
  type ToolState,
} from "./supported-tools";

/**
 * 数据视图（关联会话 / Token 统计 / 积分统计）的过滤口径（R7-03）。
 *
 * 入口判定 `isToolEnabled` 与视图判定 `isToolExplicitlyDisabled` 同出
 * `resolveToolState`：一个工具的解析结果同时给出 `enabled` 与 `explicitDisabled`，
 * 不再存在「入口隐藏、视图可见」的分叉。混用默认关闭的 JetBrains 历史数据仍要保留。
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

  it("旧 `workbuddy=0` 且国际版键缺失 → 国际版继承关闭，入口与视图都隐藏", () => {
    // 拆分前那个开关控制的是整个 WorkBuddy 工具：旧用户的 `0` 是对工具的显式关闭，
    // 国际版入口与数据视图同解释，不再出现「国内版没了、国际版还在」的半隐状态。
    store.set(KEY_CN, "0");
    expect(isToolEnabled("workbuddy")).toBe(false);
    expect(isToolExplicitlyDisabled("workbuddy")).toBe(true);
    expect(isToolEnabled("workbuddyAi")).toBe(false);
    expect(isToolExplicitlyDisabled("workbuddyAi")).toBe(true);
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

/**
 * `{CN, AI} × {缺失, "1", "0", 损坏}` 口径矩阵。
 *
 * 核心不变式：对任意工具，`enabled` 与 `explicitDisabled` 不得给出矛盾结论——
 * 入口隐藏 ⇔ 视图隐藏。
 */
describe("resolveToolState 口径矩阵", () => {
  const store = new Map<string, string>();
  const originalLocalStorage = globalThis.localStorage;
  const originalWindow = globalThis.window;
  const KEY_CN = "workbuddy-shift.tools.workbuddy";
  const KEY_AI = "workbuddy-shift.tools.workbuddyAi";
  const CORRUPT = "true";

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

  /** 同一时刻入口判定与视图判定必须一致：开 ⇔ 未显式关闭。 */
  const assertEntryViewAligned = (id: "workbuddy" | "workbuddyAi") => {
    const state = resolveToolState(id);
    expect(state.enabled).toBe(!state.explicitDisabled);
    expect(isToolEnabled(id)).toBe(state.enabled);
    expect(isToolExplicitlyDisabled(id)).toBe(state.explicitDisabled);
  };

  const sameRawCases: Array<{ name: string; raw: string | null; expected: ToolState }> = [
    { name: "缺失", raw: null, expected: { enabled: true, explicitDisabled: false } },
    { name: '"1"', raw: "1", expected: { enabled: true, explicitDisabled: false } },
    { name: '"0"', raw: "0", expected: { enabled: false, explicitDisabled: true } },
    { name: "损坏", raw: CORRUPT, expected: { enabled: true, explicitDisabled: false } },
  ];

  for (const { name, raw, expected } of sameRawCases) {
    it(`两档同为「${name}」→ 解析结果与默认兜底一致，入口/视图对齐`, () => {
      if (raw !== null) {
        store.set(KEY_CN, raw);
        store.set(KEY_AI, raw);
      }
      expect(resolveToolState("workbuddy")).toEqual(expected);
      expect(resolveToolState("workbuddyAi")).toEqual(expected);
      assertEntryViewAligned("workbuddy");
      assertEntryViewAligned("workbuddyAi");
    });
  }

  it('AI 键 "1" + CN 键 "0" → AI 入口与视图都可见（显式覆盖旧值）', () => {
    store.set(KEY_CN, "0");
    store.set(KEY_AI, "1");
    expect(resolveToolState("workbuddy")).toEqual({ enabled: false, explicitDisabled: true });
    expect(resolveToolState("workbuddyAi")).toEqual({ enabled: true, explicitDisabled: false });
    assertEntryViewAligned("workbuddy");
    assertEntryViewAligned("workbuddyAi");
  });

  it("AI 键缺失 + CN 键 0 → AI 继承关闭", () => {
    store.set(KEY_CN, "0");
    expect(resolveToolState("workbuddyAi")).toEqual({ enabled: false, explicitDisabled: true });
    expect(isToolExplicitlyDisabled("workbuddyAi")).toBe(true);
  });

  it("AI 键损坏 + CN 键 0 → AI 同样继承关闭", () => {
    store.set(KEY_CN, "0");
    store.set(KEY_AI, CORRUPT);
    expect(resolveToolState("workbuddyAi")).toEqual({ enabled: false, explicitDisabled: true });
    expect(isToolExplicitlyDisabled("workbuddyAi")).toBe(true);
  });

  it('AI 键 "0" + CN 键 "1" → AI 关闭，国内版仍开启', () => {
    store.set(KEY_CN, "1");
    store.set(KEY_AI, "0");
    expect(resolveToolState("workbuddy")).toEqual({ enabled: true, explicitDisabled: false });
    expect(resolveToolState("workbuddyAi")).toEqual({ enabled: false, explicitDisabled: true });
    assertEntryViewAligned("workbuddy");
    assertEntryViewAligned("workbuddyAi");
  });
});

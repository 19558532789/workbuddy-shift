import { afterEach, beforeEach, describe, expect, it } from "vitest";

import {
  SUPPORTED_TOOLS,
  isToolEnabled,
  setToolEnabled,
  toolEntryEnabled,
  workbuddyEntryEnabled,
} from "./supported-tools";

/**
 * WorkBuddy 拆成国内版 / 国际版两个独立开关的读取语义与迁移口径。
 *
 * 迁移背景：拆分前只有一个 `workbuddy` 键。以前把 WorkBuddy 关掉的用户升级后，
 * 国际版入口不应重新出现，因此 `workbuddyAi` 键缺失时回退已存的 `workbuddy` 值；
 * 但用户一旦动过任一 WorkBuddy 开关，两个开关就必须彻底独立——否则关国内版会
 * 通过回退路径把国际版一起关掉。
 */
describe("supported-tools", () => {
  const store = new Map<string, string>();
  const KEY_CN = "workbuddy-shift.tools.workbuddy";
  const KEY_AI = "workbuddy-shift.tools.workbuddyAi";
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

  describe("SUPPORTED_TOOLS", () => {
    it("WorkBuddy 拆成国内版 / 国际版两行，其余工具保持单行", () => {
      const ids = SUPPORTED_TOOLS.map((tool) => tool.id);
      expect(ids).toEqual(["workbuddy", "workbuddyAi", "codebuddyIde", "codebuddyCli", "vscodeExt", "jetbrains"]);
      expect(SUPPORTED_TOOLS.filter((tool) => tool.id === "workbuddy" || tool.id === "workbuddyAi")).toHaveLength(2);
    });

    it("两行各有自己的标题与说明，均默认开启", () => {
      const cn = SUPPORTED_TOOLS.find((tool) => tool.id === "workbuddy");
      const ai = SUPPORTED_TOOLS.find((tool) => tool.id === "workbuddyAi");
      expect(cn?.label).toBe("WorkBuddy 国内版");
      expect(ai?.label).toBe("WorkBuddy 国际版");
      expect(cn?.description).not.toBe(ai?.description);
      expect(cn?.defaultEnabled).toBe(true);
      expect(ai?.defaultEnabled).toBe(true);
    });
  });

  describe("迁移：workbuddyAi 键缺失时回退已存的 workbuddy 值", () => {
    it("旧用户关掉过 WorkBuddy（workbuddy=\"0\"）→ 国际版也是关", () => {
      store.set(KEY_CN, "0");
      expect(isToolEnabled("workbuddy")).toBe(false);
      expect(isToolEnabled("workbuddyAi")).toBe(false);
    });

    it("旧用户没关过 WorkBuddy（workbuddy=\"1\"）→ 国际版是开", () => {
      store.set(KEY_CN, "1");
      expect(isToolEnabled("workbuddyAi")).toBe(true);
    });

    it("两个键都不存在时仍默认开启", () => {
      expect(store.size).toBe(0);
      expect(isToolEnabled("workbuddy")).toBe(true);
      expect(isToolEnabled("workbuddyAi")).toBe(true);
    });

    it("国际版键已存在时不再回退国内版的值", () => {
      store.set(KEY_CN, "0");
      store.set(KEY_AI, "1");
      expect(isToolEnabled("workbuddy")).toBe(false);
      expect(isToolEnabled("workbuddyAi")).toBe(true);
    });
  });

  describe("关一个档位不影响另一个档位", () => {
    it("关国内版后国际版仍开启，并把迁移结果固化下来", () => {
      setToolEnabled("workbuddy", false);
      expect(isToolEnabled("workbuddy")).toBe(false);
      expect(isToolEnabled("workbuddyAi")).toBe(true);
      expect(store.get(KEY_AI)).toBe("1");
    });

    it("旧用户（workbuddy=\"0\"）关国内版再开国内版，国际版保持升级时的值（关）", () => {
      store.set(KEY_CN, "0");
      expect(isToolEnabled("workbuddyAi")).toBe(false);
      setToolEnabled("workbuddy", true);
      expect(isToolEnabled("workbuddy")).toBe(true);
      // 迁移在改动之前固化：国际版留在升级时的状态，不会因为国内版被打开而恢复。
      expect(store.get(KEY_AI)).toBe("0");
      expect(isToolEnabled("workbuddyAi")).toBe(false);
    });

    it("关国际版不影响国内版", () => {
      setToolEnabled("workbuddyAi", false);
      expect(isToolEnabled("workbuddyAi")).toBe(false);
      expect(isToolEnabled("workbuddy")).toBe(true);
      expect(store.has(KEY_CN)).toBe(false);
    });

    it("两个开关先后来回切换互不干扰", () => {
      setToolEnabled("workbuddy", false);
      setToolEnabled("workbuddyAi", false);
      expect(isToolEnabled("workbuddy")).toBe(false);
      expect(isToolEnabled("workbuddyAi")).toBe(false);
      setToolEnabled("workbuddyAi", true);
      expect(isToolEnabled("workbuddy")).toBe(false);
      expect(isToolEnabled("workbuddyAi")).toBe(true);
    });
  });

  describe("按档位取入口开关", () => {
    const enabled = { workbuddy: true, workbuddyAi: false } as const;

    it("关国际版时国际版账号卡隐藏，国内版账号卡保留", () => {
      expect(workbuddyEntryEnabled(enabled, "cn")).toBe(true);
      expect(workbuddyEntryEnabled(enabled, "ai")).toBe(false);
    });

    it("关国内版时国内版账号卡隐藏，国际版账号卡保留", () => {
      const reversed = { workbuddy: false, workbuddyAi: true } as const;
      expect(workbuddyEntryEnabled(reversed, "cn")).toBe(false);
      expect(workbuddyEntryEnabled(reversed, "ai")).toBe(true);
    });

    it("档位缺省按国内版处理（与 accountVariant 同口径）", () => {
      expect(workbuddyEntryEnabled({ workbuddy: false, workbuddyAi: true }, undefined)).toBe(false);
    });

    it("开关快照缺失时视为开启", () => {
      expect(workbuddyEntryEnabled(undefined, "cn")).toBe(true);
      expect(workbuddyEntryEnabled(undefined, "ai")).toBe(true);
    });

    it("toolEntryEnabled 仍按 id 直接判定（向后兼容）", () => {
      expect(toolEntryEnabled({ workbuddy: false }, "workbuddy")).toBe(false);
      expect(toolEntryEnabled({ workbuddy: false }, "workbuddyAi")).toBe(true);
    });
  });
});

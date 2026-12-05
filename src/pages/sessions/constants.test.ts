import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { SessionGroupClient } from "@/lib/types";

import {
  CLIENTS,
  DEFAULT_SESSION_PAGE_SIZE,
  PAGE_SIZE,
  SESSION_PAGE_SIZE_OPTIONS,
  readSessionClientPreference,
  readSessionPageSize,
  persistSessionClient,
  setSessionPageSize,
  visibleClients,
} from "./constants";

/**
 * 会话每页偏好（Q21）：8 / 16 / 24 / 全部。
 *
 * 与客户端偏好同一套断言口径：缺省回默认、非法值回默认、读写原文一致、写入广播事件。
 * 键名是跨版本契约（改名 = 用户的「每页 24 条」被静默丢弃），所以单独钉死。
 */
describe("会话每页偏好（readSessionPageSize / setSessionPageSize）", () => {
  const store = new Map<string, string>();
  const originalLocalStorage = globalThis.localStorage;
  const originalWindow = globalThis.window;
  const STORAGE_KEY = "workbuddy-shift.sessions.page-size";
  const EVENT_NAME = "workbuddy-shift:sessions-page-size-changed";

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

  it("选项是 8 / 16 / 24 / 全部，默认 8 条（= 改造前写死的值）", () => {
    expect(SESSION_PAGE_SIZE_OPTIONS).toEqual([8, 16, 24, "all"]);
    expect(DEFAULT_SESSION_PAGE_SIZE).toBe(8);
    expect(DEFAULT_SESSION_PAGE_SIZE).toBe(PAGE_SIZE);
    expect(readSessionPageSize()).toBe(8);
  });

  it("四个合法档位都能原样读回", () => {
    for (const size of SESSION_PAGE_SIZE_OPTIONS) {
      store.set(STORAGE_KEY, String(size));
      expect(readSessionPageSize()).toBe(size);
    }
  });

  it("非法值一律回退 8 条（不让一个怪值把列表切成上百页）", () => {
    for (const invalid of ["1", "0", "50", "ALL", "all ", "", "{}", "null", "-8", "8.5"]) {
      store.set(STORAGE_KEY, invalid);
      expect(readSessionPageSize()).toBe(8);
    }
  });

  it("setSessionPageSize 落盘原文并通知同页订阅者", () => {
    const handler = vi.fn();
    globalThis.window.addEventListener(EVENT_NAME, handler);
    try {
      setSessionPageSize("all");
      expect(store.get(STORAGE_KEY)).toBe("all");
      expect(readSessionPageSize()).toBe("all");
      expect(handler).toHaveBeenCalledTimes(1);
    } finally {
      globalThis.window.removeEventListener(EVENT_NAME, handler);
    }
  });
});

/**
 * 会话页「记住上次选的客户端」（P-01 合入的 PR #32）单测。
 *
 * `CLIENT_PREFERENCE` 是模块私有常量，所以从它的两个公开出口（读 / 写）断言行为：
 * `parse` 的合法值集合必须与 `CLIENTS` 一致，认不出的存储值一律回退 `workbuddy`——
 * 这一条最关键：`SessionGroupClient` 是联合类型，运行时的 localStorage 里可能是任何
 * 文本（旧版本键值、手改、别的页写的同名键），落错值会让页面渲染出空列表。
 *
 * 运行环境是 `node`（见 `vitest.config.ts`），没有 jsdom；按
 * `src/lib/persisted-preference.test.ts` 的既有做法注入假 `localStorage` 与 `window`。
 */
describe("会话页客户端偏好（readSessionClientPreference / persistSessionClient）", () => {
  const store = new Map<string, string>();
  const originalLocalStorage = globalThis.localStorage;
  const originalWindow = globalThis.window;
  /** 与 `CLIENT_PREFERENCE.key` 同值；键名是跨版本契约，改名等于清空用户偏好。 */
  const STORAGE_KEY = "workbuddy-shift.sessions.client";
  const EVENT_NAME = "workbuddy-shift:sessions-client-changed";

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
    Object.defineProperty(globalThis, "localStorage", {
      value: fakeLocalStorage,
      writable: true,
      configurable: true,
    });
    Object.defineProperty(globalThis, "window", {
      value: new EventTarget(),
      writable: true,
      configurable: true,
    });
  });

  afterEach(() => {
    store.clear();
    Object.defineProperty(globalThis, "localStorage", {
      value: originalLocalStorage,
      writable: true,
      configurable: true,
    });
    Object.defineProperty(globalThis, "window", {
      value: originalWindow,
      writable: true,
      configurable: true,
    });
  });

  it("没有存过偏好时回退 workbuddy", () => {
    expect(store.has(STORAGE_KEY)).toBe(false);
    expect(readSessionClientPreference()).toBe("workbuddy");
  });

  it("存了 CLIENTS 里的任一客户端都原样读回", () => {
    for (const item of CLIENTS) {
      store.set(STORAGE_KEY, item.id);
      expect(readSessionClientPreference()).toBe(item.id);
    }
    // 断言覆盖完整：CLIENTS 增加客户端时这条会自然覆盖到，不需要改测试。
    expect(CLIENTS.map((item) => item.id)).toHaveLength(4);
  });

  it("非法值回退 workbuddy（不把任意文本当客户端）", () => {
    // 旧版本键值 / 已下线客户端 / 大小写不符 / 空串 / JSON 残片，都必须落回默认。
    for (const invalid of ["codeg", "WORKBUDDY", "", "{}", "null", "workbuddy ", "jetbrains2"]) {
      store.set(STORAGE_KEY, invalid);
      expect(readSessionClientPreference()).toBe("workbuddy");
    }
  });

  it("localStorage 读取抛错时回退 workbuddy，不抛出", () => {
    Object.defineProperty(globalThis, "localStorage", {
      value: {
        getItem: () => {
          throw new Error("SecurityError: Access is denied");
        },
      },
      writable: true,
      configurable: true,
    });
    expect(readSessionClientPreference()).toBe("workbuddy");
  });

  it("persistSessionClient 落盘原文并通知同页订阅者", () => {
    const handler = vi.fn();
    globalThis.window.addEventListener(EVENT_NAME, handler);
    try {
      persistSessionClient("codebuddyIde");
      expect(store.get(STORAGE_KEY)).toBe("codebuddyIde");
      expect(readSessionClientPreference()).toBe("codebuddyIde");
      expect(handler).toHaveBeenCalledTimes(1);
    } finally {
      globalThis.window.removeEventListener(EVENT_NAME, handler);
    }
  });

  it("写入失败时不抛出、不改动已有偏好值", () => {
    store.set(STORAGE_KEY, "vscodeExt" satisfies SessionGroupClient);
    Object.defineProperty(globalThis, "localStorage", {
      value: {
        getItem: (key: string) => store.get(key) ?? null,
        setItem: () => {
          throw new Error("QuotaExceededError");
        },
      },
      writable: true,
      configurable: true,
    });
    expect(() => persistSessionClient("jetbrains")).not.toThrow();
    // 落盘失败 → 存储仍是旧值；页面内的 state 由调用方自己维护。
    expect(readSessionClientPreference()).toBe("vscodeExt");
  });
});

/**
 * `visibleClients`（R7-03）：入参是「显式关闭」快照，`true` = 用户在设置页关掉了它。
 *
 * 四种组合必须都钉住，因为这里有两个容易写错的地方：
 * 1. **JetBrains 默认关闭**（`defaultEnabled: false`）不能当成关闭——它的历史会话还要能看；
 * 2. **WorkBuddy 两个开关对一个标签**——国内版 / 国际版任一开着就保留；国际版快照缺失时
 *    继承国内版，旧 `workbuddy=0` 不能被国际版的「未显式操作」抵消。
 */
describe("visibleClients（按显式关闭过滤）", () => {
  it("全开：四个客户端都在，顺序与 CLIENTS 一致", () => {
    expect(visibleClients({})).toEqual(CLIENTS);
    expect(visibleClients(undefined).map((item) => item.id)).toEqual([
      "workbuddy",
      "vscodeExt",
      "codebuddyIde",
      "jetbrains",
    ]);
  });

  it("JetBrains 只是默认关闭、不是显式关闭：视图保留", () => {
    // 默认关闭在快照里就是「没有这一项」，不是 false。
    expect(visibleClients({ jetbrains: false }).some((item) => item.id === "jetbrains")).toBe(true);
  });

  it("显式关闭 JetBrains → 标签消失，其余三个不动", () => {
    expect(visibleClients({ jetbrains: true }).map((item) => item.id)).toEqual([
      "workbuddy",
      "vscodeExt",
      "codebuddyIde",
    ]);
  });

  it("国内版关闭、国际版仍开启 → WorkBuddy 标签保留", () => {
    expect(
      visibleClients({ workbuddy: true, workbuddyAi: false }).map((item) => item.id),
    ).toContain("workbuddy");
    expect(visibleClients({ workbuddy: true, workbuddyAi: false })).toHaveLength(4);
  });

  it("旧用户只剩 CN=0（国际版快照缺失，继承国内版）→ WorkBuddy 标签消失", () => {
    expect(visibleClients({ workbuddy: true }).map((item) => item.id)).not.toContain("workbuddy");
  });

  it("只显式关闭国际版 → WorkBuddy 标签同样保留", () => {
    expect(visibleClients({ workbuddyAi: true }).map((item) => item.id)).toContain("workbuddy");
  });

  it("国内版与国际版都显式关闭 → WorkBuddy 标签消失", () => {
    expect(visibleClients({ workbuddy: true, workbuddyAi: true }).map((item) => item.id)).toEqual([
      "vscodeExt",
      "codebuddyIde",
      "jetbrains",
    ]);
  });

  it("全关：返回空数组（页面据此渲染「未启用任何客户端」空态）", () => {
    expect(
      visibleClients({
        workbuddy: true,
        workbuddyAi: true,
        vscodeExt: true,
        codebuddyIde: true,
        codebuddyCli: true,
        jetbrains: true,
      }),
    ).toEqual([]);
  });
});

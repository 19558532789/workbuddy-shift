import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import {
  isDefaultArchiveSyncEnabled,
  readRememberedSyncGroupIds,
  restoreRememberedGroupIds,
  setDefaultArchiveSyncEnabled,
  writeRememberedSyncGroupIds,
} from "./sync-prefs";

describe("sync-prefs (#165 方案 3)", () => {
  const store = new Map<string, string>();
  const originalLocalStorage = globalThis.localStorage;
  const originalWindow = globalThis.window;

  beforeEach(() => {
    store.clear();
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
    Object.defineProperty(globalThis, "localStorage", {
      value: fakeLocalStorage,
      writable: true,
      configurable: true,
    });

    const fakeWindow = new EventTarget();
    Object.defineProperty(globalThis, "window", {
      value: fakeWindow,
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

  it("默认返回 false", () => {
    expect(isDefaultArchiveSyncEnabled()).toBe(false);
  });

  it("设置为 true 后返回 true，localStorage 存为 '1'", () => {
    setDefaultArchiveSyncEnabled(true);
    expect(isDefaultArchiveSyncEnabled()).toBe(true);
    expect(globalThis.localStorage.getItem("workbuddy-shift.sync.default-archive")).toBe("1");
  });

  it("设置为 false 后返回 false，localStorage 存为 '0'", () => {
    setDefaultArchiveSyncEnabled(true);
    setDefaultArchiveSyncEnabled(false);
    expect(isDefaultArchiveSyncEnabled()).toBe(false);
    expect(globalThis.localStorage.getItem("workbuddy-shift.sync.default-archive")).toBe("0");
  });

  it("非法或非 '1' 的存储值一律视为 false", () => {
    globalThis.localStorage.setItem("workbuddy-shift.sync.default-archive", "true");
    expect(isDefaultArchiveSyncEnabled()).toBe(false);

    globalThis.localStorage.setItem("workbuddy-shift.sync.default-archive", "2");
    expect(isDefaultArchiveSyncEnabled()).toBe(false);

    globalThis.localStorage.setItem("workbuddy-shift.sync.default-archive", "");
    expect(isDefaultArchiveSyncEnabled()).toBe(false);
  });

  it("调用 setDefaultArchiveSyncEnabled 会分发同页面通知事件", () => {
    const handler = vi.fn();
    globalThis.window.addEventListener("workbuddy-shift:sync-prefs-changed", handler);
    try {
      setDefaultArchiveSyncEnabled(true);
      expect(handler).toHaveBeenCalledTimes(1);
    } finally {
      globalThis.window.removeEventListener("workbuddy-shift:sync-prefs-changed", handler);
    }
  });

  it("localStorage 读取异常时兜底返回 false，不抛出崩溃", () => {
    Object.defineProperty(globalThis, "localStorage", {
      value: {
        getItem: () => {
          throw new Error("SecurityError: Access is denied");
        },
      },
      writable: true,
      configurable: true,
    });
    expect(isDefaultArchiveSyncEnabled()).toBe(false);
  });
});

describe("sync-prefs（ISS-11-C 勾选记忆）", () => {
  const store = new Map<string, string>();
  const originalLocalStorage = globalThis.localStorage;
  const originalWindow = globalThis.window;

  beforeEach(() => {
    store.clear();
    const fakeLocalStorage = {
      getItem: (key: string) => store.get(key) ?? null,
      setItem: (key: string, val: string) => { store.set(key, String(val)); },
      removeItem: (key: string) => { store.delete(key); },
      clear: () => store.clear(),
      get length() { return store.size; },
      key: (index: number) => Array.from(store.keys())[index] ?? null,
    };
    Object.defineProperty(globalThis, "localStorage", { value: fakeLocalStorage, writable: true, configurable: true });
    Object.defineProperty(globalThis, "window", { value: new EventTarget(), writable: true, configurable: true });
  });

  afterEach(() => {
    store.clear();
    Object.defineProperty(globalThis, "localStorage", { value: originalLocalStorage, writable: true, configurable: true });
    Object.defineProperty(globalThis, "window", { value: originalWindow, writable: true, configurable: true });
  });

  it("写入后按「账号 + 档位」读回，去重并保序", () => {
    writeRememberedSyncGroupIds("acc-1", "cn", ["g-b", "g-a", "g-b"]);
    expect(readRememberedSyncGroupIds("acc-1", "cn")).toEqual(["g-b", "g-a"]);
  });

  it("不同账号或不同档位互不污染", () => {
    writeRememberedSyncGroupIds("acc-1", "cn", ["g-a"]);
    writeRememberedSyncGroupIds("acc-2", "cn", ["g-b"]);
    writeRememberedSyncGroupIds("acc-1", "ai", ["g-c"]);

    expect(readRememberedSyncGroupIds("acc-1", "cn")).toEqual(["g-a"]);
    expect(readRememberedSyncGroupIds("acc-2", "cn")).toEqual(["g-b"]);
    expect(readRememberedSyncGroupIds("acc-1", "ai")).toEqual(["g-c"]);
  });

  it("损坏 JSON / 非数组一律回退空数组", () => {
    store.set("workbuddy-shift.sync.remembered.acc-1:cn", "{not-json");
    expect(readRememberedSyncGroupIds("acc-1", "cn")).toEqual([]);
    store.set("workbuddy-shift.sync.remembered.acc-1:cn", `{"groupId":"g-a"}`);
    expect(readRememberedSyncGroupIds("acc-1", "cn")).toEqual([]);
  });

  it("记忆只存 groupId：落盘内容不含预览凭据", () => {
    writeRememberedSyncGroupIds("acc-1", "cn", ["g-a", "g-b"]);
    const raw = globalThis.localStorage.getItem("workbuddy-shift.sync.remembered.acc-1:cn") ?? "";
    expect(raw).not.toContain("previewToken");
    expect(raw).not.toContain("token");
    expect(JSON.parse(raw)).toEqual(["g-a", "g-b"]);
  });

  it("restoreRememberedGroupIds：保留仍存在的组，剔除失效项并计数", () => {
    const result = restoreRememberedGroupIds(["g-a", "g-gone", "g-b"], ["g-a", "g-b"]);
    expect(result.kept).toEqual(["g-a", "g-b"]);
    expect(result.dropped).toBe(1);
  });
});

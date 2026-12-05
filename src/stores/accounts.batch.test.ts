import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

/**
 * Q20：批量积分刷新的**并发池 + 每请求抖动**（store 侧集成测试）。
 *
 * 改前 `loadCredits` 是 `Promise.all` 全并发、零抖动：11 个账号在同一瞬间发 11 个请求，
 * 50 个账号就是 50 并发。抖动只打散时间、**不降低峰值**，所以两件事必须一起测：
 *
 * 1. 峰值真的被压到偏好值（用计数桩记录**同时**在途数，不是平均值）；
 * 2. 抖动落在配置区间内，且 `0-0` 时**完全不等待**（背靠背）；
 * 3. 抖动开启后「更晚发起优先」的序号语义不变（旧响应仍然不覆盖新值）。
 *
 * 单独成文件而不是塞进 `accounts.test.ts`：那个文件已覆盖成功/失败/乱序/退避/删除五组行为，
 * 再塞进并发与定时器用例会逼近 500 行的规模门禁（AGENTS.md 第 4 节）。这里的 store 是全模块
 * 单例，`beforeEach` 会把状态显式重置，两个文件互不影响。
 *
 * 运行环境是 node（`vitest.config.ts`），没有 jsdom：按 `persisted-preference.test.ts`
 * 的做法注入假 `localStorage` / `window`，偏好仍走唯一那一套实现。
 */
const mocks = vi.hoisted(() => ({
  getStatus: vi.fn(),
  getAccounts: vi.fn(),
  getCreditExpiry: vi.fn(),
  deleteAccount: vi.fn(),
  importLocal: vi.fn(),
  asError: vi.fn((cause: unknown) => (cause instanceof Error ? cause.message : String(cause))),
  invalidateCreditStatisticsCache: vi.fn(),
}));

vi.mock("@/lib/api", () => ({
  getStatus: mocks.getStatus,
  getAccounts: mocks.getAccounts,
  getCreditExpiry: mocks.getCreditExpiry,
  deleteAccount: mocks.deleteAccount,
  importLocal: mocks.importLocal,
  asError: mocks.asError,
}));

vi.mock("@/lib/stats-cache", () => ({
  invalidateCreditStatisticsCache: mocks.invalidateCreditStatisticsCache,
}));

import { CreditBatchConcurrencyPreference, CreditBatchJitterPreference } from "@/lib/credit-batch";
import type { CreditExpiry } from "@/lib/types";

import { useAccountsStore } from "./accounts";

const preferenceStore = new Map<string, string>();

const fakeLocalStorage = {
  getItem: (key: string) => preferenceStore.get(key) ?? null,
  setItem: (key: string, val: string) => {
    preferenceStore.set(key, String(val));
  },
  removeItem: (key: string) => {
    preferenceStore.delete(key);
  },
  clear: () => preferenceStore.clear(),
  get length() {
    return preferenceStore.size;
  },
  key: (index: number) => Array.from(preferenceStore.keys())[index] ?? null,
};

const originalLocalStorage = globalThis.localStorage;
const originalWindow = globalThis.window;

/** 抖动区间偏好：`"0-0"` = 背靠背不等待。 */
function setBatchJitter(raw: string): void {
  preferenceStore.set(CreditBatchJitterPreference.key, raw);
}

/** 并发数偏好（1–5）。 */
function setBatchConcurrency(value: number): void {
  preferenceStore.set(CreditBatchConcurrencyPreference.key, String(value));
}

function creditOk(remaining: number): CreditExpiry {
  return { ok: true, accountId: "a", totalRemaining: remaining, resources: [] };
}

/** 手写 deferred：用来制造「在途」与「乱序完成」。 */
function createDeferred<T>(): { promise: Promise<T>; resolve: (value: T) => void } {
  let resolve: (value: T) => void = () => {};
  const promise = new Promise<T>((res) => {
    resolve = res;
  });
  return { promise, resolve };
}

/** 账号 id 列表（数量决定批量规模）。 */
function accountIds(count: number): string[] {
  return Array.from({ length: count }, (_, index) => `acc-${index}`);
}

/**
 * 计数桩：记录 `getCreditExpiry` 的**同时在途峰值**。
 *
 * 每个请求都要真的「在途一拍」（`setTimeout(1)`）才有重叠可测：立刻 resolve 的 mock
 * 会让并发退化成 1，测出来永远是 1，什么也证明不了。
 */
function meterFetch(): { peak: () => number; released: () => number } {
  const meter = { inFlight: 0, peak: 0, done: 0 };
  mocks.getCreditExpiry.mockImplementation(async () => {
    meter.inFlight += 1;
    meter.peak = Math.max(meter.peak, meter.inFlight);
    await new Promise((resolve) => setTimeout(resolve, 1));
    meter.inFlight -= 1;
    meter.done += 1;
    return creditOk(1);
  });
  return { peak: () => meter.peak, released: () => meter.done };
}

beforeEach(() => {
  vi.restoreAllMocks();
  mocks.getStatus.mockReset();
  mocks.getAccounts.mockReset();
  mocks.getCreditExpiry.mockReset();
  mocks.deleteAccount.mockReset();
  mocks.importLocal.mockReset();
  mocks.invalidateCreditStatisticsCache.mockReset();
  mocks.asError.mockReset();
  // 默认口径：3 并发 + 背靠背（0-0）。抖动相关的用例自己把区间改大。
  preferenceStore.clear();
  setBatchConcurrency(3);
  setBatchJitter("0-0");
  Object.defineProperty(globalThis, "localStorage", { value: fakeLocalStorage, writable: true, configurable: true });
  Object.defineProperty(globalThis, "window", { value: new EventTarget(), writable: true, configurable: true });
  useAccountsStore.setState({
    accounts: [],
    creditMap: {},
    creditLoadingMap: {},
    creditUpdatedAtMap: {},
    creditFailureMap: {},
    refreshingCredits: false,
    lastCreditRefreshAt: 0,
  });
});

afterEach(() => {
  vi.useRealTimers();
  Object.defineProperty(globalThis, "localStorage", { value: originalLocalStorage, writable: true, configurable: true });
  Object.defineProperty(globalThis, "window", { value: originalWindow, writable: true, configurable: true });
});

describe("Q20 并发池：峰值被压到偏好值", () => {
  it("11 个账号：同一瞬间在途 ≤ 3，且 11 个都刷到（改前是 11 个齐发）", async () => {
    const meter = meterFetch();

    await useAccountsStore.getState().refreshCredits(accountIds(11));

    expect(meter.peak()).toBe(3);
    expect(meter.released()).toBe(11);
    expect(mocks.getCreditExpiry).toHaveBeenCalledTimes(11);
    expect(Object.keys(useAccountsStore.getState().creditMap)).toHaveLength(11);
  });

  it("50 个账号：峰值仍是 3（并发数不随账号数增长）", async () => {
    const meter = meterFetch();

    await useAccountsStore.getState().refreshCredits(accountIds(50));

    expect(meter.peak()).toBe(3);
    expect(meter.released()).toBe(50);
    expect(mocks.getCreditExpiry).toHaveBeenCalledTimes(50);
    expect(useAccountsStore.getState().refreshingCredits).toBe(false);
  });

  it("并发数=1：严格串行（峰值 1，且按入池顺序发出）", async () => {
    setBatchConcurrency(1);
    const order: string[] = [];
    let inFlight = 0;
    let peak = 0;
    mocks.getCreditExpiry.mockImplementation(async (id: string) => {
      inFlight += 1;
      peak = Math.max(peak, inFlight);
      order.push(id);
      await new Promise((resolve) => setTimeout(resolve, 1));
      inFlight -= 1;
      return creditOk(1);
    });

    await useAccountsStore.getState().refreshCredits(["a", "b", "c"]);

    expect(peak).toBe(1);
    expect(order).toEqual(["a", "b", "c"]);
  });

  it("手动刷新与静默轮询共用同一个池：两路同时刷也不会超过 3", async () => {
    const meter = meterFetch();

    await Promise.all([
      useAccountsStore.getState().refreshCredits(accountIds(6)),
      useAccountsStore.getState().refreshCredits(accountIds(6), { silent: true }),
    ]);

    // 池是模块级单例：6 + 6 = 12 个请求排队，峰值仍是 3（若各用各的池就会看到 6）。
    expect(meter.peak()).toBe(3);
    expect(mocks.getCreditExpiry).toHaveBeenCalledTimes(12);
  });
});

describe("Q20 抖动：每个请求发出前随机等待", () => {
  it("200–600 ms、random 固定为 0.5 → 正好等 400 ms 才发请求", async () => {
    setBatchJitter("200-600");
    vi.spyOn(Math, "random").mockReturnValue(0.5); // 200 + floor(0.5 * 401) = 400
    mocks.getCreditExpiry.mockResolvedValue(creditOk(9));
    vi.useFakeTimers();

    const pending = useAccountsStore.getState().refreshCredits(["a"]);

    // 抖动还没走完：一个请求都没发出（这就是「请求前等待」的证据）。
    expect(mocks.getCreditExpiry).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(399);
    expect(mocks.getCreditExpiry).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(mocks.getCreditExpiry).toHaveBeenCalledTimes(1);
    await pending;
  });

  it("逐次采样：三个请求按各自采到的时长错开发出（不是每批只等一次）", async () => {
    setBatchJitter("200-600");
    // random 依次返回 0 / 0.2 / 0.4 → 延迟 = 200 + floor(v * 401) = 200 / 280 / 360 ms。
    const randoms = [0, 0.2, 0.4];
    let cursor = 0;
    vi.spyOn(Math, "random").mockImplementation(() => randoms[cursor++ % randoms.length]);
    mocks.getCreditExpiry.mockResolvedValue(creditOk(1));
    vi.useFakeTimers();

    const pending = useAccountsStore.getState().refreshCredits(accountIds(3));

    // 若只在批次开头等一次（改造前的另一种错法），三个请求会在同一瞬间一起发出。
    await vi.advanceTimersByTimeAsync(199);
    expect(mocks.getCreditExpiry).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1); // t=200：只有第一个到了自己的采样点
    expect(mocks.getCreditExpiry).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(80); // t=280
    expect(mocks.getCreditExpiry).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(80); // t=360
    expect(mocks.getCreditExpiry).toHaveBeenCalledTimes(3);
    await pending;
  });

  it("配成 0/0 时不等待：一个定时器都不排，请求立即发出", async () => {
    // `beforeEach` 已把抖动钉成 0-0（= 出厂之外最保守的一档，也是排障用的档）。
    mocks.getCreditExpiry.mockResolvedValue(creditOk(1));
    vi.useFakeTimers();

    const pending = useAccountsStore.getState().refreshCredits(["a", "b"]);

    expect(mocks.getCreditExpiry).toHaveBeenCalledTimes(2);
    expect(vi.getTimerCount()).toBe(0);
    await pending;
  });

  it("抖动开启时「更晚发起优先」不变：旧响应不覆盖新值", async () => {
    setBatchJitter("200-600");
    vi.spyOn(Math, "random").mockReturnValue(0); // 每次采样都取上界：200 ms
    const older = createDeferred<CreditExpiry>();
    const newer = createDeferred<CreditExpiry>();
    mocks.getCreditExpiry.mockReturnValueOnce(older.promise).mockReturnValueOnce(newer.promise);
    vi.useFakeTimers();

    const olderRefresh = useAccountsStore.getState().refreshCredits(["a"]);
    const newerRefresh = useAccountsStore.getState().refreshCredits(["a"]);
    // 两次刷新都还卡在抖动里：请求还没发出（但序号已经按**调用顺序**认领了）。
    expect(mocks.getCreditExpiry).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(200);
    expect(mocks.getCreditExpiry).toHaveBeenCalledTimes(2);

    // 后发的先回：写入新结果。
    newer.resolve(creditOk(200));
    await newerRefresh;
    // 先发的后回：整次丢弃。
    older.resolve(creditOk(100));
    await olderRefresh;

    expect(useAccountsStore.getState().creditMap.a).toMatchObject({ totalRemaining: 200 });
  });
});

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

/**
 * 账号 store 里**积分取数**的行为测试。
 *
 * 这一组锁的是三件曾经出过事的事：
 * 1. `creditUpdatedAtMap` 被当成「最近一次查询时间」无条件写入（含失败）——
 *    积分页头部「当前数据更新于」据此显示，失败会冒充数据更新时间，并覆盖上次成功时间；
 * 2. 静默轮询（`silent: true`）也会清积分统计缓存，导致积分页每次轮询后做一次
 *    没必要的全量重算；
 * 3. 同一账号两次刷新重叠时「先发后回」的旧结果覆盖后发先回的新结果。
 *
 * `accounts.ts` 只依赖 zustand + `@/lib/api` + `@/lib/stats-cache`，没有 React，
 * 因此可以在 node 环境直接跑（不需要 jsdom）。两个外部依赖都按需 mock，
 * 只提供 store 真正用到的那几个入口。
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

import type { CreditExpiry } from "@/lib/types";

import { CreditBatchConcurrencyPreference, CreditBatchJitterPreference } from "@/lib/credit-batch";

import { useAccountsStore } from "./accounts";

/**
 * 假 `localStorage`：批量刷新的并发数与抖动是 `persisted-preference` 偏好，
 * node 环境没有浏览器存储 → `readPreference` 会一直回退默认值（抖动 200–600 ms），
 * 那么既有用例里「两次 `refreshCredits` 立刻各发一个请求」这类**同步断言**就会因为
 * 请求被抖动推迟而失败。所以这里注入一份可写的假存储，默认把抖动钉成 `0-0`
 * （= 背靠背），需要抖动的用例再自己把区间改大。
 */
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

/** 抖动偏好写回默认 200–600 ms（需要观察抖动的用例用）；`0-0` 即背靠背不等待。 */
function setBatchJitter(raw: string): void {
  preferenceStore.set(CreditBatchJitterPreference.key, raw);
}

/** 并发数偏好；默认 3，与出厂值一致。 */
function setBatchConcurrency(value: number): void {
  preferenceStore.set(CreditBatchConcurrencyPreference.key, String(value));
}

/** 手写 deferred：用来制造「在途」与「乱序完成」。 */
function createDeferred<T>(): {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (cause: unknown) => void;
} {
  let resolve: (value: T) => void = () => {};
  let reject: (cause: unknown) => void = () => {};
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function creditOk(remaining: number): CreditExpiry {
  return { ok: true, accountId: "a", totalRemaining: remaining, resources: [] };
}

beforeEach(() => {
  // 先还原上一次用例里对 `Date.now` 的改写（避免时间戳跨用例泄漏），再重置 mock 行为。
  vi.restoreAllMocks();
  // 偏好存储：抖动默认 `0-0`（背靠背），并发数默认 3。需要抖动的用例自己改。
  preferenceStore.clear();
  setBatchJitter("0-0");
  setBatchConcurrency(3);
  Object.defineProperty(globalThis, "localStorage", { value: fakeLocalStorage, writable: true, configurable: true });
  Object.defineProperty(globalThis, "window", { value: new EventTarget(), writable: true, configurable: true });
  mocks.getStatus.mockReset();
  mocks.getAccounts.mockReset();
  mocks.getCreditExpiry.mockReset();
  mocks.deleteAccount.mockReset();
  mocks.importLocal.mockReset();
  mocks.invalidateCreditStatisticsCache.mockReset();
  mocks.asError.mockReset();
  mocks.asError.mockImplementation((cause: unknown) =>
    cause instanceof Error ? cause.message : String(cause),
  );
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
  // 还原 node 环境（这些全局是 `beforeEach` 为了读偏好而临时注入的）。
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

describe("loadCredits：成功才推进 creditUpdatedAtMap", () => {
  it("成功取数写入余额，并记下本次成功采集时刻", async () => {
    vi.spyOn(Date, "now").mockReturnValue(1_000);
    mocks.getCreditExpiry.mockResolvedValue(creditOk(42));

    await useAccountsStore.getState().refreshCredits(["a"]);

    const state = useAccountsStore.getState();
    expect(state.creditMap.a).toMatchObject({ ok: true, totalRemaining: 42 });
    expect(state.creditUpdatedAtMap.a).toBe(1_000);
  });

  it("失败时不推进时间戳，且上一次成功时间仍然可读", async () => {
    useAccountsStore.setState({ creditUpdatedAtMap: { a: 500 } });
    vi.spyOn(Date, "now").mockReturnValue(9_999);
    mocks.getCreditExpiry.mockResolvedValue({ ok: false, error: "boom" });

    await useAccountsStore.getState().refreshCredits(["a"]);

    const state = useAccountsStore.getState();
    // Q17 起失败**不写** `creditMap`：那里只放最后一次成功结果。
    expect(state.creditMap.a).toBeUndefined();
    // 失败改记在 `creditFailureMap`（文案 / 次数 / 下次重试时刻）。
    expect(state.creditFailureMap.a).toMatchObject({ kind: "unknown", detail: "boom", attempts: 1 });
    expect(state.creditUpdatedAtMap.a).toBe(500);
  });

  it("抛异常也归一成失败结果，同样不推进时间戳", async () => {
    useAccountsStore.setState({ creditUpdatedAtMap: { a: 500 } });
    vi.spyOn(Date, "now").mockReturnValue(9_999);
    mocks.getCreditExpiry.mockRejectedValue(new Error("ipc down"));

    await useAccountsStore.getState().refreshCredits(["a"]);

    const state = useAccountsStore.getState();
    expect(state.creditMap.a).toBeUndefined();
    expect(state.creditFailureMap.a).toMatchObject({ detail: "ipc down" });
    expect(state.creditUpdatedAtMap.a).toBe(500);
  });
});

describe("loadCredits：统计缓存的失效时机", () => {
  it("用户主动刷新（force 且非静默）成功后清统计缓存", async () => {
    mocks.getCreditExpiry.mockResolvedValue(creditOk(10));

    await useAccountsStore.getState().refreshCredits(["a"]);

    expect(mocks.invalidateCreditStatisticsCache).toHaveBeenCalledTimes(1);
  });

  it("静默轮询不清统计缓存（否则积分页每次轮询都要全量重算）", async () => {
    mocks.getCreditExpiry.mockResolvedValue(creditOk(10));

    await useAccountsStore.getState().refreshCredits(["a"], { silent: true });

    expect(mocks.getCreditExpiry).toHaveBeenCalledTimes(1);
    expect(mocks.invalidateCreditStatisticsCache).not.toHaveBeenCalled();
  });

  it("只补未缓存 id 的加载不清统计缓存", async () => {
    mocks.getCreditExpiry.mockResolvedValue(creditOk(10));

    await useAccountsStore.getState().ensureCredits(["a"]);

    expect(mocks.invalidateCreditStatisticsCache).not.toHaveBeenCalled();
  });
});

describe("loadCredits：乱序完成只留新值", () => {
  it("先发后回的旧响应不得覆盖后发先回的新结果", async () => {
    const first = createDeferred<CreditExpiry>();
    const second = createDeferred<CreditExpiry>();
    mocks.getCreditExpiry
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(second.promise);
    vi.spyOn(Date, "now").mockReturnValue(7_000);

    const olderRefresh = useAccountsStore.getState().refreshCredits(["a"]);
    const newerRefresh = useAccountsStore.getState().refreshCredits(["a"]);
    // 两次都是 force，`creditInflight` 不阻止发起，接口被调用两次。
    expect(mocks.getCreditExpiry).toHaveBeenCalledTimes(2);

    // 后发的先回：写入新结果。
    second.resolve(creditOk(200));
    await newerRefresh;
    expect(useAccountsStore.getState().creditMap.a).toMatchObject({ totalRemaining: 200 });

    // 先发的后回：整次丢弃，不覆盖已写入的新值。
    first.resolve(creditOk(100));
    await olderRefresh;

    const state = useAccountsStore.getState();
    expect(state.creditMap.a).toMatchObject({ totalRemaining: 200 });
    expect(state.creditUpdatedAtMap.a).toBe(7_000);
  });

  it("旧响应失败也不得把新结果改回失败态", async () => {
    const first = createDeferred<CreditExpiry>();
    const second = createDeferred<CreditExpiry>();
    mocks.getCreditExpiry
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(second.promise);

    const olderRefresh = useAccountsStore.getState().refreshCredits(["a"]);
    const newerRefresh = useAccountsStore.getState().refreshCredits(["a"]);

    second.resolve(creditOk(300));
    await newerRefresh;

    first.resolve({ ok: false, error: "stale failure" });
    await olderRefresh;

    expect(useAccountsStore.getState().creditMap.a).toMatchObject({
      ok: true,
      totalRemaining: 300,
    });
  });
});

describe("deleteAccount：在途响应不得给已删账号写回数据", () => {
  it("删除后迟到的响应被丢弃", async () => {
    const pending = createDeferred<CreditExpiry>();
    mocks.getCreditExpiry.mockReturnValueOnce(pending.promise);
    mocks.deleteAccount.mockResolvedValue(undefined);

    const refresh = useAccountsStore.getState().refreshCredits(["a"]);
    await useAccountsStore.getState().deleteAccount("a");

    pending.resolve(creditOk(55));
    await refresh;

    const state = useAccountsStore.getState();
    expect(state.creditMap.a).toBeUndefined();
    expect(state.creditUpdatedAtMap.a).toBeUndefined();
  });

  it("删除账号时连失败记录一起清掉（否则横幅里会留下不存在的账号）", async () => {
    mocks.deleteAccount.mockResolvedValue(undefined);
    mocks.getCreditExpiry.mockResolvedValue({ ok: false, error: "error sending request for url (https://example.com)" });
    await useAccountsStore.getState().refreshCredits(["a"]);
    expect(useAccountsStore.getState().creditFailureMap.a).toBeDefined();

    await useAccountsStore.getState().deleteAccount("a");

    expect(useAccountsStore.getState().creditFailureMap.a).toBeUndefined();
  });
});

/**
 * Q17：一次网络抖动不能把卡片整块数字换成红色英文错误。
 *
 * 这一组锁的是清单拍板的三件事：
 * 1. `creditMap` 只存**最后一次成功**结果，失败不覆盖它；
 * 2. 失败另记 `creditFailureMap`（分级文案 + 连续次数 + 下次重试时刻），
 *    退避 30s → 60s → … 30m 封顶，成功清零；
 * 3. 手动刷新重置退避，自动重试只打「已经到点」的账号。
 */
describe("Q17 积分失败：保留旧数据 + 分级 + 退避重试", () => {
  const NETWORK_ERROR = "error sending request for url (https://www.example.com/v1/user/usage)";

  it("失败保留上一次成功数据，只多一条失败记录", async () => {
    vi.spyOn(Date, "now").mockReturnValue(1_000);
    mocks.getCreditExpiry.mockResolvedValueOnce(creditOk(640));
    await useAccountsStore.getState().refreshCredits(["a"]);
    expect(useAccountsStore.getState().creditMap.a).toMatchObject({ totalRemaining: 640 });

    vi.spyOn(Date, "now").mockReturnValue(2_000);
    mocks.getCreditExpiry.mockResolvedValueOnce({ ok: false, error: NETWORK_ERROR });
    await useAccountsStore.getState().refreshCredits(["a"], { silent: true });

    const state = useAccountsStore.getState();
    // 数字还在（这就是用户看到的那组数字）。
    expect(state.creditMap.a).toMatchObject({ ok: true, totalRemaining: 640 });
    // 时间戳仍是上一次成功的时刻，不是这次失败的尝试时刻。
    expect(state.creditUpdatedAtMap.a).toBe(1_000);
    expect(state.creditFailureMap.a).toMatchObject({
      kind: "network",
      message: "网络连接失败，正在自动重试",
      at: 2_000,
      attempts: 1,
    });
  });

  it("连续失败按 30s → 60s 递增退避，且抖动有上限", async () => {
    const nowSpy = vi.spyOn(Date, "now");
    mocks.getCreditExpiry.mockResolvedValue({ ok: false, error: NETWORK_ERROR });

    nowSpy.mockReturnValue(1_000);
    await useAccountsStore.getState().refreshCredits(["a"], { silent: true });
    const first = useAccountsStore.getState().creditFailureMap.a;
    expect(first.attempts).toBe(1);
    expect(first.nextRetryAt - first.at).toBeGreaterThanOrEqual(30_000);
    expect(first.nextRetryAt - first.at).toBeLessThanOrEqual(34_500);

    nowSpy.mockReturnValue(2_000);
    await useAccountsStore.getState().refreshCredits(["a"], { silent: true });
    const second = useAccountsStore.getState().creditFailureMap.a;
    expect(second.attempts).toBe(2);
    expect(second.nextRetryAt - second.at).toBeGreaterThanOrEqual(60_000);
    expect(second.nextRetryAt - second.at).toBeLessThanOrEqual(69_000);
  });

  it("成功后清空失败记录并复位退避", async () => {
    mocks.getCreditExpiry.mockResolvedValue({ ok: false, error: NETWORK_ERROR });
    await useAccountsStore.getState().refreshCredits(["a"], { silent: true });
    await useAccountsStore.getState().refreshCredits(["a"], { silent: true });
    expect(useAccountsStore.getState().creditFailureMap.a?.attempts).toBe(2);

    mocks.getCreditExpiry.mockResolvedValue(creditOk(88));
    await useAccountsStore.getState().refreshCredits(["a"], { silent: true });

    const state = useAccountsStore.getState();
    expect(state.creditFailureMap.a).toBeUndefined();
    expect(state.creditMap.a).toMatchObject({ totalRemaining: 88 });
  });

  it("用户手动刷新立刻重试并重置 attempts", async () => {
    mocks.getCreditExpiry.mockResolvedValue({ ok: false, error: NETWORK_ERROR });
    await useAccountsStore.getState().refreshCredits(["a"], { silent: true });
    await useAccountsStore.getState().refreshCredits(["a"], { silent: true });
    expect(useAccountsStore.getState().creditFailureMap.a?.attempts).toBe(2);

    // 手动刷新（非静默）把次数清零，于是这次失败重新算第一次（30s 而不是 2m）。
    await useAccountsStore.getState().refreshCredits(["a"]);

    const failure = useAccountsStore.getState().creditFailureMap.a;
    expect(failure?.attempts).toBe(1);
    expect((failure?.nextRetryAt ?? 0) - (failure?.at ?? 0)).toBeLessThanOrEqual(34_500);
  });

  it("凭据失效（401）不排自动重试，文案指向重新登录", async () => {
    mocks.getCreditExpiry.mockResolvedValue({ ok: false, error: "请求失败 (401)" });

    await useAccountsStore.getState().refreshCredits(["a"]);

    const failure = useAccountsStore.getState().creditFailureMap.a;
    expect(failure).toMatchObject({ kind: "unauthorized", message: "登录状态异常，需要重新登录", nextRetryAt: 0 });
  });

  it("自动重试只打「已经到点」的账号，且不推进 lastCreditRefreshAt", async () => {
    useAccountsStore.setState({
      lastCreditRefreshAt: 777,
      creditFailureMap: {
        a: { kind: "network", message: "网络连接失败，正在自动重试", detail: "x", at: 1_000, attempts: 1, nextRetryAt: 5_000 },
        b: { kind: "network", message: "网络连接失败，正在自动重试", detail: "y", at: 1_000, attempts: 1, nextRetryAt: 50_000 },
      },
    });
    mocks.getCreditExpiry.mockResolvedValue(creditOk(10));

    await useAccountsStore.getState().retryFailedCredits(10_000);

    // 只有 a 到点。
    expect(mocks.getCreditExpiry).toHaveBeenCalledTimes(1);
    expect(mocks.getCreditExpiry).toHaveBeenCalledWith("a");
    // 后台自愈不算「本轮全量刷新」，否则 onShow 的 30 分钟刷新会被无限推迟。
    expect(useAccountsStore.getState().lastCreditRefreshAt).toBe(777);
    expect(useAccountsStore.getState().creditFailureMap.a).toBeUndefined();
    expect(useAccountsStore.getState().creditFailureMap.b).toBeDefined();
  });

  it("一个都没到点时自动重试不发请求", async () => {
    useAccountsStore.setState({
      creditFailureMap: {
        a: { kind: "network", message: "网络连接失败，正在自动重试", detail: "x", at: 1_000, attempts: 1, nextRetryAt: 5_000 },
      },
    });

    await useAccountsStore.getState().retryFailedCredits(1_500);

    expect(mocks.getCreditExpiry).not.toHaveBeenCalled();
  });

  it("已有失败记录的账号不再被 ensureCredits 重复补拉（避免双请求）", async () => {
    useAccountsStore.setState({
      creditFailureMap: {
        a: { kind: "network", message: "网络连接失败，正在自动重试", detail: "x", at: 1_000, attempts: 1, nextRetryAt: 5_000 },
      },
    });

    await useAccountsStore.getState().ensureCredits(["a"]);

    expect(mocks.getCreditExpiry).not.toHaveBeenCalled();
  });
});

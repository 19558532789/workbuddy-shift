import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

/**
 * 批量刷新的**调度参数与并发池**（Q20）单测。
 *
 * 这里锁的是总纲附录 A 的口径，以及「池」这个手写件最容易写错的三件事：
 * 1. 峰值真的被压住（不是「平均并发」——11 个账号一个一个跑也可能平均很低，
 *    但同一瞬间仍是 11 个请求，这正是改造前的问题）；
 * 2. 名额按需读偏好（设置页把 3 改成 1 后，**新排队**的立刻按 1 走）；
 * 3. 任务抛错也必须还名额，否则一次失败就把池永久少一格（表现为「越用越慢」）。
 *
 * 运行环境是 node（`vitest.config.ts`），没有 jsdom：按 `persisted-preference.test.ts`
 * 的既有做法注入假 `localStorage` 与 `window`，偏好读写仍走唯一那一套实现。
 */
import {
  CREDIT_BATCH_CONCURRENCY_OPTIONS,
  CREDIT_BATCH_JITTER_OPTIONS,
  CreditBatchConcurrencyPreference,
  CreditBatchJitterPreference,
  DEFAULT_CREDIT_BATCH_CONCURRENCY,
  DEFAULT_CREDIT_BATCH_JITTER,
  MAX_CREDIT_BATCH_JITTER_MS,
  createConcurrencyLimiter,
  creditBatchJitterDelay,
  creditBatchJitterKey,
  creditBatchJitterLabel,
  creditBatchSleep,
  getCreditBatchConcurrency,
  getCreditBatchJitter,
  setCreditBatchConcurrency,
  setCreditBatchJitter,
} from "./credit-batch";

/** 把微任务队列跑空若干拍：用来观察「已经开始的并发到底有几个」。 */
async function flushMicrotasks(times = 6): Promise<void> {
  for (let i = 0; i < times; i += 1) await Promise.resolve();
}

describe("批量刷新偏好：并发数与抖动区间", () => {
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

  it("缺省是总纲的推荐值：3 并发、200–600 ms 抖动", () => {
    expect(getCreditBatchConcurrency()).toBe(3);
    expect(getCreditBatchJitter()).toEqual({ minMs: 200, maxMs: 600 });
    expect(DEFAULT_CREDIT_BATCH_CONCURRENCY).toBe(3);
    expect(DEFAULT_CREDIT_BATCH_JITTER).toEqual({ minMs: 200, maxMs: 600 });
  });

  it("键名是跨版本契约：`workbuddy-shift.credit.batch-concurrency` / `.batch-jitter`", () => {
    expect(CreditBatchConcurrencyPreference.key).toBe("workbuddy-shift.credit.batch-concurrency");
    expect(CreditBatchJitterPreference.key).toBe("workbuddy-shift.credit.batch-jitter");
  });

  it("范围 1–5：合法值生效，越界 / 非整数 / 手改坏一律回退默认", () => {
    for (const raw of ["1", "2", "4", "5"]) {
      store.set(CreditBatchConcurrencyPreference.key, raw);
      expect(getCreditBatchConcurrency()).toBe(Number(raw));
    }
    for (const raw of ["0", "6", "50", "3.5", "3 个", "", "abc"]) {
      store.set(CreditBatchConcurrencyPreference.key, raw);
      expect(getCreditBatchConcurrency(), `"${raw}" 应回退默认`).toBe(DEFAULT_CREDIT_BATCH_CONCURRENCY);
    }
  });

  it("抖动范围 0–2000 且 min ≤ max：反写的区间按非法处理", () => {
    store.set(CreditBatchJitterPreference.key, "0-0");
    expect(getCreditBatchJitter()).toEqual({ minMs: 0, maxMs: 0 });
    store.set(CreditBatchJitterPreference.key, "0-2000");
    expect(getCreditBatchJitter()).toEqual({ minMs: 0, maxMs: 2000 });
    for (const raw of ["600-200", "0-2001", "200", "200~600", "a-b", ""]) {
      store.set(CreditBatchJitterPreference.key, raw);
      expect(getCreditBatchJitter(), `"${raw}" 应回退默认`).toEqual(DEFAULT_CREDIT_BATCH_JITTER);
    }
  });

  it("setter 落盘并广播同页事件（设置页改完立即生效、不用重载）", () => {
    const events: string[] = [];
    const record = (event: Event) => events.push(event.type);
    globalThis.window.addEventListener(CreditBatchConcurrencyPreference.eventName, record);
    globalThis.window.addEventListener(CreditBatchJitterPreference.eventName, record);
    try {
      setCreditBatchConcurrency(1);
      setCreditBatchJitter({ minMs: 0, maxMs: 0 });
      expect(store.get(CreditBatchConcurrencyPreference.key)).toBe("1");
      expect(store.get(CreditBatchJitterPreference.key)).toBe("0-0");
      expect(events).toContain("workbuddy-shift:credit-batch-concurrency-changed");
      expect(events).toContain("workbuddy-shift:credit-batch-jitter-changed");
    } finally {
      globalThis.window.removeEventListener(CreditBatchConcurrencyPreference.eventName, record);
      globalThis.window.removeEventListener(CreditBatchJitterPreference.eventName, record);
    }
  });

  it("下拉选项覆盖默认值与 `0-0`（背靠背必须能一键选到）", () => {
    expect(CREDIT_BATCH_CONCURRENCY_OPTIONS).toEqual([1, 2, 3, 4, 5]);
    expect(CREDIT_BATCH_CONCURRENCY_OPTIONS).toContain(DEFAULT_CREDIT_BATCH_CONCURRENCY);
    const keys = CREDIT_BATCH_JITTER_OPTIONS.map(creditBatchJitterKey);
    expect(keys).toContain("0-0");
    expect(keys).toContain(creditBatchJitterKey(DEFAULT_CREDIT_BATCH_JITTER));
    // 每一档都必须在总纲范围内（上限 2000 ms，min ≤ max）。
    for (const option of CREDIT_BATCH_JITTER_OPTIONS) {
      expect(option.maxMs).toBeLessThanOrEqual(MAX_CREDIT_BATCH_JITTER_MS);
      expect(option.minMs).toBeLessThanOrEqual(option.maxMs);
    }
  });

  it("展示文案：0-0 说成「不等待」，区间写成「min–max ms」", () => {
    expect(creditBatchJitterLabel({ minMs: 0, maxMs: 0 })).toBe("0 ms（不等待）");
    expect(creditBatchJitterLabel({ minMs: 200, maxMs: 600 })).toBe("200–600 ms");
    expect(creditBatchJitterLabel({ minMs: 300, maxMs: 300 })).toBe("300 ms");
  });
});

describe("抖动采样 creditBatchJitterDelay", () => {
  it("配成 0/0 时返回 0（调用方据此完全跳过等待）", () => {
    expect(creditBatchJitterDelay({ minMs: 0, maxMs: 0 }, () => 0.99)).toBe(0);
  });

  it("固定 random 后可断言具体毫秒数：0 → 下界，≈1 → 上界", () => {
    expect(creditBatchJitterDelay({ minMs: 200, maxMs: 600 }, () => 0)).toBe(200);
    expect(creditBatchJitterDelay({ minMs: 200, maxMs: 600 }, () => 0.5)).toBe(400);
    expect(creditBatchJitterDelay({ minMs: 200, maxMs: 600 }, () => 0.999999)).toBe(600);
    // random 理论上落在 [0,1)，但注入的桩可能返回 1：不能采出 601。
    expect(creditBatchJitterDelay({ minMs: 200, maxMs: 600 }, () => 1)).toBe(600);
  });

  it("任何采样都落在配置区间内（闭区间、整数）", () => {
    const jitter = { minMs: 400, maxMs: 1200 };
    for (const random of [0, 0.01, 0.25, 0.5, 0.75, 0.999]) {
      const delay = creditBatchJitterDelay(jitter, () => random);
      expect(delay).toBeGreaterThanOrEqual(jitter.minMs);
      expect(delay).toBeLessThanOrEqual(jitter.maxMs);
      expect(Number.isInteger(delay)).toBe(true);
    }
  });

  it("min == max 时就是常量（不退化成 0）", () => {
    expect(creditBatchJitterDelay({ minMs: 250, maxMs: 250 }, () => 0.7)).toBe(250);
  });

  it("creditBatchSleep(0) 不排定时器（背靠背时不占宏任务）", async () => {
    vi.useFakeTimers();
    try {
      await creditBatchSleep(0);
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("并发池 createConcurrencyLimiter", () => {
  /**
   * 用同一道「闸门」把任务卡在中间，就能直接读出**同一瞬间**有几个任务在跑。
   * `peak` 是整个过程的最大值——这才是峰值并发的定义，平均值说明不了问题。
   */
  function gateHarness(count: number, limit: () => number) {
    const limiter = createConcurrencyLimiter(limit);
    const started: number[] = [];
    let inFlight = 0;
    let peak = 0;
    let open = (): void => {};
    const gate = new Promise<void>((resolve) => {
      open = resolve;
    });
    const runs = Array.from({ length: count }, (_, index) =>
      limiter.run(async () => {
        started.push(index);
        inFlight += 1;
        peak = Math.max(peak, inFlight);
        await gate;
        inFlight -= 1;
      }),
    );
    return { limiter, runs, open: () => open(), peak: () => peak, started: () => started };
  }

  it("11 个任务 / 上限 3：同瞬间最多 3 个（改前的全并发会是 11）", async () => {
    const harness = gateHarness(11, () => 3);
    await flushMicrotasks();
    expect(harness.peak()).toBe(3);
    expect(harness.limiter.activeCount()).toBe(3);
    harness.open();
    await Promise.all(harness.runs);
    expect(harness.peak()).toBe(3);
    // 全部结束后名额必须还回来（0 表示没有泄漏）。
    expect(harness.limiter.activeCount()).toBe(0);
  });

  it("50 个任务 / 上限 3：峰值仍为 3（不随任务数增长）", async () => {
    const harness = gateHarness(50, () => 3);
    await flushMicrotasks();
    expect(harness.peak()).toBe(3);
    harness.open();
    await Promise.all(harness.runs);
    expect(harness.peak()).toBe(3);
    expect(harness.limiter.activeCount()).toBe(0);
  });

  it("上限 1：严格串行（峰值 1，且按入池顺序执行）", async () => {
    const limiter = createConcurrencyLimiter(() => 1);
    const started: number[] = [];
    let inFlight = 0;
    let peak = 0;
    const runs = [0, 1, 2, 3].map((index) =>
      limiter.run(async () => {
        started.push(index);
        inFlight += 1;
        peak = Math.max(peak, inFlight);
        await flushMicrotasks(2);
        inFlight -= 1;
      }),
    );
    await Promise.all(runs);
    expect(started).toEqual([0, 1, 2, 3]);
    expect(peak).toBe(1);
  });

  it("名额按需读取：上限从 1 调到 3 后，排队者在下一次释放时一起进池", async () => {
    let limit = 1;
    const harness = gateHarness(3, () => limit);
    await flushMicrotasks();
    // 上限 1：只有第 0 个真的开跑，另外两个在排队。
    expect(harness.started()).toEqual([0]);
    expect(harness.peak()).toBe(1);
    limit = 3;
    // 放开闸门 → 第 0 个结束并释放名额，`drain` 按新上限（3）一次补满，两个排队者都进池。
    harness.open();
    await Promise.all(harness.runs);
    expect(harness.started()).toEqual([0, 1, 2]);
    expect(harness.limiter.activeCount()).toBe(0);
  });

  it("任务抛错也还名额（否则一次失败就把池永久少一格）", async () => {
    const limiter = createConcurrencyLimiter(() => 1);
    await expect(
      limiter.run(async () => {
        throw new Error("boom");
      }),
    ).rejects.toThrow("boom");
    expect(limiter.activeCount()).toBe(0);
    // 名额确实还回来了：下一个任务能立刻跑。
    await expect(limiter.run(async () => "ok")).resolves.toBe("ok");
  });

  it("非法上限（0 / NaN）按 1 处理，不会一个任务都不发", async () => {
    const limiter = createConcurrencyLimiter(() => Number.NaN);
    await expect(limiter.run(async () => 42)).resolves.toBe(42);
  });
});

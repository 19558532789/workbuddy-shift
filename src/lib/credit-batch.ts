/**
 * 批量积分刷新的**调度参数**：并发上限 + 每请求抖动（Q20）。
 *
 * 为什么两件事必须一起做：改造前 `loadCredits` 是 `Promise.all` 全并发、零抖动——
 * 11 个账号就在同一瞬间发 11 个请求，50 个账号就是 50 并发。抖动只把请求在时间上
 * 错开、**不降低峰值**，所以并发上限（池）与抖动（打散落点）缺一不可。
 *
 * 口径（执行总纲附录 A，不许自选）：
 * 1. 并发数默认 **3**，范围 **1–5**；
 * 2. 抖动默认 **200–600 ms**，范围 **0–2000 ms**，要求 `min ≤ max`，`0-0` = 不等待；
 * 3. 手动刷新与静默轮询**共用同一个池**（池是模块级单例，实例在 `stores/accounts.ts`，
 *    因为「共用」意味着它必须跨调用方存在，不能每次 `loadCredits` 现造一个）；
 * 4. 抖动在**每个请求发出前**采样，不是每批开头等一次（否则批内仍是同一瞬间齐发）；
 * 5. 池自己实现，不引依赖；序号语义（更晚发起优先）仍在 store 里，本文件不碰。
 *
 * 偏好读写复用 `@/lib/persisted-preference`（**不新建第二套存储**）：本文件只提供
 * 「键名 + 默认值 + 校验」这一份声明，设置页与 store 读同一份，避免两处 key 漂移。
 */
import {
  readPreference,
  usePersistedPreferenceState,
  writePreference,
  type PersistedPreferenceOptions,
} from "@/lib/persisted-preference";

/** 并发数取值：范围 1–5，超出范围的存储值一律回退默认（见 `parseConcurrency`）。 */
export type CreditBatchConcurrency = 1 | 2 | 3 | 4 | 5;

/** 设置页下拉的选项顺序（由保守到激进）。 */
export const CREDIT_BATCH_CONCURRENCY_OPTIONS: readonly CreditBatchConcurrency[] = [1, 2, 3, 4, 5];

export const MIN_CREDIT_BATCH_CONCURRENCY = 1;
export const MAX_CREDIT_BATCH_CONCURRENCY = 5;

/** 出厂默认 3 并发：11 个账号 4 波发完，又不至于像 1 那样慢到用户以为没刷新。 */
export const DEFAULT_CREDIT_BATCH_CONCURRENCY: CreditBatchConcurrency = 3;

/**
 * 并发数偏好：键 `workbuddy-shift.credit.batch-concurrency`，值 `"1"`–`"5"`。
 *
 * `parse` 只认纯数字且落在范围内：手改坏（`"3 "`、`"50"`、`""`）回退默认，
 * 而不是让池变成一个「一次发 50 个」或者「一个都不发」的怪值。
 */
export const CreditBatchConcurrencyPreference: PersistedPreferenceOptions<CreditBatchConcurrency> =
  {
    key: "workbuddy-shift.credit.batch-concurrency",
    fallback: DEFAULT_CREDIT_BATCH_CONCURRENCY,
    parse: parseConcurrency,
    serialize: (value) => String(value),
    eventName: "workbuddy-shift:credit-batch-concurrency-changed",
  };

function parseConcurrency(raw: string): CreditBatchConcurrency | null {
  if (!/^\d+$/.test(raw)) return null;
  const value = Number.parseInt(raw, 10);
  if (value < MIN_CREDIT_BATCH_CONCURRENCY || value > MAX_CREDIT_BATCH_CONCURRENCY) return null;
  return value as CreditBatchConcurrency;
}

/** 并发数的展示文案：`3 → "3 个并发"`。 */
export function creditBatchConcurrencyLabel(value: CreditBatchConcurrency): string {
  return `${value} 个并发`;
}

/** 一个抖动区间的两端（毫秒；闭区间，两端的值都可能取到）。 */
export interface CreditBatchJitter {
  minMs: number;
  maxMs: number;
}

export const MIN_CREDIT_BATCH_JITTER_MS = 0;
export const MAX_CREDIT_BATCH_JITTER_MS = 2000;

/** 出厂默认 200–600 ms：11 个请求被打散在 600ms 内，用户几乎感觉不到慢。 */
export const DEFAULT_CREDIT_BATCH_JITTER: CreditBatchJitter = { minMs: 200, maxMs: 600 };

/**
 * 设置页下拉的抖动档位。
 *
 * 第一项是 `0-0`（背靠背、完全不等待）：排查「是不是抖动把我拖慢了」时要能一键关掉；
 * 其余是 100/200/400/800 起步的四档，上限对齐总纲的 2000 ms 天花板。
 */
export const CREDIT_BATCH_JITTER_OPTIONS: readonly CreditBatchJitter[] = [
  { minMs: 0, maxMs: 0 },
  { minMs: 100, maxMs: 300 },
  { minMs: 200, maxMs: 600 },
  { minMs: 400, maxMs: 1200 },
  { minMs: 800, maxMs: 2000 },
];

/**
 * 抖动偏好：键 `workbuddy-shift.credit.batch-jitter`，值 `"min-max"`（如 `"200-600"`）。
 *
 * 存「区间」而不是单个数：总纲给的是区间口径，`parse` 校验两端都在 0–2000 且 `min ≤ max`，
 * 顺序写反（`"600-200"`）按非法处理回退默认——一个反着的区间会让采样退化成常量。
 */
export const CreditBatchJitterPreference: PersistedPreferenceOptions<CreditBatchJitter> = {
  key: "workbuddy-shift.credit.batch-jitter",
  fallback: DEFAULT_CREDIT_BATCH_JITTER,
  parse: parseJitter,
  serialize: creditBatchJitterKey,
  eventName: "workbuddy-shift:credit-batch-jitter-changed",
};

/** 抖动区间的存储文本 / Select 的 value：`{200,600} → "200-600"`。 */
export function creditBatchJitterKey(jitter: CreditBatchJitter): string {
  return `${jitter.minMs}-${jitter.maxMs}`;
}

function parseJitter(raw: string): CreditBatchJitter | null {
  const match = /^(\d+)-(\d+)$/.exec(raw.trim());
  if (!match) return null;
  const minMs = Number.parseInt(match[1], 10);
  const maxMs = Number.parseInt(match[2], 10);
  if (!isJitterBound(minMs) || !isJitterBound(maxMs)) return null;
  if (minMs > maxMs) return null;
  return { minMs, maxMs };
}

function isJitterBound(value: number): boolean {
  return (
    Number.isInteger(value) &&
    value >= MIN_CREDIT_BATCH_JITTER_MS &&
    value <= MAX_CREDIT_BATCH_JITTER_MS
  );
}

/** 抖动区间的展示文案；`0-0` 说成人话（「不等待」），而不是「0–0 ms」。 */
export function creditBatchJitterLabel(jitter: CreditBatchJitter): string {
  if (jitter.maxMs <= 0) return "0 ms（不等待）";
  if (jitter.minMs === jitter.maxMs) return `${jitter.minMs} ms`;
  return `${jitter.minMs}–${jitter.maxMs} ms`;
}

/** 读取并发数（存储不可用 / 值损坏时回退默认 3）。 */
export function getCreditBatchConcurrency(): CreditBatchConcurrency {
  return readPreference(CreditBatchConcurrencyPreference);
}

/** 写入并发数并通知同页订阅者。 */
export function setCreditBatchConcurrency(value: CreditBatchConcurrency): void {
  writePreference(CreditBatchConcurrencyPreference, value);
}

/** 读取抖动区间（存储不可用 / 值损坏时回退默认 200–600 ms）。 */
export function getCreditBatchJitter(): CreditBatchJitter {
  return readPreference(CreditBatchJitterPreference);
}

/** 写入抖动区间并通知同页订阅者。 */
export function setCreditBatchJitter(value: CreditBatchJitter): void {
  writePreference(CreditBatchJitterPreference, value);
}

/** 订阅并发数并返回 `[当前值, 写入函数]`（设置页下拉用）。 */
export function useCreditBatchConcurrencyState(): [
  CreditBatchConcurrency,
  (value: CreditBatchConcurrency) => void,
] {
  return usePersistedPreferenceState(CreditBatchConcurrencyPreference);
}

/** 订阅抖动区间并返回 `[当前值, 写入函数]`（设置页下拉用）。 */
export function useCreditBatchJitterState(): [
  CreditBatchJitter,
  (value: CreditBatchJitter) => void,
] {
  return usePersistedPreferenceState(CreditBatchJitterPreference);
}

/**
 * 采样一次等待时长（闭区间 `[minMs, maxMs]`）。
 *
 * `random` 可注入：单测把它钉成常量就能断言具体毫秒数，不必靠统计分布猜。
 * `maxMs ≤ 0` 直接返回 0——调用方据此**完全跳过** `await`（背靠背时连一个宏任务都不排）。
 */
export function creditBatchJitterDelay(
  jitter: CreditBatchJitter,
  random: () => number = Math.random,
): number {
  const minMs = Math.max(MIN_CREDIT_BATCH_JITTER_MS, Math.floor(jitter.minMs));
  const maxMs = Math.min(MAX_CREDIT_BATCH_JITTER_MS, Math.floor(jitter.maxMs));
  if (!Number.isFinite(minMs) || !Number.isFinite(maxMs) || maxMs <= 0) return 0;
  if (maxMs <= minMs) return minMs;
  // 闭区间：span 个整数，`Math.floor(random * span)` 落在 `[0, span-1]`。
  const span = maxMs - minMs + 1;
  const offset = Math.min(span - 1, Math.max(0, Math.floor(random() * span)));
  return minMs + offset;
}

/** 等待 `ms` 毫秒；`ms ≤ 0` 立即返回一个已解决的 Promise（不排定时器、不多占一个宏任务）。 */
export function creditBatchSleep(ms: number): Promise<void> {
  if (!(ms > 0)) return Promise.resolve();
  return new Promise<void>((resolve) => {
    setTimeout(resolve, ms);
  });
}

/** 并发池的对外形状：`run` 负责排队 + 释放，`activeCount` 只给诊断与单测断言用。 */
export interface ConcurrencyLimiter {
  /** 排队执行一个任务；同时执行的任务数不超过 `resolveLimit()` 的当前返回值。 */
  run: <T>(task: () => Promise<T>) => Promise<T>;
  /** 当前真正在途的任务数（任务结束后回到 0，可以据此断言「没有泄漏」）。 */
  activeCount: () => number;
}

/**
 * 手写并发池（不引依赖）。
 *
 * 语义刻意做得很小：
 * - 名额**按需读取**（`resolveLimit` 每次 `acquire` 都调）：用户在设置页把并发从 3 改到 1，
 *   已经在途的 3 个不打断，但**新排队**的立刻按新值走，不用重载页面；
 * - 排队是 FIFO：先入池的请求先拿到空出的名额，避免新请求插队把老请求饿死；
 * - 名额在「被唤醒的那一刻」就 +1（放在 `resume` 里），而不是等微任务恢复后再加：
 *   中间那一拍空档足够让另一个 `acquire` 也看到「有空位」，实际并发就会超上限；
 * - 一次释放要**补满**名额（`drain` 循环）：偏好从 1 调到 3 之后，下一个任务结束时
 *   应当同时唤醒两个排队者，而不是一个一个放——否则改大并发要等好几轮才生效。
 */
export function createConcurrencyLimiter(resolveLimit: () => number): ConcurrencyLimiter {
  let active = 0;
  const waiting: Array<() => void> = [];

  function currentLimit(): number {
    const limit = Math.floor(resolveLimit());
    return Number.isFinite(limit) && limit >= 1 ? limit : 1;
  }

  function drain(): void {
    while (waiting.length > 0 && active < currentLimit()) {
      const resume = waiting.shift();
      if (resume) resume();
    }
  }

  function release(): void {
    active -= 1;
    drain();
  }

  function acquire(): Promise<void> {
    if (active < currentLimit()) {
      active += 1;
      return Promise.resolve();
    }
    return new Promise<void>((resolve) => {
      waiting.push(() => {
        active += 1;
        resolve();
      });
    });
  }

  /** 真正执行任务，结束时（含抛错）无条件还名额。 */
  async function execute<T>(task: () => Promise<T>): Promise<T> {
    try {
      return await task();
    } finally {
      release();
    }
  }

  /**
   * `run` 有**快路径**：名额当场就有时直接开跑，不经过 `await`。
   *
   * 这不是微优化，而是行为要求：抖动静音（`0-0`）时请求必须在调用本拍就发出，
   * 与改造前的 `Promise.all` 完全一致。若统一写成 `await acquire(); ...`，
   * 每个请求都会多让出一拍微任务，`refreshCredits` 返回后同一同步块里「请求已经发出」
   * 这个既有约定就断了（调用方与既有用例都依赖它）。
   */
  function run<T>(task: () => Promise<T>): Promise<T> {
    if (active < currentLimit()) {
      active += 1;
      return execute(task);
    }
    return acquire().then(() => execute(task));
  }

  return { run, activeCount: () => active };
}

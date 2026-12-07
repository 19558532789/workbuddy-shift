/**
 * 共享时钟：同一刷新间隔在全应用只跑一个 `setInterval`，订阅者只接收 tick。
 *
 * 为什么需要它：账号卡片按倒计时/「最近切换」/保活各自开 `setInterval`，1000 张卡
 * 最坏会有 3000 个定时器，每个都触发一次 `setState` 与一次卡片重渲染（issue #80 的
 * 账号页卡顿来源之一）。这里把「1 秒 / 60 秒」两个桶做成模块级单定时器，卡片只订阅
 * 对应桶；没有订阅者时立刻清掉定时器，不在后台空转。
 *
 * 设计约束：
 * - `useEffect` 内才碰 `window`，SSR（`renderToStaticMarkup`）安全；
 * - 间隔切换（例如限额出现/消失）时先退订旧桶再订阅新桶，避免双计时；
 * - 不在渲染期同步 `setState`，订阅后立即 tick 一次让新挂载的卡片拿到同一时刻。
 */

import { useEffect, useState } from "react";

type Listener = () => void;

const listeners = new Map<number, Set<Listener>>();
const timers = new Map<number, number>();

function subscribe(intervalMs: number, listener: Listener): () => void {
  let bucket = listeners.get(intervalMs);
  if (!bucket) {
    bucket = new Set();
    listeners.set(intervalMs, bucket);
    timers.set(
      intervalMs,
      window.setInterval(() => {
        for (const item of bucket ?? []) item();
      }, intervalMs),
    );
  }
  bucket.add(listener);
  return () => {
    const current = listeners.get(intervalMs);
    current?.delete(listener);
    if (current && current.size > 0) return;
    listeners.delete(intervalMs);
    const timer = timers.get(intervalMs);
    if (timer !== undefined) window.clearInterval(timer);
    timers.delete(intervalMs);
  };
}

/**
 * 订阅共享时钟；`intervalMs = null` 表示这张卡不需要随时间重渲染（不订阅、不建定时器）。
 *
 * 返回值是最近一次 tick 的 `Date.now()`；首次挂载立即取一次，不等下一个间隔。
 */
export function useSharedNow(intervalMs: number | null): number {
  const [now, setNow] = useState(() => Date.now());

  useEffect(() => {
    if (intervalMs === null) return;
    const tick = (): void => setNow(Date.now());
    const unsubscribe = subscribe(intervalMs, tick);
    // 挂载时对齐到共享时钟的当前时刻：否则新卡片会显示最多一个间隔前的旧值。
    tick();
    return unsubscribe;
  }, [intervalMs]);

  return now;
}

/** **仅供单测**：当前存活的桶数与总订阅数，用来断言没有泄漏。 */
export function __sharedClockStats(): { buckets: number; subscribers: number } {
  let subscribers = 0;
  for (const bucket of listeners.values()) subscribers += bucket.size;
  return { buckets: listeners.size, subscribers };
}

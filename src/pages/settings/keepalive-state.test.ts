import { describe, expect, it } from "vitest";

import type { KeepaliveStateSnapshot } from "@/lib/types";

import {
  describeCurrentProcess,
  describeHealth,
  formatAgeHours,
  formatClock,
  stalenessThresholdMs,
} from "./keepalive-state";

/**
 * Q15「后台保活状态」的三行判据。
 *
 * 这里钉的是**文案与判据本身**（不是 DOM）：用户只有这三行能验证「不打开窗口时到底有没有
 * 在保活」，所以每条边界都要有一条断言——尤其是「由另一进程运行不能被说成没在跑」和
 * 「时钟回拨/未来时间不能显示 NaN」。
 */

const SCAN_MS = 15 * 60_000;

function state(patch: Partial<KeepaliveStateSnapshot> = {}): KeepaliveStateSnapshot {
  return {
    lastCycle: {
      startedAt: 1_765_000_000_000,
      finishedAt: 1_765_000_000_000,
      processed: 4,
      elapsedMs: 1_500,
      ageMs: 8 * 60_000,
    },
    retries: 0,
    runningInThisProcess: true,
    scanIntervalMs: SCAN_MS,
    ...patch,
  };
}

describe("formatClock", () => {
  it("把 finishedAt 渲染成本地 HH:MM", () => {
    // 用本地时间构造，避免测试机时区影响断言。
    const at = new Date(2026, 11, 5, 14, 32, 0, 0).getTime();
    expect(formatClock(at)).toBe("14:32");
  });

  it("缺失 / 非法值返回空串，不显示 NaN", () => {
    expect(formatClock(0)).toBe("");
    expect(formatClock(-1)).toBe("");
    expect(formatClock(Number.NaN)).toBe("");
    expect(formatClock(Number.POSITIVE_INFINITY)).toBe("");
  });
});

describe("stalenessThresholdMs / formatAgeHours", () => {
  it("阈值是扫描间隔的 2 倍（默认 30 分钟），间隔非法时回落 15 分钟", () => {
    expect(stalenessThresholdMs(SCAN_MS)).toBe(30 * 60_000);
    expect(stalenessThresholdMs(Number.NaN)).toBe(30 * 60_000);
    expect(stalenessThresholdMs(0)).toBe(30 * 60_000);
    // 间隔改动（未来 Q1 若改 5 分钟）阈值自动跟着变，前端没有第二份数字。
    expect(stalenessThresholdMs(5 * 60_000)).toBe(10 * 60_000);
  });

  it("小时数只保留一位小数，不带单位", () => {
    expect(formatAgeHours(0)).toBe("0");
    expect(formatAgeHours(-5)).toBe("0");
    expect(formatAgeHours(30 * 60_000)).toBe("0.5");
    expect(formatAgeHours(2.5 * 3_600_000)).toBe("2.5");
    expect(formatAgeHours(3 * 3_600_000)).toBe("3");
    expect(formatAgeHours(26 * 3_600_000)).toBe("26");
  });
});

describe("describeCurrentProcess（当前进程）", () => {
  it("本进程跑过 → 运行中（上次 HH:MM，处理 N 个）", () => {
    const line = describeCurrentProcess(state());
    expect(line.tone).toBe("ok");
    expect(line.text).toMatch(/^运行中（上次 \d{2}:\d{2}，处理 4 个）$/);
  });

  it("由另一进程写入但只要新鲜 → 说「由另一进程运行」，不得说成没在跑", () => {
    const line = describeCurrentProcess(state({ runningInThisProcess: false }));
    expect(line.tone).toBe("ok");
    expect(line.text).toMatch(/^由另一进程运行（上次 \d{2}:\d{2}，处理 4 个）$/);
    expect(line.text).not.toContain("未检测到");
  });

  it("没有状态文件 → 暂无轮次记录（不是错误，muted）", () => {
    expect(describeCurrentProcess(state({ lastCycle: null }))).toEqual({
      tone: "muted",
      text: "暂无轮次记录",
    });
  });

  it("半截记录（没有完成时间）不显示 00:00", () => {
    const line = describeCurrentProcess(
      state({
        lastCycle: {
          startedAt: 1_765_000_000_000,
          finishedAt: 0,
          processed: 0,
          elapsedMs: 0,
          ageMs: 0,
        },
      }),
    );
    expect(line).toEqual({ tone: "muted", text: "上次轮次未记录完成时间" });
  });
});

describe("describeHealth（轮次健康）", () => {
  it("30 分钟内跑过 → 正常", () => {
    expect(describeHealth(state(), false)).toEqual({
      tone: "ok",
      text: "正常（8 分钟前跑过）",
    });
  });

  it("刚好压线（= 2 × 间隔）不算超时；超过才告警", () => {
    const atThreshold = state({
      lastCycle: { ...state().lastCycle!, ageMs: 30 * 60_000 },
    });
    expect(describeHealth(atThreshold, false).tone).toBe("ok");

    const stale = state({
      lastCycle: { ...state().lastCycle!, ageMs: 2.5 * 3_600_000 },
    });
    expect(describeHealth(stale, false)).toEqual({
      tone: "warning",
      text: "后台轮次已 2.5 小时未运行",
    });
  });

  it("未来时间（时钟回拨）ageMs 为 0 → 正常「刚刚跑过」，不出现负数/NaN", () => {
    const line = describeHealth(
      state({ lastCycle: { ...state().lastCycle!, ageMs: 0 } }),
      false,
    );
    expect(line).toEqual({ tone: "ok", text: "正常（刚刚跑过）" });
  });

  it("NaN / 负数 ageMs 不得渲染成 NaN 小时", () => {
    const line = describeHealth(
      state({ lastCycle: { ...state().lastCycle!, ageMs: Number.NaN } }),
      false,
    );
    expect(line.text).not.toContain("NaN");
    expect(line.tone).toBe("ok");
  });

  it("关掉后台保活时不报「未运行」告警，而是说明不会有新轮次", () => {
    expect(describeHealth(state({ lastCycle: null }), true)).toEqual({
      tone: "muted",
      text: "后台保活已关闭，不会有新的轮次",
    });
  });

  it("没有记录且保活开着 → 还没有后台轮次记录", () => {
    expect(describeHealth(state({ lastCycle: null }), false)).toEqual({
      tone: "muted",
      text: "还没有后台轮次记录",
    });
  });
});

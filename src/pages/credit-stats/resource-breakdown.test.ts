import { describe, expect, it } from "vitest";

import type { CreditResource } from "@/lib/types";

import { isUrgentExpiry } from "./resource-breakdown";

const NOW = new Date(2026, 10, 30, 21, 0, 0).getTime();
const HOUR = 60 * 60 * 1000;

function resourceWithExpiry(expireAt: number | null): CreditResource {
  return {
    packageCode: "pkg",
    packageName: "包",
    total: 100,
    remaining: 100,
    used: 0,
    status: 0,
    startAt: NOW - 24 * HOUR,
    expireAt,
    expired: false,
    expiringSoon: false,
  };
}

/**
 * 「24 小时内到期」这一档专用：已过期的包在列表里本来就不展示，所以红色专门用来标
 * 「再不用就没了」，边界必须精确。
 */
describe("24 小时内到期判定", () => {
  it("剩余 1 小时 / 23 小时算紧急", () => {
    expect(isUrgentExpiry(resourceWithExpiry(NOW + 1 * HOUR), NOW)).toBe(true);
    expect(isUrgentExpiry(resourceWithExpiry(NOW + 23 * HOUR), NOW)).toBe(true);
  });

  it("恰好 24 小时算紧急，超过 24 小时不算", () => {
    expect(isUrgentExpiry(resourceWithExpiry(NOW + 24 * HOUR), NOW)).toBe(true);
    expect(isUrgentExpiry(resourceWithExpiry(NOW + 24 * HOUR + 1000), NOW)).toBe(false);
  });

  it("已经到期也算紧急（红色兜底，避免边界秒显示成橙）", () => {
    expect(isUrgentExpiry(resourceWithExpiry(NOW - HOUR), NOW)).toBe(true);
  });

  it("长期包（无到期时间 / 非法值）永远不算紧急", () => {
    expect(isUrgentExpiry(resourceWithExpiry(null), NOW)).toBe(false);
    expect(isUrgentExpiry(resourceWithExpiry(Number.NaN), NOW)).toBe(false);
  });
});

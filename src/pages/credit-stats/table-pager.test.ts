import { describe, expect, it } from "vitest";

import {
  DEFAULT_PAGE_SIZE,
  PAGE_SIZE_OPTIONS,
  DetailPageSizePreference,
  pageSizeLabel,
  pageSizeValue,
  slicePage,
} from "./table-pager";

const rows = (count: number) => Array.from({ length: count }, (_, index) => index);

/**
 * 积分明细与请求用量共用同一套分页：默认 50 条，可选 10/20/50/100/200/全部。
 *
 * 两页此前口径不同——明细不分页（212 个包一次全渲染）、请求用量硬编码 100 条，
 * 且都没有「每次看多少」的选择（2026-12-01 用户反馈）。
 */
describe("明细表分页", () => {
  it("默认 50 条，档位是 10/20/50/100/200/全部", () => {
    expect(DEFAULT_PAGE_SIZE).toBe(50);
    expect(PAGE_SIZE_OPTIONS).toEqual([10, 20, 50, 100, 200, "all"]);
  });

  it("「全部」等于总数；其余档位就是字面条数", () => {
    expect(pageSizeValue("all", 212)).toBe(212);
    expect(pageSizeValue("all", 0)).toBe(1); // 空表时也不会除零
    expect(pageSizeValue(50, 212)).toBe(50);
  });

  it("按档位切页，最后一页不足也不多切", () => {
    const all = rows(212);
    const first = slicePage(all, 0, 50);
    expect(first.rows).toHaveLength(50);
    expect(first.start).toBe(0);
    expect(first.end).toBe(50);
    expect(first.pageCount).toBe(5); // 50×4=200，剩 12 条

    const last = slicePage(all, 4, 50);
    expect(last.rows).toHaveLength(12);
    expect(last.start).toBe(200);
    expect(last.end).toBe(212);
  });

  it("「全部」只有一页，且一次给出所有行", () => {
    const slice = slicePage(rows(212), 0, "all");
    expect(slice.pageCount).toBe(1);
    expect(slice.rows).toHaveLength(212);
    expect(slice.start).toBe(0);
    expect(slice.end).toBe(212);
  });

  it("页码越界时夹回最后一页，不返回空表", () => {
    const all = rows(212);
    // 从「10 条/页的第 20 页」切到「100 条/页」：页码已越界。
    const clamped = slicePage(all, 19, 100);
    expect(clamped.page).toBe(2);
    expect(clamped.rows).toHaveLength(12);
    // 负数同样夹回第 1 页。
    expect(slicePage(all, -3, 50).page).toBe(0);
  });

  it("空表也算一页，避免出现「第 1 / 0 页」", () => {
    const slice = slicePage([], 0, 50);
    expect(slice.pageCount).toBe(1);
    expect(slice.page).toBe(0);
    expect(slice.rows).toEqual([]);
    expect(slice.start).toBe(0);
    expect(slice.end).toBe(0);
  });

  it("条数正好整除时不出现空白尾页", () => {
    const slice = slicePage(rows(100), 1, 50);
    expect(slice.pageCount).toBe(2);
    expect(slice.rows).toHaveLength(50);
  });

  it("偏好键与默认值：两页共用一个键，默认 50", () => {
    expect(DetailPageSizePreference.key).toBe("workbuddy-shift.credit-detail-page-size");
    expect(DetailPageSizePreference.fallback).toBe(50);
    // 只认这六个值，其它一律非法（回退默认）。
    expect(DetailPageSizePreference.parse("100")).toBe(100);
    expect(DetailPageSizePreference.parse("all")).toBe("all");
    for (const raw of ["", "0", "30", "ALL", "-10", "null"]) {
      expect(DetailPageSizePreference.parse(raw), `"${raw}" 应判为非法`).toBeNull();
    }
  });

  it("下拉文案：数字档位带单位，「全部」不带", () => {
    expect(pageSizeLabel(50)).toBe("50 条/页");
    expect(pageSizeLabel("all")).toBe("全部");
  });
});

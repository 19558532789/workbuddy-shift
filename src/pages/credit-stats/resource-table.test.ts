import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { creditBarTones } from "@/lib/credit-bar-palette";
import type { CreditResource } from "@/lib/types";

import { ResourceTable } from "./resource-breakdown";

const at = (month: number, day: number) => new Date(2026, month - 1, day, 10).getTime();

function resource(code: string, expireAt: number | null): CreditResource {
  return {
    packageCode: code,
    packageName: code,
    total: 100,
    remaining: 60,
    used: 40,
    status: 0,
    startAt: at(11, 1),
    expireAt,
    expired: false,
    expiringSoon: false,
  };
}

function render(showAccount: boolean, count = 2): string {
  const rows = Array.from({ length: count }, (_, index) => ({
    resource: resource(`pkg-${index}`, at(12, index + 1)),
    accountName: showAccount ? `账号${index}` : undefined,
  }));
  return renderToStaticMarkup(
    createElement(ResourceTable, { rows, tones: creditBarTones("traffic"), showAccount, updatedAt: at(11, 30) }),
  );
}

/** 取某个标签里的单元格数量，用来核对表头与数据行列数一致。 */
function cellsOf(markup: string, tag: "th" | "td", rowTag: "thead" | "tbody"): number {
  const section = markup.split(`<${rowTag}`)[1]?.split(`</${rowTag}>`)[0] ?? "";
  return (section.match(new RegExp(`<${tag}[ >]`, "g")) ?? []).length;
}

/**
 * 列对齐靠**真表格**保证：`<table>` 由同一个表格上下文算列宽，表头与数据行必然一致。
 * 曾经用「每行一个独立 grid」，`auto` 列逐行各算各的，整张表左右歪掉。
 */
describe("资源包表格结构", () => {
  it("是真正的 table，而不是每行一个 grid 容器", () => {
    const markup = render(false);
    expect(markup).toContain("<table");
    expect(markup).toContain("<thead");
    expect(markup).toContain("<tbody");
    // 不允许再出现 grid 模板列（旧写法的特征）
    expect(markup).not.toContain("grid-template-columns");
  });

  it("单账号：表头与数据行列数一致（6 列）", () => {
    const markup = render(false);
    expect(cellsOf(markup, "th", "thead")).toBe(6);
    expect(cellsOf(markup, "td", "tbody")).toBe(12); // 2 行 × 6 列
  });

  it("跨账号：多一列「账号」，表头与数据行仍一致（7 列）", () => {
    const markup = render(true);
    expect(cellsOf(markup, "th", "thead")).toBe(7);
    expect(cellsOf(markup, "td", "tbody")).toBe(14); // 2 行 × 7 列
    expect(markup).toContain("账号");
    expect(markup).toContain("账号0");
  });

  it("时间列不换行（换行会撑破固定行高 34px）", () => {
    const markup = render(true);
    // 获取/到期两列都要有 whitespace-nowrap
    expect((markup.match(/whitespace-nowrap/g) ?? []).length).toBeGreaterThanOrEqual(4);
  });

  it("colgroup 与列数匹配，名称列不设固定宽（吃剩余宽度）", () => {
    const single = render(false);
    expect((single.match(/<col[ >/]/g) ?? []).length).toBe(6);
    const multi = render(true);
    expect((multi.match(/<col[ >/]/g) ?? []).length).toBe(7);
  });
});

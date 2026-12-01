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

  /**
   * 必须 `table-fixed`（2026-12-01 用户实证）。
   *
   * `table-auto` 会把 `colgroup` 的 width 当成建议值、按内容重新分配：实测「资源包」
   * 「账号」两列被撑到 240~270px，而「获取」「到期」「已用」「剩余」「占比」全被压回
   * 内容最小宽，数值与进度条挤成一串。连续两次调列宽都没效果，原因就是布局还在 auto。
   */
  it("用固定表格布局，colgroup 的定宽才生效", () => {
    for (const showAccount of [false, true]) {
      const markup = render(showAccount);
      expect(markup, "table-auto 会让调列宽失效").toContain("table-fixed");
      expect(markup).not.toContain("table-auto");
    }
  });

  it("名称列与账号列都有固定宽，不吃剩余宽度（否则右侧数字被挤到角落）", () => {
    const markup = render(true);
    // 只匹配自闭合的 <col .../>，跳过 <colgroup>。
    const cols = markup.match(/<col\s[^>]*\/>/g) ?? [];
    expect(cols).toHaveLength(7);
    // 每一列都必须带 width，漏一个就会退回 auto 行为、把宽度让给长内容列。
    for (const col of cols) expect(col).toContain("w-[");
    expect(cols[0]).toContain("w-[176px]"); // 资源包
    expect(cols[1]).toContain("w-[104px]"); // 账号
  });

  it("「占比」列与数值之间留出空隙（条形不再贴着「剩余 / 总量」）", () => {
    const markup = render(true);
    // 表头与数据行的「占比」单元格都要有左侧内边距。
    expect((markup.match(/pl-4/g) ?? []).length).toBeGreaterThanOrEqual(2);
  });
});

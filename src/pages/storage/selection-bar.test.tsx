import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { SelectionSummary } from "./selection";
import { SelectionBar } from "./selection-bar";

/**
 * 吸底批量动作栏（R7-05）。
 *
 * 沿用仓库既有范式：`renderToStaticMarkup` + 结构断言，不引入 jsdom / testing-library。
 * 点击行为由 `clean-targets.test.ts` 直接断言 target 形状，这里只锁「统计文案 + 按钮可用性」。
 */
function summary(overrides: Partial<SelectionSummary> = {}): SelectionSummary {
  return { count: 5, bytes: 3 * 1024 * 1024, rowOnly: 2, filesOnlyCount: 3, liveCount: 0, ...overrides };
}

function render(overrides: {
  summary?: SelectionSummary;
  hiddenCount?: number;
  softDeletedCount?: number;
  variantLabel?: string;
  disabled?: boolean;
} = {}): string {
  return renderToStaticMarkup(
    createElement(SelectionBar, {
      summary: overrides.summary ?? summary(),
      hiddenCount: overrides.hiddenCount ?? 0,
      softDeletedCount: overrides.softDeletedCount ?? 108,
      variantLabel: overrides.variantLabel ?? "国内版",
      disabled: overrides.disabled ?? false,
      onDeleteRow: () => {},
      onFilesOnly: () => {},
      onCleanSoftDeleted: () => {},
    }),
  );
}

/**
 * 取出包含指定文案的 `<button>` 开始标签，用于断言 disabled 只作用在该按钮上。
 *
 * 静态 markdown 里按钮文案是标签之后的第一段文本，所以「文案出现位置之前最近的 `<button`」
 * 就是它的开始标签 —— 比整段正则更稳，也不依赖属性顺序。
 */
function buttonTagOf(markup: string, text: string): string {
  const textIndex = markup.indexOf(text);
  expect(textIndex).toBeGreaterThan(-1);
  const openIndex = markup.lastIndexOf("<button", textIndex);
  const closeIndex = markup.indexOf(">", openIndex);
  return markup.slice(openIndex, closeIndex + 1);
}

describe("SelectionBar 统计文案", () => {
  it("已选 N 条 · 合计 X · 其中 K 条仅数据库行", () => {
    const markup = render();
    expect(markup).toContain("已选");
    expect(markup).toContain(">5</span>");
    expect(markup).toContain("合计");
    expect(markup).toContain("3.00 MB");
    expect(markup).toContain("其中 2 条仅数据库行");
  });

  it("没有 0 B 行时不出现「仅数据库行」这句话", () => {
    const markup = render({ summary: summary({ rowOnly: 0 }) });
    expect(markup).not.toContain("其中 0 条仅数据库行");
  });

  it("有已选但被筛掉的项时提示数量（选择不被清空）", () => {
    const markup = render({ hiddenCount: 3 });
    expect(markup).toContain("另有 3 条已选但不在当前筛选内");
  });

  it("选中存活会话时单独提示（确认框二次确认的前置）", () => {
    expect(render({ summary: summary({ liveCount: 2 }) })).toContain("其中 2 条是存活会话");
  });
});

describe("SelectionBar 两个语义分开的按钮", () => {
  it("两个按钮都在，且「清理全部已删除行」文案带档位与条数", () => {
    const markup = render();
    expect(markup).toContain("删除会话（含数据库行）");
    expect(markup).toContain("只清残留文件");
    expect(markup).toContain("清理全部已删除行（国内版 · 108）");
  });

  it("国际版档位文案跟着变（N 只代表当前档位）", () => {
    const markup = render({ variantLabel: "国际版", softDeletedCount: 7 });
    expect(markup).toContain("清理全部已删除行（国际版 · 7）");
    expect(markup).not.toContain("国内版");
  });

  it("选中项全是 0 B 行时「只清残留文件」禁用，删行仍可点", () => {
    const markup = render({ summary: summary({ rowOnly: 5, filesOnlyCount: 0 }) });
    // 只清残留文件禁用；删除会话（含数据库行）与清已删除行仍可点。
    expect((markup.match(/disabled=""/g) ?? []).length).toBe(1);
    expect(buttonTagOf(markup, "只清残留文件")).toContain('disabled=""');
    // 「删除会话（含数据库行）」这串字也出现在上一个按钮的 title 里，因此用删行按钮独有的 title 定位。
    expect(buttonTagOf(markup, "删除数据库行 + 全部资产")).not.toContain('disabled=""');
    expect(markup).toContain("没有可清理的残留文件");
  });

  it("写入中 / 客户端运行时整栏禁用三个按钮", () => {
    const markup = render({ disabled: true });
    expect((markup.match(/disabled=""/g) ?? []).length).toBe(3);
  });

  it("没有已删除行时「清理全部已删除行」禁用（N = 0）", () => {
    const markup = render({ softDeletedCount: 0 });
    expect(markup).toContain("清理全部已删除行（国内版 · 0）");
    expect((markup.match(/disabled=""/g) ?? []).length).toBe(1);
  });
});

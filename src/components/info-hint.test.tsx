import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { TooltipProvider } from "@/components/ui/tooltip";

import { hintLines, InfoHint } from "./info-hint";

describe("页头「口径说明」入口", () => {
  it("没有任何说明时不渲染入口（避免留下点不出东西的图标）", () => {
    expect(renderToStaticMarkup(<InfoHint lines={[null, undefined, "  "]} />)).toBe("");
  });

  it("有说明时渲染带无障碍名称的按钮，且图标不进入无障碍树", () => {
    // 与 `App.tsx` 同一层 Provider：Radix Tooltip 缺少 Provider 会直接抛错。
    const html = renderToStaticMarkup(
      <TooltipProvider>
        <InfoHint label="统计口径说明" lines={["第一段", "第二段"]} />
      </TooltipProvider>,
    );
    expect(html).toContain('aria-label="统计口径说明"');
    expect(html).toContain('type="button"');
    expect(html).toContain('aria-hidden="true"');
  });

  it("同一段文案重复传入时只保留一条（去重顺带保证 key 唯一）", () => {
    const lines = ["同一段文案", "同一段文案", "", "   "];
    // 浮层正文由 Radix 的 `Portal` 承载，服务端拿不到 container，即使强制 `open` 也不出现在
    // 静态渲染结果里；所以这里断言组件喂给浮层的那份列表（也就是 `key` 的来源）已经去重。
    expect(hintLines(lines)).toEqual(["同一段文案"]);
    // 重复文案不会让入口变成两个：页头仍然只有一个图标。
    const html = renderToStaticMarkup(
      <TooltipProvider>
        <InfoHint label="统计口径说明" lines={lines} />
      </TooltipProvider>,
    );
    expect(html.split('aria-label="统计口径说明"').length - 1).toBe(1);
  });

  it("命中区 24px、用负边距换回 16px 占位（不撑开页头行高）", () => {
    const html = renderToStaticMarkup(
      <TooltipProvider>
        <InfoHint label="统计口径说明" lines={["第一段"]} />
      </TooltipProvider>,
    );
    expect(html).toContain("size-6");
    expect(html).toContain("-m-1");
    // 图标视觉尺寸不变：放大的只有命中区，`size-3.5` 不能被顺手改成 size-4/5。
    expect(html).toContain("size-3.5");
    expect(html).not.toContain("size-4 ");
  });
});

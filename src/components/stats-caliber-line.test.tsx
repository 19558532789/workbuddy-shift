import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { TooltipProvider } from "@/components/ui/tooltip";

import { StatsCaliberLine } from "./stats-caliber-line";

/**
 * 为什么这组测试存在（而页面只能靠源码级断言守）：
 *
 * 页头这行原先内联在两个页面里，谁把它重新包回 `stats ? … : null` 都没有测试会红
 * ——页面本身要 store + effect + Radix 弹窗，node 环境挂不起来。抽成
 * `StatsCaliberLine` 之后，「行永远渲染、条件判断在调用方」变成了组件契约：
 * 纯展示、无 hook、无 store，套一层 `TooltipProvider`（Radix 缺 Provider 会直接抛错）
 * 就能 `renderToStaticMarkup`，于是「兜底态也只有一个入口、图标仍在」可以被真正断言。
 *
 * 注意浮层正文不在断言范围内：它由 Radix 的 `Portal` 承载，服务端拿不到 container，
 * 即使强制 `open` 也不会出现在静态渲染结果里（文案本身由 `header-notes.test.ts`、
 * `InfoHint` 的去重用例分别覆盖）。
 */
describe("页头口径行", () => {
  function render(text: string | null | undefined) {
    return renderToStaticMarkup(
      <TooltipProvider>
        <StatsCaliberLine text={text} lines={["第一段口径", null, "第二段口径"]} />
      </TooltipProvider>,
    );
  }

  it("有动态口径时渲染该文案，并保留唯一的口径说明入口", () => {
    const html = render("官方口径：2026-11-01 ~ 2026-11-30 · 明细上限 100 条/账号");
    expect(html).toContain("官方口径：2026-11-01 ~ 2026-11-30");
    expect(html.split('aria-label="统计口径说明"').length - 1).toBe(1);
    expect(html.split("<button").length - 1).toBe(1);
    // 有动态口径时不该出现兜底文案。
    expect(html).not.toContain(">口径说明<");
  });

  it("没有动态口径（取数失败 / 来源缺失）时退回兜底文案，图标仍然在", () => {
    // 这条是「行不依赖取数结果」的结构性锁：将来有人给这一行加条件分支，图标会消失，测试就红。
    const html = render(null);
    expect(html).toContain(">口径说明<");
    expect(html.split("<button").length - 1).toBe(1);
    expect(html).toContain('aria-label="统计口径说明"');
  });

  it("全空白字符串同样落到兜底文案（不是只判 null）", () => {
    expect(render("   ")).toContain(">口径说明<");
    expect(render("")).toContain(">口径说明<");
  });
});

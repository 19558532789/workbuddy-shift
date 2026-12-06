import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it, vi } from "vitest";

import { TooltipProvider } from "@/components/ui/tooltip";

/**
 * 把「读缓存」钉成确定的空结果，其余透传原实现。
 *
 * 用 `importOriginal` 而不是全量替身：页面以后 import 新的导出时，
 * 全量替身会因为缺键直接抛 "No … export is defined on the mock"。
 */
vi.mock("@/lib/stats-cache", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/stats-cache")>();
  return {
    ...actual,
    readCreditStatisticsCache: () => null,
    readCreditStatisticsCacheAt: () => null,
    readTokenStatisticsCache: () => ({ generatedAt: Date.now(), sources: [], accounts: [] }),
  };
});

const { default: CreditStatsPage } = await import("@/pages/credit-stats/index");
const { default: TokenStatsPage } = await import("@/pages/token-stats/index");

function renderPage(el: React.ReactElement): string {
  return renderToStaticMarkup(
    createElement(MemoryRouter, null, createElement(TooltipProvider, null, el)),
  );
}

/** 页头「口径说明」入口的个数。 */
function entryCount(html: string): number {
  return (html.match(/aria-label="统计口径说明"/g) ?? []).length;
}

/**
 * 页头那行必须与取数结果解耦：取数失败 / 来源缺失时，静态口径与被折叠的诊断
 * （月份退化说明、三段取数耗时）恰恰最需要能点开。
 *
 * 锁的是**行为**（入口还在不在、兜底文案出没出），不是源码形状：
 * 谁把 `<StatsCaliberLine/>` 重新包回 `stats ? … : null` / `source ? … : null`，这里就红。
 *
 * 为什么用整页渲染而不锁 `StatsCaliberLine` 本身：`stats-caliber-line.test.tsx` 只覆盖
 * 「组件自己不带条件」，管不到「调用方把组件藏起来」——那正是本轮修掉的 bug 的复发路径。
 * 也不需要 jsdom：页面首帧能在 `react-dom/server` 下渲染（effects 不执行，不发 IPC），
 * 与 `src/pages/accounts/index.test.ts` 同一套做法。
 */
describe("页头口径行：取数结果为空时仍然可点开", () => {
  it("积分页 stats===null：仍有且只有 1 个口径说明入口，并退回兜底文案", () => {
    const html = renderPage(createElement(CreditStatsPage));
    expect(entryCount(html)).toBe(1);
    expect(html).toContain(">口径说明<");
  });

  it("Token 页 source===undefined：仍有且只有 1 个口径说明入口，并退回兜底文案", () => {
    const html = renderPage(createElement(TokenStatsPage));
    expect(entryCount(html)).toBe(1);
    expect(html).toContain(">口径说明<");
  });
});

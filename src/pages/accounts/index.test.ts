import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import AccountsPage from "./index";

/**
 * 页面拆分后的最小渲染冒烟：初始 store 为空时必须能渲染空态，
 * 不因新增 hooks/组件的 props 或导入缺失在首屏崩溃。
 *
 * 走 `renderToStaticMarkup`（与现有 Vitest node 环境一致，不引入 jsdom）；
 * effects 不执行，因此不会发起真实请求。
 *
 * 2026-11-28 改版：「添加与迁移账号」标题面板已并入页头动作组（按钮文案自解释），
 * 断言随之改为「动作组仍可用 + 列表空态仍在」，不再校验已删除的面板标题。
 *
 * Q29：页面要读 `?focus=<accountId>`，用的是路由的 `useSearchParams`（演示站点走 HashRouter，
 * 查询串在 `#` 之后，自己读 `window.location.search` 会读空）。因此这里包一层
 * `MemoryRouter` 提供路由上下文 —— 与 `credit-stats/credit-failure.test.ts` 的做法一致，
 * 断言一条没删。
 *
 * @param entry 初始地址；带 `?focus=` 时用于验证「定位参数不会让首屏渲染崩」。
 * @returns 静态渲染出的 HTML。
 */
function render(entry = "/"): string {
  return renderToStaticMarkup(
    createElement(MemoryRouter, { initialEntries: [entry], children: createElement(AccountsPage) }),
  );
}

describe("账号页", () => {
  it("空账号时渲染标题、页头动作与空态", () => {
    const html = render();
    expect(html).toContain("账号管理");
    expect(html).toContain("OAuth 扫码添加");
    expect(html).toContain("暂无账号");
  });

  it("带 ?focus 参数时首屏照常渲染（定位在 effect 里做，不阻塞渲染）", () => {
    const html = render("/?focus=acc-does-not-exist");
    expect(html).toContain("账号管理");
    expect(html).toContain("暂无账号");
  });
});

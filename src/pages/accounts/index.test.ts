import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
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
 */
describe("账号页", () => {
  it("空账号时渲染标题、页头动作与空态", () => {
    const html = renderToStaticMarkup(createElement(AccountsPage));
    expect(html).toContain("账号管理");
    expect(html).toContain("OAuth 扫码添加");
    expect(html).toContain("暂无账号");
  });
});

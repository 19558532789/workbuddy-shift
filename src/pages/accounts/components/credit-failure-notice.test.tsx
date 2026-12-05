import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { AccountMeta } from "@/lib/types";
import type { CreditFailureState } from "@/stores/accounts";

import { CreditFailureBanner, creditFailureRows, creditFailureSummary } from "./credit-failure-notice";

/**
 * Q17：批量失败必须聚合成**一条**提示，而不是十几张卡片各自刷一条。
 *
 * 现场证据（问题清单）：十几个账号共用同一条网络，一次抖动让整页卡片同时出现
 * 红色英文错误，看起来像「账号集体掉登录」。这里锁三件事：
 * 1. 只收「真的失败」的账号，顺序跟随账号列表（横幅明细才能和卡片对上号）；
 * 2. 主文案报数量并区分「正在重试 / 需重新登录」，混合时两个数字都要给；
 * 3. 只有 1 个账号失败时不渲染横幅（那是个别情况，卡片提示已足够）。
 *
 * 渲染断言走 `renderToStaticMarkup`（与 `keepalive-notices.test.tsx` 同一范式，不引入
 * jsdom / testing-library）。横幅拆成纯展示的 `CreditFailureBanner({ rows })` 就是为了这里：
 * SSR 下 zustand 的 `getServerSnapshot` 读的是初始 state，`setState` 在静态渲染里不可见，
 * 明细只能由入参注入；store 装配层 `CreditFailureNotice` 只剩三行没有分支的胶水。
 */
describe("creditFailureRows：聚合明细的行选择", () => {
  const ACCOUNTS = [
    { id: "a", note: "账号甲", nickname: "nick-a" },
    { id: "b", note: "账号乙" },
    { id: "c", nickname: "nick-c" },
  ] as AccountMeta[];

  function failure(nextRetryAt: number, message = "网络连接失败，正在自动重试"): CreditFailureState {
    return { kind: nextRetryAt > 0 ? "network" : "unauthorized", message, detail: "raw", at: 1, attempts: 1, nextRetryAt };
  }

  it("只保留失败账号，顺序跟随账号列表（与卡片顺序一致）", () => {
    const rows = creditFailureRows(ACCOUNTS, { c: failure(0), a: failure(1_000) });
    expect(rows.map((row) => row.id)).toEqual(["a", "c"]);
  });

  it("账号名走全局唯一口径 displayName（备注优先于昵称）", () => {
    const rows = creditFailureRows(ACCOUNTS, { a: failure(1_000), c: failure(1_000) });
    expect(rows.map((row) => row.name)).toEqual(["账号甲", "nick-c"]);
  });

  it("明细行带归类文案与原文（原文只用于 title）", () => {
    const rows = creditFailureRows(ACCOUNTS, { b: failure(1_000, "服务暂时不可用，稍后重试") });
    expect(rows[0]).toMatchObject({ message: "服务暂时不可用，稍后重试", detail: "raw", retrying: true });
  });

  it("nextRetryAt 为 0（凭据失效）的行标记为「不再重试」", () => {
    expect(creditFailureRows(ACCOUNTS, { b: failure(0) })[0].retrying).toBe(false);
  });

  it("账号库里已经没有的 id 不进入横幅（删号后不能残留）", () => {
    expect(creditFailureRows(ACCOUNTS, { gone: failure(1_000) })).toEqual([]);
  });
});

describe("creditFailureSummary：一条横幅里的聚合计数", () => {
  function row(retrying: boolean) {
    return { id: "x", name: "账号", message: "m", detail: "d", retrying };
  }

  it("没有失败时为空白（横幅不渲染）", () => {
    expect(creditFailureSummary([])).toBe("");
  });

  it("全部可重试 → 报数量 + 正在重试", () => {
    expect(creditFailureSummary([row(true), row(true), row(true)])).toBe("3 个账号积分获取失败，正在重试");
  });

  it("全部凭据失效 → 报数量 + 需重新登录", () => {
    expect(creditFailureSummary([row(false), row(false)])).toBe("2 个账号积分获取失败，需重新登录");
  });

  it("混合时两个数字都给出（不能把需动手的账号含混成「正在重试」）", () => {
    expect(creditFailureSummary([row(true), row(true), row(false)])).toBe(
      "3 个账号积分获取失败：2 个正在重试，1 个需重新登录",
    );
  });
});

describe("CreditFailureBanner：单条聚合横幅", () => {
  function failure(nextRetryAt: number): CreditFailureState {
    return {
      kind: nextRetryAt > 0 ? "network" : "unauthorized",
      message: nextRetryAt > 0 ? "网络连接失败，正在自动重试" : "登录状态异常，需要重新登录",
      detail: "error sending request for url (https://www.example.com/v1/user/usage)",
      at: 1,
      attempts: 1,
      nextRetryAt,
    };
  }

  const ACCOUNTS = [
    { id: "a", note: "账号甲" },
    { id: "b", note: "账号乙" },
    { id: "c", note: "账号丙" },
  ] as AccountMeta[];

  /** 走「账号列表 + 失败表 → 行」的同一条装配路径，再交给横幅渲染。 */
  function render(failures: Record<string, CreditFailureState>): string {
    return renderToStaticMarkup(createElement(CreditFailureBanner, { rows: creditFailureRows(ACCOUNTS, failures) }));
  }

  it("只有一个账号失败 → 不渲染横幅（避免变成噪音）", () => {
    expect(render({ a: failure(1_000) })).toBe("");
  });

  it("两个及以上失败 → 一条横幅 + 可展开明细按钮", () => {
    const html = render({ a: failure(1_000), b: failure(1_000), c: failure(1_000) });

    expect(html).toContain("3 个账号积分获取失败，正在重试");
    expect(html).toContain("查看明细");
    // 默认收起：整页不该一进来就被明细撑高。
    expect(html).toContain('aria-expanded="false"');
    // 只此一条：页面级横幅没有多份。
    expect(html.split('data-credit-failure-notice="true"').length - 1).toBe(1);
  });

  it("主文案只有中文与数字，英文原文不进横幅正文（明细默认收起）", () => {
    const html = render({ a: failure(1_000), b: failure(0) });
    const visibleText = html.replace(/<[^>]*>/g, "");

    expect(visibleText).toContain("2 个账号积分获取失败：1 个正在重试，1 个需重新登录");
    // 收起状态下原文不屏显（展开后的明细行才用 `title` 带原文）。
    expect(visibleText).not.toContain("error sending request");
    expect(html).not.toContain("error sending request");
  });
});

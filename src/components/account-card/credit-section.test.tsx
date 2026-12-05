import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { creditBarTones } from "@/lib/credit-bar-palette";
import type { AccountMeta, CreditExpiry, CreditResource } from "@/lib/types";
import type { CreditFailureState } from "@/stores/accounts";

import {
  AccountCreditSection,
  CreditResourceRow,
  CreditSectionBody,
  creditFailureHint,
  creditFailureView,
} from "./credit-section";

/**
 * 账号卡片「到期」文字与积分条同档（R10-06 / issue #50）。
 *
 * 走 `renderToStaticMarkup`（与 `status-chips.test.ts` 同款，不引入 jsdom）：
 * 这一层测的是**接线**——`CreditResourceRow` 是否真的把 `expiryTextClass` 用在那行到期
 * 文字上，而不是只测纯函数。PR #47 的教训正是「纯函数改好了，组件还挂在旧口径上」。
 *
 * 组件内部自己取 `Date.now()`，所以这里的 resource 以**真实当前时刻**为基准构造；
 * 被测的判定窗口是 24 小时，用例给出的偏移都离边界足够远（恰好 24h 那一档用纯函数
 * 用例钉住，见 `formatters.test.ts`）。
 */

const HOUR_MS = 60 * 60 * 1000;
const DAY_MS = 24 * HOUR_MS;
const TONES = creditBarTones("theme");

it("账号需重登时，卡片正文优先显示真实续期拒绝原因", () => {
  const account: AccountMeta = {
    id: "fixture-account",
    uid: null,
    email: null,
    nickname: null,
    enterpriseName: null,
    expiresAt: null,
    refreshExpiresAt: null,
    refreshedAt: null,
    createdAt: null,
    needsRelogin: true,
    needsReloginReason: "续期被拒（code=12153）：refresh token revoked",
  };
  const html = renderToStaticMarkup(createElement(AccountCreditSection, {
    account,
    compact: false,
    credit: { ok: false, error: "登录已失效，需要重新登录" },
    creditLoading: true,
    name: "测试账号",
  }));

  expect(html).toContain(`需重新登录：${account.needsReloginReason}`);
  expect(html).not.toContain("登录已失效，需要重新登录");
  expect(html).not.toContain("积分查询中");
});

function resource(expireAt: number | null, expiringSoon = false, expired = false): CreditResource {
  return {
    packageCode: "pkg",
    packageName: "积分包",
    total: 100,
    remaining: 40,
    used: 60,
    status: 0,
    startAt: Date.now() - 24 * HOUR_MS,
    expireAt,
    expired,
    expiringSoon,
  };
}

function render(res: CreditResource): string {
  return renderToStaticMarkup(createElement(CreditResourceRow, { resource: res, compact: false }));
}

/** 到期文字节点的类名（第二个 `tabular-nums` 节点：第一个是左侧「N 积分」徽标）。 */
function expiryTextClassIn(html: string): string {
  const match = /whitespace-nowrap tabular-nums ([a-z-]+)/.exec(html);
  if (!match) throw new Error(`没有渲染到期文字节点：${html}`);
  return match[1];
}

/** 条形节点的颜色类名。 */
function barToneIn(html: string): string {
  const match = /class="h-full rounded-full ([^"]+)"/.exec(html);
  if (!match) throw new Error(`没有渲染积分条节点：${html}`);
  return match[1];
}

/** 条色档位 → 文字档位（与 `expiryTextClass` 的映射一致，这是本卡要守住的契约）。 */
function textTierOfBarTone(tone: string): string {
  if (tone === TONES.expired) return "text-danger";
  if (tone === TONES.expiringSoon) return "text-warning";
  return "text-muted-foreground";
}

describe("账号卡片积分行：到期文字与条形同档（#50）", () => {
  const cases: ReadonlyArray<{ label: string; resource: CreditResource; expected: string }> = [
    { label: "24h 内到期 → 条红字也红", resource: resource(Date.now() + 2 * HOUR_MS), expected: "text-danger" },
    {
      label: "7 天内到期（后端 expiringSoon）→ 条橙字也橙",
      resource: resource(Date.now() + 3 * DAY_MS, true),
      expected: "text-warning",
    },
    {
      label: "30 天后到期 → 条正常色、字正常色",
      resource: resource(Date.now() + 30 * DAY_MS),
      expected: "text-muted-foreground",
    },
    { label: "长期包（expireAt = null）→ 条正常色、字正常色", resource: resource(null), expected: "text-muted-foreground" },
    {
      label: "已到期（expireAt 在过去）→ 条红字也红",
      resource: resource(Date.now() - HOUR_MS, false, true),
      expected: "text-danger",
    },
  ];

  it.each(cases)("$label", ({ resource: res, expected }) => {
    const html = render(res);
    const barTone = barToneIn(html);
    const textClass = expiryTextClassIn(html);
    expect(textClass).toBe(expected);
    // 接线级断言：渲染出来的文字档位必须与同一行的条形档位一致。
    expect(textClass).toBe(textTierOfBarTone(barTone));
  });

  it("占位行不渲染任何档位类（保持隐形，不出现「条红字红」的空行）", () => {
    const html = renderToStaticMarkup(
      createElement(CreditResourceRow, { compact: false, placeholderLabel: "暂无其他积分包" }),
    );
    expect(html).toContain("invisible");
    expect(html).not.toContain("text-danger");
    expect(html).not.toContain("text-warning");
  });
});

/**
 * 刷新中「保留旧数值、先回来的先替换」。
 *
 * 2026-12-03：十几个账号并发采集，慢的要几十秒。以前 `creditLoading` 优先，
 * 一刷新就把整块换成「积分查询中…」，先回来的账号也跟着被遮住，整页像卡死。
 * 现在只有**首次加载（无任何数据）**才出骨架，手里有旧值就继续显示，
 * 只在时间戳旁打一个转圈。这一组锁住这个分支，防止改回 `creditLoading` 优先。
 */
describe("AccountCreditSection：刷新中保留已显示的数字", () => {
  const NAME = "测试账号";
  // 只用到 `isEnterprise` 与 `id`；账号对象来自后端，字段极多且与本用例无关，
  // 这里按最小可渲染形状构造（`name` 是组件 prop，不在 `AccountMeta` 上）。
  const ACCOUNT = { id: "acc-1", isEnterprise: false } as AccountMeta;

  function credit(): CreditExpiry {
    return {
      ok: true,
      accountId: "acc-1",
      totalCapacity: 1000,
      totalRemaining: 640,
      resources: [resource(Date.now() + 7 * DAY_MS)],
    };
  }

  function render(props: {
    credit?: CreditExpiry;
    creditLoading?: boolean;
    creditUpdatedAt?: number;
  }): string {
    return renderToStaticMarkup(
      createElement(AccountCreditSection, {
        account: ACCOUNT,
        compact: false,
        name: NAME,
        ...props,
      }),
    );
  }

  it("刷新中但已有旧数据 → 数字继续显示，不出现骨架文案", () => {
    const html = render({ credit: credit(), creditLoading: true, creditUpdatedAt: Date.now() });
    expect(html).not.toContain("积分查询中");
    expect(html).toContain("640");
  });

  it("刷新中且有旧数据 → 时间戳旁出现刷新指示", () => {
    const html = render({ credit: credit(), creditLoading: true, creditUpdatedAt: Date.now() });
    expect(html).toContain('aria-label="正在刷新积分"');
  });

  it("不在刷新时不出现刷新指示", () => {
    const html = render({ credit: credit(), creditLoading: false, creditUpdatedAt: Date.now() });
    expect(html).not.toContain('aria-label="正在刷新积分"');
  });

  it("首次加载（完全没有数据）仍然显示骨架文案", () => {
    const html = render({ credit: undefined, creditLoading: true });
    expect(html).toContain("积分查询中");
  });

  it("既没数据也不在刷新 → 等待文案，不是骨架", () => {
    const html = render({ credit: undefined, creditLoading: false });
    expect(html).toContain("等待积分数据");
    expect(html).not.toContain("积分查询中");
  });
});

/**
 * Q17：一次网络抖动不能让整块数字变成红色英文错误。
 *
 * 现场证据（问题清单）：卡片积分区出现 `error sending request for url (https://www.codeb…`，
 * 红色、被截断，十几张卡同时出现，用户误以为账号集体掉登录。
 * 这里锁住修好之后的三条展示口径：
 * 1. 有旧数据 + 本次失败 → **数字一个都不动**，只多一条中文提示；
 * 2. 没有旧数据 + 失败 → 显示归类后的中文，原文只进 `title`；
 * 3. 凭据失效 → 指向「重新登录」，不再说「正在重试」。
 *
 * 渲染走纯展示的 `CreditSectionBody`（`AccountCreditSection` 的装配层只是从 store 取
 * 本账号失败态再透传）：SSR 下 zustand 的 `getServerSnapshot` 读初始 state，`setState`
 * 在 `renderToStaticMarkup` 里不可见，失败态只能由入参注入。
 */
describe("CreditSectionBody：失败保留旧数字并分级提示（Q17）", () => {
  const ACCOUNT = { id: "acc-q17", isEnterprise: false } as AccountMeta;
  const NAME = "测试账号";
  const RAW = "error sending request for url (https://www.example.com/v1/user/usage)";

  function credit(): CreditExpiry {
    return {
      ok: true,
      accountId: ACCOUNT.id,
      totalCapacity: 1000,
      totalRemaining: 640,
      resources: [resource(Date.now() + 7 * DAY_MS)],
    };
  }

  function failure(kind: "network" | "unauthorized", nextRetryAt: number): CreditFailureState {
    return {
      kind,
      message: kind === "network" ? "网络连接失败，正在自动重试" : "登录状态异常，需要重新登录",
      detail: RAW,
      at: Date.now(),
      attempts: 1,
      nextRetryAt,
    };
  }

  function render(props: {
    credit?: CreditExpiry;
    creditLoading?: boolean;
    creditUpdatedAt?: number;
    failure?: CreditFailureState;
  }): string {
    return renderToStaticMarkup(
      createElement(CreditSectionBody, { account: ACCOUNT, compact: false, name: NAME, ...props }),
    );
  }

  it("有旧数据 + 本次失败 → 数字还在，只多一条中文提示", () => {
    const updatedAt = new Date(2026, 0, 1, 18, 33).getTime();

    const html = render({
      credit: credit(),
      creditUpdatedAt: updatedAt,
      failure: failure("network", updatedAt + 30_000),
    });

    // 数字与积分包还在。
    expect(html).toContain("640");
    expect(html).toContain("积分包");
    // 多出来的只有那条中文提示，且带「更新于 X」——旧数据不能让用户误以为是最新的。
    expect(html).toContain("更新于 18:33 · 本次刷新失败，正在重试");
    // 英文原文不上屏，只在 title 里可查。
    expect(html).not.toContain(">error sending request");
    expect(html).toContain(RAW);
  });

  it("有旧数据 + 本次失败 → 提示用 warning 色，不是红色大块", () => {
    const html = render({
      credit: credit(),
      creditUpdatedAt: Date.now(),
      failure: failure("network", Date.now() + 30_000),
    });

    expect(html).toContain("text-warning");
    // 数字本身不带 danger 色（红色只留给「凭据失效」与「需重新登录」）。
    expect(html).not.toContain("text-danger");
  });

  it("没有旧数据 + 网络失败 → 中文结论，不出现 reqwest 原文与 URL", () => {
    const html = render({
      credit: undefined,
      creditLoading: false,
      failure: failure("network", Date.now() + 30_000),
    });
    // 去掉标签后的可见文本：原文与 URL 只允许出现在 `title` 属性里，不允许上屏。
    const visibleText = html.replace(/<[^>]*>/g, "");

    expect(visibleText).toContain("网络连接失败，正在自动重试");
    expect(visibleText).not.toContain("error sending request");
    expect(visibleText).not.toContain("https://");
    expect(visibleText).not.toContain("等待积分数据");
    // 排障需要原文时仍可 hover 到：它被搬进 `title`，不是被丢掉了。
    expect(html).toContain(`title="${RAW}"`);
  });

  it("没有旧数据 + 凭据失效 → 「登录状态异常，需要重新登录」，用 danger 色", () => {
    const html = render({ credit: undefined, creditLoading: false, failure: failure("unauthorized", 0) });

    expect(html).toContain("登录状态异常，需要重新登录");
    expect(html).toContain("text-danger");
    expect(html).not.toContain("正在重试");
  });

  it("有旧数据 + 凭据失效 → 数字还在，提示指向重新登录而不是「正在重试」", () => {
    const html = render({
      credit: credit(),
      creditUpdatedAt: Date.now(),
      failure: failure("unauthorized", 0),
    });

    expect(html).toContain("640");
    expect(html).toContain("登录状态异常，需要重新登录");
    expect(html).not.toContain("正在重试");
  });

  it("刷新中 + 失败：转圈、数字、提示三者同时存在（互不取代）", () => {
    const html = render({
      credit: credit(),
      creditLoading: true,
      creditUpdatedAt: Date.now(),
      failure: failure("network", Date.now() + 30_000),
    });

    expect(html).toContain('aria-label="正在刷新积分"');
    expect(html).toContain("640");
    expect(html).toContain("本次刷新失败，正在重试");
    expect(html).not.toContain("积分查询中");
  });

  it("没有任何失败记录时不出现失败提示", () => {
    const html = render({ credit: credit(), creditUpdatedAt: Date.now() });
    expect(html).not.toContain("本次刷新失败");
    expect(html).not.toContain("正在自动重试");
  });
});

describe("creditFailureView / creditFailureHint：展示口径的纯函数", () => {
  it("store 里的失败态优先，凭据失效标记为 danger 且不再重试", () => {
    const view = creditFailureView(
      { kind: "unauthorized", message: "登录状态异常，需要重新登录", detail: "raw", at: 1, attempts: 1, nextRetryAt: 0 },
      undefined,
    );
    expect(view).toMatchObject({ danger: true, retrying: false, message: "登录状态异常，需要重新登录" });
  });

  it("历史入参（credit.ok === false）也会被即时归类，不用等 store", () => {
    const view = creditFailureView(undefined, { ok: false, error: "error sending request for url (https://example.com)" });
    expect(view).toMatchObject({ danger: false, retrying: true, message: "网络连接失败，正在自动重试" });
    expect(view?.detail).toContain("error sending request");
  });

  it("成功数据 + 无失败 → 没有任何失败视图", () => {
    expect(creditFailureView(undefined, { ok: true, totalRemaining: 1 })).toBeUndefined();
  });

  it("提示文案总是带「更新于 X」，避免旧数字被当成最新值", () => {
    const updatedAt = new Date(2026, 0, 1, 9, 5).getTime();
    const view = { message: "网络连接失败，正在自动重试", detail: "", danger: false, retrying: true };
    expect(creditFailureHint(view, updatedAt)).toBe("更新于 09:05 · 本次刷新失败，正在重试");
  });

  it("没有时间戳时退化成「上次数据可能已过期」，不显示「更新于 —」", () => {
    const view = { message: "暂时无法获取积分", detail: "", danger: false, retrying: true };
    expect(creditFailureHint(view, undefined)).toBe("上次数据可能已过期 · 本次刷新失败，正在重试");
  });
});

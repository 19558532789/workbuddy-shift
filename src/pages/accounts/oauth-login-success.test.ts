import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";

/**
 * Q27：「重新登录成功后卡片立刻变正常，不需要用户再点一次全量刷新」。
 *
 * 这一组测试钉住三条曾经缺位的因果链：
 * 1. 重登成功 → **账号库被重新读取**（`get_accounts` 再次发出）。卡片上的
 *    「需重新登录 / 登录已失效」、续期时间、过期时间全部来自这份 DTO；
 * 2. 重登成功 → **这个账号的积分被复查一次**（`get_credit_expiry` 再发一条）。上一代凭据
 *    留下的 401（「登录状态异常，需要重新登录」）`retryable = false`，自动重试永远不会来；
 * 3. 上述两件事**不**依赖签到、也不整库强刷积分——登录与「今天签过了吗」没有因果关系。
 *
 * 依赖全部注入，`reloadAccounts` / `refreshAccountCredits` / `forgetCreditFailure` 用
 * **真实的** store 入口，因此「`get_accounts` / `get_credit_expiry` 到底有没有再发一次」
 * 是真的被验证的，而不是断言一个替身被调用。
 *
 * 环境说明：本仓库的 Vitest 是 node 环境（无 jsdom），effects 不执行，所以
 * `OAuthLoginDialog` 内部「轮询拿到 result → 调 `onLoggedIn`」这一跳只能由真实运行覆盖
 * （见回传里的实机/未覆盖项），这里覆盖的是回调之后账号页的全部行为。
 */
const mocks = vi.hoisted(() => ({
  getStatus: vi.fn(),
  getAccounts: vi.fn(),
  getCreditExpiry: vi.fn(),
  deleteAccount: vi.fn(),
  importLocal: vi.fn(),
  checkin: vi.fn(),
  checkinAll: vi.fn(),
  refreshAccountToken: vi.fn(),
  asError: vi.fn((cause: unknown) => (cause instanceof Error ? cause.message : String(cause))),
  invalidateCreditStatisticsCache: vi.fn(),
}));

vi.mock("@/lib/api", () => ({
  getStatus: mocks.getStatus,
  getAccounts: mocks.getAccounts,
  getCreditExpiry: mocks.getCreditExpiry,
  deleteAccount: mocks.deleteAccount,
  importLocal: mocks.importLocal,
  checkin: mocks.checkin,
  checkinAll: mocks.checkinAll,
  refreshAccountToken: mocks.refreshAccountToken,
  asError: mocks.asError,
}));

vi.mock("@/lib/stats-cache", () => ({
  invalidateCreditStatisticsCache: mocks.invalidateCreditStatisticsCache,
}));

import { CreditSectionBody } from "@/components/account-card/credit-section";
import type { AccountMeta } from "@/lib/types";
import { useAccountsStore, type CreditFailureState } from "@/stores/accounts";

import { applyOAuthLoginSuccess, RELOGIN_SUCCESS_TITLE } from "./oauth-login-success";

const HOUR = 3_600_000;

/** 重登**之前**的账号快照：凭据已死，卡片会渲染红字。 */
export function staleAccount(overrides: Partial<AccountMeta> = {}): AccountMeta {
  return {
    id: "acc-1",
    uid: "uid-1",
    email: "user@example.com",
    nickname: "测试账号",
    enterpriseName: null,
    expiresAt: null,
    refreshExpiresAt: null,
    // 66 小时没续期：正是用户截图里那条「已 66 小时未续期」的来源。
    refreshedAt: Date.now() - 66 * HOUR,
    createdAt: Date.now() - 100 * HOUR,
    needsRelogin: true,
    needsReloginReason: "登录已失效，需要重新登录",
    ...overrides,
  };
}

/** 重登**之后**后端给出的账号快照：标记已清、凭据是新的。 */
export function freshAccount(): AccountMeta {
  return staleAccount({ needsRelogin: false, needsReloginReason: null, refreshedAt: Date.now() });
}

/** 上一代凭据留下的积分失败记录（kind=unauthorized → 不自动重试）。 */
export const STALE_FAILURE: CreditFailureState = {
  kind: "unauthorized",
  message: "登录状态异常，需要重新登录",
  detail: "登录已失效，需要重新登录",
  at: Date.now() - 66 * HOUR,
  attempts: 3,
  nextRetryAt: 0,
};

/** 断言「卡片此刻渲染的是红字」/「已经不渲染红字」。 */
export function cardHtml(account: AccountMeta, failure?: CreditFailureState): string {
  return renderToStaticMarkup(
    createElement(CreditSectionBody, {
      account,
      compact: false,
      name: "测试账号",
      failure,
    }),
  );
}

/** 账号页控制器的真实装配（与 `use-accounts-page` 里 `credentialRefreshEffects` 同源）。 */
export function storeEffects() {
  return {
    reloadAccounts: () => useAccountsStore.getState().fetchAll(),
    refreshAccountCredits: (accountId: string) =>
      useAccountsStore.getState().refreshCredits([accountId]),
    forgetCreditFailure: (accountId: string) =>
      useAccountsStore.getState().forgetCreditFailure(accountId),
  };
}

beforeEach(() => {
  vi.clearAllMocks();
  useAccountsStore.setState({
    accounts: [staleAccount()],
    variant: "cn",
    status: null,
    loading: false,
    error: null,
    creditMap: {},
    creditLoadingMap: {},
    creditUpdatedAtMap: {},
    creditFailureMap: { "acc-1": STALE_FAILURE },
    refreshingCredits: false,
    lastCreditRefreshAt: 0,
  });
  mocks.getStatus.mockResolvedValue({ current: null, running: false, appPath: "" });
  mocks.getAccounts.mockResolvedValue({ accounts: [freshAccount()] });
  mocks.getCreditExpiry.mockResolvedValue({ ok: true, accountId: "acc-1", totalRemaining: 100 });
});

describe("登录成功后的账号页收尾（Q27）", () => {
  it("原位重登成功：重读账号库、复查该账号积分、收起弹窗并提示", async () => {
    const closeRelogin = vi.fn();
    const notify = vi.fn();
    const getAccountsBefore = mocks.getAccounts.mock.calls.length;
    const getCreditBefore = mocks.getCreditExpiry.mock.calls.length;

    await applyOAuthLoginSuccess(
      { account: freshAccount(), relogin: true },
      { ...storeEffects(), closeRelogin, notify },
    );

    // 1) 账号库被重新读取（修复前这一步要用户点「刷新全部账号积分并签到」才会发生）。
    expect(mocks.getAccounts.mock.calls.length).toBe(getAccountsBefore + 1);
    expect(useAccountsStore.getState().accounts[0].needsRelogin).toBe(false);

    // 2) 这个账号的积分被复查一次（新凭据下的真实结论），旧失败记录随之清掉。
    expect(mocks.getCreditExpiry.mock.calls.length).toBe(getCreditBefore + 1);
    const lastCreditCall = mocks.getCreditExpiry.mock.calls[getCreditBefore];
    expect(lastCreditCall[0]).toBe("acc-1");
    expect(useAccountsStore.getState().creditFailureMap["acc-1"]).toBeUndefined();

    // 3) 弹窗目标已清 + 用户拿到明确提示，不是静默。
    expect(closeRelogin).toHaveBeenCalledTimes(1);
    expect(notify).toHaveBeenCalledTimes(1);
    expect(notify.mock.calls[0][0]).toMatchObject({ level: "success", title: RELOGIN_SUCCESS_TITLE });
    expect(notify.mock.calls[0][0].description).toContain("测试账号");

    // 4) 这条链路里没有任何签到请求，也没有整库积分强刷（只查了这一个账号）。
    expect(mocks.checkinAll).not.toHaveBeenCalled();
    expect(mocks.checkin).not.toHaveBeenCalled();
    expect(mocks.refreshAccountToken).not.toHaveBeenCalled();
    expect(mocks.getCreditExpiry.mock.calls.length).toBe(getCreditBefore + 1);
  });

  it("提示先于刷新上屏：用户不用等网络往返就能看到「已重新登录」", async () => {
    const order: string[] = [];
    await applyOAuthLoginSuccess(
      { account: freshAccount(), relogin: true },
      {
        reloadAccounts: async () => {
          order.push("reload");
        },
        refreshAccountCredits: async () => {
          order.push("credits");
        },
        forgetCreditFailure: () => order.push("forget"),
        closeRelogin: () => order.push("close"),
        notify: () => order.push("notify"),
      },
    );
    expect(order).toEqual(["close", "notify", "forget", "reload", "credits"]);
  });

  it("添加账号走同一出口：重读账号库 + 复查积分，但不关弹窗、不弹重登提示", async () => {
    const closeRelogin = vi.fn();
    const notify = vi.fn();
    const getAccountsBefore = mocks.getAccounts.mock.calls.length;

    // 按 uid 合并时新凭据会覆盖已有记录，旧失败记录同样属于上一代凭据。
    await applyOAuthLoginSuccess(
      { account: freshAccount(), relogin: false },
      { ...storeEffects(), closeRelogin, notify },
    );

    expect(mocks.getAccounts.mock.calls.length).toBe(getAccountsBefore + 1);
    expect(useAccountsStore.getState().creditFailureMap["acc-1"]).toBeUndefined();
    // 弹窗自己的「已采集账号」已经说明了结果，不再叠加一条重登提示。
    expect(closeRelogin).not.toHaveBeenCalled();
    expect(notify).not.toHaveBeenCalled();
    expect(mocks.checkinAll).not.toHaveBeenCalled();
  });

  it("卡片：拿到重登后的新快照就不再显示「登录已失效」，旧快照仍会显示（对照）", async () => {
    // 对照 1：重登前的那份快照 → 卡片渲染「需重新登录：登录已失效，需要重新登录」。
    expect(cardHtml(staleAccount(), STALE_FAILURE)).toContain(
      "需重新登录：登录已失效，需要重新登录",
    );
    // 对照 2：即使标记已清，上一代凭据留下的失败记录仍在 → 卡片继续显示
    // 「登录状态异常，需要重新登录」（用户截图里那条红字的真实来源）。
    expect(
      cardHtml(staleAccount({ needsRelogin: false, needsReloginReason: null }), STALE_FAILURE),
    ).toContain("登录状态异常，需要重新登录");

    await applyOAuthLoginSuccess(
      { account: freshAccount(), relogin: true },
      { ...storeEffects(), closeRelogin: () => {}, notify: () => {} },
    );

    // 重登后：账号库是新的（needsRelogin=false），积分已复查成功、失败记录已清 → 卡片正常。
    const state = useAccountsStore.getState();
    const after = cardHtml(state.accounts[0], state.creditFailureMap["acc-1"]);
    expect(after).not.toContain("需重新登录");
    expect(after).not.toContain("登录状态异常");
    expect(after).not.toContain("登录已失效");
  });

  it("积分复查失败时如实留下新的失败记录（不粉饰）", async () => {
    mocks.getCreditExpiry.mockResolvedValue({ ok: false, error: "请求过于频繁" });
    await applyOAuthLoginSuccess(
      { account: freshAccount(), relogin: true },
      { ...storeEffects(), closeRelogin: () => {}, notify: () => {} },
    );
    const failure = useAccountsStore.getState().creditFailureMap["acc-1"];
    expect(failure?.kind).toBe("rate_limited");
  });
});

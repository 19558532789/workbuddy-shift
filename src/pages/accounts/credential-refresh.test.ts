import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";

/**
 * Q27（第二个入口）：单账号「立即续期」成功后也要让卡片当场转正常。
 *
 * 用户的实测是「点了立即续期，弹了绿色结果，卡片还是红字『登录状态异常，需要重新登录』，
 * 徽标还是『已 66 小时未续期』，得点一次全量刷新才好」。链路是三段：
 * 1. 后端换到新凭据（这一步本来就有）；
 * 2. `onRefresh` 重读账号库（HEAD 本来就有 —— `fetchAll()`）；
 * 3. **这个账号的积分没有复查** → `creditFailureMap` 里那条 401（`retryable = false`，
 *    自动重试永远不会来）继续驱动卡片红字，直到定时轮询或手动全量刷新。
 *
 * 本文件覆盖第 3 段与它的闸门 `refreshWroteCredentials`：只有真的换到凭据的形态才补这一发，
 * `kept_plaintext` / `skipped_encrypted` 等「一个请求都没发」的形态绝不能去查积分
 * （拿旧 token 查只会再吃一次 401）。
 */
const mocks = vi.hoisted(() => ({
  getStatus: vi.fn(),
  getAccounts: vi.fn(),
  getCreditExpiry: vi.fn(),
  deleteAccount: vi.fn(),
  importLocal: vi.fn(),
  checkin: vi.fn(),
  checkinAll: vi.fn(),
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
  asError: mocks.asError,
}));

vi.mock("@/lib/stats-cache", () => ({
  invalidateCreditStatisticsCache: mocks.invalidateCreditStatisticsCache,
}));

import { CreditSectionBody } from "@/components/account-card/credit-section";
import type { AccountMeta, CreditExpiry } from "@/lib/types";
import { useAccountsStore, type CreditFailureState } from "@/stores/accounts";

import { refreshAfterCredentialWrite, refreshWroteCredentials } from "./credential-refresh";

const HOUR = 3_600_000;

function account(overrides: Partial<AccountMeta> = {}): AccountMeta {
  return {
    id: "acc-1",
    uid: "uid-1",
    email: "user@example.com",
    nickname: "测试账号",
    enterpriseName: null,
    expiresAt: null,
    refreshExpiresAt: null,
    refreshedAt: Date.now() - 66 * HOUR,
    createdAt: Date.now() - 100 * HOUR,
    needsRelogin: false,
    needsReloginReason: null,
    ...overrides,
  };
}

/** 上一代凭据留下的积分失败记录（kind=unauthorized → 不自动重试）。 */
const STALE_FAILURE: CreditFailureState = {
  kind: "unauthorized",
  message: "登录状态异常，需要重新登录",
  detail: "登录已失效，需要重新登录",
  at: Date.now() - 66 * HOUR,
  attempts: 3,
  nextRetryAt: 0,
};

function cardHtml(
  target: AccountMeta,
  failure?: CreditFailureState,
  credit?: CreditExpiry,
): string {
  return renderToStaticMarkup(
    createElement(CreditSectionBody, {
      account: target,
      compact: false,
      name: "测试账号",
      failure,
      credit,
    }),
  );
}

/** 账号页控制器里 `credentialRefreshEffects` 的真实装配（hook 侧只有这一份）。 */
function storeEffects() {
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
    accounts: [account()],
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
  mocks.getAccounts.mockResolvedValue({ accounts: [account({ refreshedAt: Date.now() })] });
  mocks.getCreditExpiry.mockResolvedValue({ ok: true, accountId: "acc-1", totalRemaining: 888 });
});

describe("refreshWroteCredentials：哪些续期形态才值得复查积分", () => {
  it.each(["refreshed", "adopted"])("%s → 真的换了凭据", (outcome) => {
    expect(refreshWroteCredentials({ refreshOutcome: outcome })).toBe(true);
  });

  it("refreshOutcome 缺省（旧后端）按「已续期」处理，与 refreshResultToast 的旧宿主分支一致", () => {
    expect(refreshWroteCredentials({})).toBe(true);
  });

  it.each([
    "kept_plaintext",
    "skipped_encrypted",
    "skipped_at_rest",
    "skipped_live_unreadable",
    "skipped_credential_lock",
    "persist_failed",
    "active_client",
  ])("%s → 凭据没换（或没落盘），不能去查积分", (outcome) => {
    expect(refreshWroteCredentials({ refreshOutcome: outcome })).toBe(false);
  });
});

describe("单账号「立即续期」成功后的收尾（Q27）", () => {
  it("重读账号库 + 复查该账号积分，失败记录被清掉、卡片不再渲染「登录状态异常」", async () => {
    // 对照：续期前卡片是红字。
    expect(cardHtml(account(), STALE_FAILURE)).toContain("登录状态异常，需要重新登录");

    const getAccountsBefore = mocks.getAccounts.mock.calls.length;
    await refreshAfterCredentialWrite("acc-1", storeEffects());

    expect(mocks.getAccounts.mock.calls.length).toBe(getAccountsBefore + 1);
    expect(mocks.getCreditExpiry).toHaveBeenCalledTimes(1);
    expect(mocks.getCreditExpiry.mock.calls[0][0]).toBe("acc-1");

    const state = useAccountsStore.getState();
    expect(state.creditFailureMap["acc-1"]).toBeUndefined();
    expect(state.creditMap["acc-1"]).toMatchObject({ ok: true, totalRemaining: 888 });
    // 卡片此刻渲染的是余额，不是红字（`credit` 与 `creditUpdatedAt` 与网格同源）。
    const html = cardHtml(
      state.accounts[0],
      state.creditFailureMap["acc-1"],
      state.creditMap["acc-1"],
    );
    expect(html).not.toContain("登录状态异常");
    expect(html).toContain("888");
  });

  it("签到与整库刷新都不碰：只查了这一个账号的积分", async () => {
    await refreshAfterCredentialWrite("acc-1", storeEffects());
    expect(mocks.checkinAll).not.toHaveBeenCalled();
    expect(mocks.checkin).not.toHaveBeenCalled();
    expect(mocks.getCreditExpiry).toHaveBeenCalledTimes(1);
  });

  it("凭据没换的形态（kept_plaintext）只重读元数据：一条积分请求都不发", async () => {
    // 这就是 `onRefresh` 的另一支：`fetchAll()` 单独跑，不调 refreshAfterCredentialWrite。
    expect(refreshWroteCredentials({ refreshOutcome: "kept_plaintext" })).toBe(false);
    await useAccountsStore.getState().fetchAll();
    expect(mocks.getAccounts).toHaveBeenCalledTimes(1);
    expect(mocks.getCreditExpiry).not.toHaveBeenCalled();
    // 失败记录保持原样（本次并没有换到可用的新凭据）。
    expect(useAccountsStore.getState().creditFailureMap["acc-1"]).toBeDefined();
  });

  it("顺序：先清旧失败记录，再重读账号库，最后复查积分（红字不会在中间闪一下）", async () => {
    const order: string[] = [];
    await refreshAfterCredentialWrite("acc-1", {
      reloadAccounts: async () => {
        order.push("reload");
      },
      refreshAccountCredits: async () => {
        order.push("credits");
      },
      forgetCreditFailure: () => order.push("forget"),
    });
    expect(order).toEqual(["forget", "reload", "credits"]);
  });
});

describe("旧快照对照：为什么必须复查积分", () => {
  it("不清失败记录时，卡片会一直显示「登录状态异常，需要重新登录」", () => {
    const before = cardHtml(account(), STALE_FAILURE);
    const after = cardHtml(account(), undefined);
    expect(before).toContain("登录状态异常，需要重新登录");
    expect(after).not.toContain("登录状态异常");
  });
});

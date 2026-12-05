import { REFRESH_OUTCOME } from "@/lib/refresh-result";
import type { AccountMeta } from "@/lib/types";

/**
 * 「凭据真的换了」之后必须补的刷新（Q27）。
 *
 * # 为什么需要这个模块
 *
 * 写回新凭据这件事发生在后端（OAuth 扫码写回 / 立即续期换 token），前端的 `AccountMeta`
 * 是**快照**：不重读，卡片就继续按旧快照渲染 —— 表现为「提示说成功了，卡片还挂着
 * 「登录状态异常，需要重新登录」和「已 N 小时未续期」，直到用户手动点一次全量刷新」。
 * 两个入口（`OAuthLoginDialog` 的登录成功、卡片菜单的「立即续期」）根因相同，
 * 因此这里只写**一份**实现，由账号页控制器注入依赖。
 *
 * # 刷新两件事，顺序有意义
 *
 * 1. `forgetCreditFailure`：上一代凭据留下的失败记录（401 / `login_expired` →
 *    「登录状态异常，需要重新登录」，`nextRetryAt = 0` 即不再自动重试）描述的是一个
 *    已经不存在的凭据。不先丢掉，卡片会在「重取积分」回来之前继续显示那条红字；
 * 2. `reloadAccounts`：重读账号库与状态。`needsRelogin` / `needsReloginReason` /
 *    `refreshedAt` / `refreshFailureReason` 全在这份 DTO 里；
 * 3. `refreshAccountCredits`：**只重取这一个账号**的积分。凭据换了但积分不复查，那条
 *    401 失败记录会一直挂着（它 `retryable = false`，自动重试永远不会来）。
 *
 * 刻意不做的事：不触发签到（登录 / 续期与「今天签过了吗」没有因果关系，顺手做等于替
 * 用户改了账号状态），也不整库强刷积分（十几个账号的请求不值得为一个账号换 token 打一遍）。
 */

/** {@link refreshAfterCredentialWrite} 需要的副作用；账号页用既有的 store 入口装配。 */
export interface CredentialRefreshEffects {
  /** 重读账号库与状态：必须是页面既有的加载入口（`useAccountsStore.fetchAll`）。 */
  reloadAccounts: () => Promise<void> | void;
  /** 只重取**这一个**账号的积分（`useAccountsStore.refreshCredits([id])`）。 */
  refreshAccountCredits: (accountId: string) => Promise<void> | void;
  /** 丢掉该账号上一代凭据留下的积分失败记录。 */
  forgetCreditFailure: (accountId: string) => void;
}

/**
 * 本次「立即续期」是否真的换到了可用凭据（Q8 词表）。
 *
 * 只有 `refreshed` / `adopted` 两支后端**确实**打过接口或采用了新凭据；
 * `kept_plaintext` / `skipped_encrypted` / `skipped_at_rest` / `active_client` /
 * `skipped_live_unreadable` / `skipped_credential_lock` 是「一个请求都没发、账号库
 * 一个字节都没改」；`persist_failed` 拿到了新凭据但没落盘（账号库里还是旧 token，
 * 拿它去查积分只会再吃一次 401）。这些一律**不**触发积分复取。
 *
 * `refreshOutcome` 缺省 = 旧后端（没有该字段）：按改造前的口径当成「已续期」处理，
 * 与 `refreshResultToast` 的旧宿主分支保持一致 —— 否则「升级前端、没升级 core」的用户
 * 会失去这条自动复取。
 */
export function refreshWroteCredentials(meta: Pick<AccountMeta, "refreshOutcome">): boolean {
  switch (meta.refreshOutcome) {
    case undefined:
    case REFRESH_OUTCOME.refreshed:
    case REFRESH_OUTCOME.adopted:
      return true;
    default:
      return false;
  }
}

/**
 * 凭据写回后的统一收尾（重登成功 / 单账号续期成功共用同一个入口）。
 *
 * 见文件头的三步顺序；返回的 Promise 完成时账号库、状态与这个账号的积分都已换新。
 */
export async function refreshAfterCredentialWrite(
  accountId: string,
  effects: CredentialRefreshEffects,
): Promise<void> {
  effects.forgetCreditFailure(accountId);
  await effects.reloadAccounts();
  await effects.refreshAccountCredits(accountId);
}

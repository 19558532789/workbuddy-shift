import { displayName } from "@/lib/account-display";
import type { OAuthLoggedInReport } from "@/components/oauth-login-dialog";

import { refreshAfterCredentialWrite, type CredentialRefreshEffects } from "./credential-refresh";

/**
 * 登录成功之后账号页要做的三件事（Q27）。
 *
 * # 为什么单独一个模块
 *
 * 「登录成了」与「页面看起来正常了」之间以前隔着用户的一次手动点击：`OAuthLoginDialog`
 * 只把弹窗关掉（`onOpenChange(false)`），页面不知道要重新取账号数据，于是卡片继续渲染
 * 旧快照（`needsRelogin` / 旧 `refreshedAt` / 上一代凭据留下的积分失败记录），用户必须点
 * 「刷新全部账号积分并签到」才看到正常状态。
 *
 * 这里把「登录成功后该刷新什么、该清什么、该说什么」写成纯函数：deps 全部注入，
 * 因此可以在 node 环境下直接跑单测（本仓库没有 jsdom），也保证 hook 侧只剩装配。
 *
 * 刷新本体**不在这里另写一份**：与单账号「立即续期」成功后的收尾共用
 * {@link refreshAfterCredentialWrite}（同根因，一个入口），本模块只额外负责
 * 「收起重登弹窗」与「给用户一条『已重新登录』」这两件页面级的事。
 */

/** 成功提示（level 固定 success：登录成功不存在「半成功」这一档）。 */
export interface OAuthLoginNotice {
  level: "success";
  title: string;
  description: string;
}

/** 账号页注入给 {@link applyOAuthLoginSuccess} 的副作用。 */
export interface OAuthLoginSuccessEffects extends CredentialRefreshEffects {
  /** 清掉「重新登录」弹窗目标（重登成功后弹窗应当自己收起，不必再点「完成」）。 */
  closeRelogin: () => void;
  /** 上屏一条提示（复用页面既有的 toast 通道）。 */
  notify: (notice: OAuthLoginNotice) => void;
}

/** 重登成功提示的标题（单测与 emit 共用，避免两处文案漂移）。 */
export const RELOGIN_SUCCESS_TITLE = "已重新登录";

/**
 * 重登成功的提示文案。
 *
 * 必须点出「凭据已更新」而不是只说「成功」：用户点重登的动机是「卡片说我要重新登录」，
 * 他要看到的结论是「那条红字该消失了」。副标题里也顺带说明卡片正在同步，避免用户在
 * 账号库重读回来之前的一瞬看到旧红字又以为没生效。
 */
export function reloginSuccessNotice(account: OAuthLoggedInReport["account"]): OAuthLoginNotice {
  return {
    level: "success",
    title: RELOGIN_SUCCESS_TITLE,
    description: `已更新「${displayName(account)}」的登录凭据，卡片状态正在同步。`,
  };
}

/**
 * 登录成功后的统一收尾：重登则先收起弹窗并提示，然后复用凭据写回后的那套刷新。
 *
 * 顺序有意义：用户的即时反馈（关弹窗 + toast）是同步的，**不**等网络往返——
 * 刷新（重读账号库 → 重取该账号积分）在提示之后紧接着做，见
 * {@link refreshAfterCredentialWrite} 的三步顺序说明。
 *
 * 添加账号（`relogin === false`）同样走刷新：按 uid 合并时新凭据会覆盖**已有**记录
 * （同 uid 重新添加等价于一次重登），那条旧失败记录同样属于上一代凭据。
 * 但此时不关弹窗、不弹提示——弹窗自己的「已采集账号」已经说明了结果。
 */
export async function applyOAuthLoginSuccess(
  report: OAuthLoggedInReport,
  effects: OAuthLoginSuccessEffects,
): Promise<void> {
  if (report.relogin) {
    effects.closeRelogin();
    effects.notify(reloginSuccessNotice(report.account));
  }
  await refreshAfterCredentialWrite(report.account.id, effects);
}

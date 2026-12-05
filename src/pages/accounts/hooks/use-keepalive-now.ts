import { useCallback, useState } from "react";

import * as api from "@/lib/api";
import type { AccountMeta, WbVariant } from "@/lib/types";
import { useAccountsStore } from "@/stores/accounts";

import {
  EMPTY_KEEPALIVE_NOW_STATE,
  runKeepaliveNowAttempt,
  type KeepaliveNowState,
} from "../keepalive-now-result";

/**
 * 账号页「续期」按钮的控制器：二次确认框开关 + 结果面板状态 + 四个动作。
 *
 * 为什么按钮本身不发请求：手动续期会**真的**改写每个账号的凭据（串行打上游 +
 * 写账号库），一次误点就可能让整库账号的 refresh token 集体轮换，且无法撤销。
 * 所以点按钮只开确认框，真正的请求只挂在确认框的「开始」上（与「每日活跃」同一套交互）。
 *
 * 结果**不进 toast**（Q13）：一轮最多十几行结论，toast 会折叠并自动消失，用户核对不了。
 * 结论常驻在工具栏下方的面板里，直到用户关闭或下一轮开始。
 */
export interface KeepaliveNowController {
  /** 进行中 / 最近结果 / 最近失败原因。 */
  state: KeepaliveNowState;
  /** 二次确认框是否打开。 */
  confirmOpen: boolean;
  /** 工具栏按钮：只打开确认框，**不发任何请求**。 */
  request: () => void;
  /** 确认框「取消」：关闭，不发请求。 */
  cancel: () => void;
  /** 确认框「开始」：唯一会发请求的动作。 */
  confirm: () => void;
  /** 关闭结果面板（进行中不允许关闭，否则用户看不到也不会拿到结果）。 */
  dismiss: () => void;
}

/**
 * 装配层：把「点按钮 → 确认 → 发请求 → 展示结果」串起来。
 *
 * `busy` 是页面级的互斥信号（积分刷新 / 批量签到进行中）：这两种操作也在改写同一批
 * 账号的凭据与积分，与续期并行会让同一账号被两次写入。
 *
 * `variant` 是本轮的作用范围（Q19）：手动续期是**界面动作**，范围必须与用户看得见的
 * 列表一致，否则「点了国内版页面的续期，国际版账号的凭据也被换掉」。传 `undefined`
 * （页面还没定档位时）仍然报全量，与改造前的行为逐字一致。
 */
export function useKeepaliveNow(
  accounts: AccountMeta[],
  busy: boolean,
  variant?: WbVariant,
): KeepaliveNowController {
  const [state, setState] = useState<KeepaliveNowState>(EMPTY_KEEPALIVE_NOW_STATE);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const reconcileAccounts = useAccountsStore((store) => store.reconcileAccounts);

  const request = useCallback(() => {
    if (state.running || busy || accounts.length === 0) return;
    setConfirmOpen(true);
  }, [accounts.length, busy, state.running]);

  const cancel = useCallback(() => setConfirmOpen(false), []);

  const confirm = useCallback(() => {
    setConfirmOpen(false);
    if (busy || accounts.length === 0) return;
    void runKeepaliveNowAttempt({
      state,
      confirmed: true,
      // 作用范围随请求一起下发；不传 = 全量（旧口径）。
      runner: () => api.runKeepaliveNow(variant),
      publish: setState,
    }).then(() => {
      // 面板要展示的账号名与「需重登」状态都可能刚变，成功后重读一次账号元数据；
      // 失败时同样重读（可能有一半账号已经写入），因此不与结果是否成功绑定。
      void reconcileAccounts().catch(() => {});
    });
  }, [accounts.length, busy, reconcileAccounts, state, variant]);

  const dismiss = useCallback(() => {
    setState((prev) => (prev.running ? prev : EMPTY_KEEPALIVE_NOW_STATE));
  }, []);

  return { state, confirmOpen, request, cancel, confirm, dismiss };
}

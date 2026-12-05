import { useCallback, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import type { AccountMeta } from "@/lib/types";
import { useAccountsStore } from "@/stores/accounts";
import { showKeepaliveNowResult } from "../keepalive-now-result";

/**
 * 账号页「续期」按钮的控制器：二次确认框开关 + 唯一的发请求入口。
 *
 * 为什么按钮本身不发请求：手动续期会**真的**改写每个账号的凭据（串行打上游 +
 * 写账号库），一次误点就可能让整库账号的 refresh token 集体轮换，且无法撤销。
 * 所以点按钮只开确认框，真正的请求只挂在确认框的「开始」上（与「每日活跃」同一套交互）。
 *
 * 结果仍走 toast（下一步改成页面内面板）；这里只负责把「确认」这道闸门加上。
 */
export interface KeepaliveNowController {
  /** 正在跑：工具栏按钮禁用并显示进度态，阻止重复触发。 */
  running: boolean;
  /** 二次确认框是否打开。 */
  confirmOpen: boolean;
  /** 工具栏按钮：只打开确认框，**不发任何请求**。 */
  request: () => void;
  /** 确认框「取消」：关闭，不发请求。 */
  cancel: () => void;
  /** 确认框「开始」：唯一会发请求的动作。 */
  confirm: () => void;
}

/**
 * 装配层：把「点按钮 → 确认 → 发请求」串起来。
 *
 * `busy` 是页面级的互斥信号（积分刷新 / 批量签到进行中）：这两种操作也在改写同一批
 * 账号的凭据与积分，与续期并行会让同一账号被两次写入。
 */
export function useKeepaliveNow(accounts: AccountMeta[], busy: boolean): KeepaliveNowController {
  const [running, setRunning] = useState(false);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const reconcileAccounts = useAccountsStore((state) => state.reconcileAccounts);

  const request = useCallback(() => {
    if (running || busy || accounts.length === 0) return;
    setConfirmOpen(true);
  }, [accounts.length, busy, running]);

  const cancel = useCallback(() => setConfirmOpen(false), []);

  const confirm = useCallback(() => {
    setConfirmOpen(false);
    if (running || busy || accounts.length === 0) return;
    setRunning(true);
    void (async () => {
      try {
        showKeepaliveNowResult(await api.runKeepaliveNow(), accounts);
        void reconcileAccounts().catch(() => {});
      } catch (error) {
        toast.error("续期失败", { description: api.asError(error) });
      } finally {
        setRunning(false);
      }
    })();
  }, [accounts, busy, reconcileAccounts, running]);

  return { running, confirmOpen, request, cancel, confirm };
}

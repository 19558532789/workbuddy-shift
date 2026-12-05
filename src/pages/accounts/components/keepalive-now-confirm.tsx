import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import type { AccountMeta } from "@/lib/types";

import type { KeepaliveNowController } from "../hooks/use-keepalive-now";

interface Props {
  /** 本轮会处理的目标账号（当前传全量账号库，与按钮的作用范围同源）。 */
  accounts: AccountMeta[];
  controller: KeepaliveNowController;
}

/**
 * 账号页「续期」的二次确认框。
 *
 * 为什么必须有：这一轮会**串行打上游并回写账号库**——每个账号的 refresh token 都会
 * 轮换一次，旧凭据立刻作废。误点一次就是整库凭据集体轮换，且没有任何「撤销」手段，
 * 所以点按钮只开这个框，请求只挂在「开始」上。
 *
 * 文案只讲**这一轮会做什么 / 会跳过什么 / 要等多久**，不复述账号名：命中范围由
 * 「N 个账号」+ 结果面板的逐行明细交代，确认框里塞不下也不需要。
 */
export function KeepaliveNowConfirm({ accounts, controller }: Props) {
  const { confirmOpen, cancel, confirm } = controller;
  const total = accounts.length;

  return (
    <AlertDialog
      open={confirmOpen}
      onOpenChange={(open) => {
        if (!open) cancel();
      }}
    >
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>
            为这 <span className="tabular-nums">{total}</span> 个账号逐个续期？
          </AlertDialogTitle>
          <AlertDialogDescription asChild>
            <div className="space-y-1.5 text-left text-xs leading-5">
              <div className="text-foreground">
                会对每个可处理账号串行发起一次续期请求，并把新凭据写回账号库；
                旧凭据随即作废，无法撤销。
              </div>
              <div>
                已需重新登录、加密信封、以及由官方客户端接管的账号<strong>不发请求</strong>，
                会直接跳过并在结果里标注原因。
              </div>
              <div>
                账号多时可能要几分钟（逐个串行），期间请勿关闭窗口；完成前不能重复触发。
              </div>
            </div>
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>取消</AlertDialogCancel>
          <AlertDialogAction onClick={confirm}>开始续期</AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

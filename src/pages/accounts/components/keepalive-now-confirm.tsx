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
import type { AccountMeta, WbVariant } from "@/lib/types";
import { accountVariant, variantLabel } from "@/lib/variant";

import type { KeepaliveNowController } from "../hooks/use-keepalive-now";

interface Props {
  /** 账号库全量：本轮范围要在这里按档位筛出来。 */
  accounts: AccountMeta[];
  /** 当前档位（Q19）：本轮只续这一档，与用户看得见的列表同源。 */
  variant: WbVariant;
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
 *
 * 范围必须写明（Q19）：账号库是全量的，页面只展示一个档位；不写清「只续这一档」，
 * 用户会把「国际版没被续」当成漏刷，或者反过来以为另一档也被换掉了凭据。
 */
export function KeepaliveNowConfirm({ accounts, variant, controller }: Props) {
  const { confirmOpen, cancel, confirm } = controller;
  const scoped = accounts.filter((account) => accountVariant(account) === variant);
  const total = scoped.length;
  const others = accounts.length - total;
  const label = variantLabel(variant);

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
            为{label}这 <span className="tabular-nums">{total}</span> 个账号逐个续期？
          </AlertDialogTitle>
          <AlertDialogDescription asChild>
            <div className="space-y-1.5 text-left text-xs leading-5">
              <div className="text-foreground">
                会刷新本档位可续期账号的登录凭据，并<strong>轮换 refresh token</strong>；
                旧凭据随即作废，无法撤销。
              </div>
              <div>
                已需重新登录、被排除、以及后台轮次正在处理的账号会<strong>跳过</strong>，
                不发请求，并在结果里标注原因。
              </div>
              {others > 0 && (
                <div>
                  账号库里另有 <span className="tabular-nums font-medium">{others}</span>{" "}
                  个账号不属于本档位，<strong>本轮不会被动到</strong>（切到对应档位再续）。
                </div>
              )}
              <div>
                账号多时可能要几分钟（逐个串行），期间请勿关闭窗口；完成前不能重复触发。
              </div>
              <div className="text-muted-foreground">
                点「取消」不会发出任何请求，也不会改动任何账号。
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

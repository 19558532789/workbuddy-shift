import { Loader2 } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import type {
  AccountMeta,
  RenewalAccountOwnership,
  RenewalRole,
} from "@/lib/types";

import { cardRenewalBadge } from "../renewal-ownership";

/** 徽标语气 → Badge variant。 */
const BADGE_VARIANT: Record<
  "success" | "muted" | "warning" | "danger",
  "success" | "secondary" | "warning" | "danger"
> = {
  success: "success",
  muted: "secondary",
  warning: "warning",
  danger: "danger",
};

/**
 * 账号卡上方的一行续期状态（owner 徽标 + 原因 + 恢复动作）。
 *
 * 为什么徽标在卡片外层的包裹里而不是卡片组件内部：账号卡（`src/components/account-card`）
 * 是通用展示组件，本轮只允许账号页目录改动；这一行由账号页按后端快照渲染，
 * 不影响卡片的其它状态色与布局，禁用按钮仍然来自同一个后端 `allowed`。
 *
 * 可续期的普通账号（主机 + shift + allowed）返回 null：正常账号不挂徽标，避免整页噪音。
 */
export function RenewalOwnerStrip({
  account,
  role,
  entry,
  claiming,
  onClaim,
  onRelogin,
}: {
  account: AccountMeta;
  role: RenewalRole | null;
  entry: RenewalAccountOwnership | undefined;
  /** 该账号是否正在执行安全交接（同一时刻只允许一个）。 */
  claiming: boolean;
  onClaim: (accountId: string) => void;
  /** 打开该账号的 OAuth 重新登录弹窗（与「添加账号」同一流程，成功后写回这条记录）。 */
  onRelogin: (account: AccountMeta) => void;
}) {
  const badge = cardRenewalBadge(role, entry, account.credentialKind);
  if (!badge) return null;
  return (
    <div
      role="status"
      className="mb-1.5 flex min-w-0 flex-wrap items-start gap-x-2 gap-y-1 rounded-lg border border-border/60 bg-muted/25 px-3 py-1.5 text-[11px] leading-4"
    >
      <Badge variant={BADGE_VARIANT[badge.tone]} className="mt-0.5 h-5 shrink-0">
        {badge.label}
      </Badge>
      {badge.reason ? (
        <span className="min-w-0 shrink-0 text-muted-foreground">{badge.reason}</span>
      ) : null}
      {badge.recovery ? (
        // basis-full：恢复步骤往往是一整句中文，必须独占一行；否则在窄卡片里会被
        // 弹性布局压成「一个字一行」的竖排（实机 2026-12-10 截图可见）。
        <span className="min-w-0 basis-full text-muted-foreground/80">{badge.recovery}</span>
      ) : (
        <span className="min-w-0 flex-1" />
      )}
      {badge.action === "claim" ? (
        <Button
          type="button"
          size="sm"
          variant="outline"
          className="h-6 shrink-0 rounded-md px-2 text-[11px]"
          disabled={claiming}
          onClick={() => onClaim(account.id)}
          title="官方客户端已退出且本机 live 明文可验证时，把这代凭据交给本机（不发网络请求）"
        >
          {claiming ? <Loader2 className="animate-spin" /> : null}
          {claiming ? "交接中…" : badge.actionLabel}
        </Button>
      ) : null}
      {badge.action === "relogin" ? (
        <Button
          type="button"
          size="sm"
          variant="outline"
          className="h-6 shrink-0 rounded-md px-2 text-[11px]"
          onClick={() => onRelogin(account)}
        >
          {badge.actionLabel}
        </Button>
      ) : null}
    </div>
  );
}

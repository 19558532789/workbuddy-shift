import { normalizeKeepaliveDays } from "@/components/account-info/renewal-status";
import type { CheckinConfig } from "@/lib/types";
import { cn } from "@/lib/utils";

type KeepaliveConfig = Pick<CheckinConfig, "keepalive_days" | "keepalive_max_idle_hours">;

/**
 * 旧闲置判据的预警阈值（小时）：闲置间隔的两倍，最低 6 小时。
 *
 * Q9 之后它只服务一个地方：`expiresAt` 缺失时徽标的**兜底**判据（与 core 的
 * `keepalive_warning_threshold_hours` 同一算式）。临期主判据用的是 `keepalive_days`
 * （见 `account-card/keepalive-overdue-chip.ts`），两处不能混用。
 */
export function keepaliveWarningHours(config: KeepaliveConfig): number {
  const hours = Math.max(1, Math.min(720, config.keepalive_max_idle_hours ?? 12));
  return Math.max(6, hours * 2);
}

/**
 * 保活相关的页面级提示。
 *
 * 「未开启登录自启」这条提示的口径随 Q9 一起改：判据已经是「到期前 N 天」，这里若还说
 * 「关机超过 24 小时就会回收」，用户会拿它去和卡片徽标对照，两个数字对不上。
 */
export function KeepaliveNotices({ config, startupEnabled, className }: {
  config: KeepaliveConfig | null;
  startupEnabled?: boolean | null;
  className?: string;
}) {
  if (!config) return null;
  let message;
  if (config.keepalive_days <= 0) {
    message = "已关闭后台保活，账号可能被上游回收。";
  } else if (startupEnabled === false) {
    const days = normalizeKeepaliveDays(config.keepalive_days);
    message = `未开启登录自启：关机期间不会执行后台保活，账号在到期前约 ${days} 天内无法自动续期。请在设置中开启登录自启。`;
  } else {
    return null;
  }
  return <p role="status" className={cn("text-sm text-warning", className)}>{message}</p>;
}

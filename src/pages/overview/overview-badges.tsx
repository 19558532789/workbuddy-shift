/**
 * 总览页的状态徽标（R14 T02/T05）。
 *
 * # 规则（规格 §2 / §5）
 *
 * - 一行最多展示 **2 个**徽标（已按 `overview-status` 的优先级排好序），其余折叠成「+N」；
 * - 「+N」悬停可以看到全部（复用应用 Tooltip：白底 / 1px 浅边 / 圆角 10px / 无尖角）；
 * - **不靠 overflow 硬裁**：徽标是 `whitespace-nowrap` + `shrink-0`，宽度由内容决定；
 *   会在窄屏挤压名称的是徽标自身的外接宽度，所以名称列用 `min-w-0 + truncate` 承担省略，
 *   徽标永远完整显示（宁可截断名称，也不出现半截字）。
 */

import { Badge } from "@/components/ui/badge";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";

import type { OverviewBadge, OverviewBadgeTone } from "./overview-status";

/** 最多直接展示几个徽标；其余进「+N」。 */
export const OVERVIEW_BADGE_LIMIT = 2;

/** 语气 → Badge variant（`info` 用主题蓝淡底，`neutral` 用灰底）。 */
const TONE_VARIANT: Readonly<Record<OverviewBadgeTone, "danger" | "warning" | "default" | "secondary">> = {
  danger: "danger",
  warning: "warning",
  info: "default",
  neutral: "secondary",
};

/** 状态点的颜色：跟着主徽标的语气走（正常行没有徽标 → 主题蓝）。 */
export const DOT_CLASS: Readonly<Record<OverviewBadgeTone, string>> = {
  danger: "bg-danger",
  warning: "bg-warning",
  info: "bg-primary",
  neutral: "bg-muted-foreground/60",
};

/** 主徽标的语气（无徽标 → `null`，调用方按「正常」上色）。 */
export function primaryBadgeTone(badges: readonly OverviewBadge[]): OverviewBadgeTone | null {
  return badges[0]?.tone ?? null;
}

/** 悬浮卡片的统一外观：白底、1px 浅边、10px 圆角、无尖角（与规格 §6 一致）。 */
export const OVERVIEW_TOOLTIP_CLASS =
  "max-w-xs rounded-[10px] border border-border bg-card px-3 py-2 text-xs leading-5 text-card-foreground shadow-lg";

export interface StatusBadgesProps {
  badges: readonly OverviewBadge[];
}

/**
 * 一行的徽标簇。
 *
 * 空数组时返回 `null`（正常行不占位）；超过 2 个时第三个起进「+N」，
 * tooltip 里逐条列出，**包括被折叠的那几个**，这样「+N」不是信息黑洞。
 */
export function StatusBadges({ badges }: StatusBadgesProps) {
  if (badges.length === 0) return null;
  const visible = badges.slice(0, OVERVIEW_BADGE_LIMIT);
  const rest = badges.slice(OVERVIEW_BADGE_LIMIT);

  return (
    <span className="flex min-w-0 flex-wrap items-center gap-1" data-overview-badges>
      {visible.map((badge) => (
        <Badge
          key={badge.key}
          variant={TONE_VARIANT[badge.tone]}
          title={badge.title ?? undefined}
          className="px-1.5 py-0 text-[11px] font-medium"
          data-overview-badge={badge.key}
        >
          {badge.text}
        </Badge>
      ))}
      {rest.length > 0 ? (
        <Tooltip>
          <TooltipTrigger asChild>
            <span
              className={cn(
                "inline-flex shrink-0 cursor-default items-center rounded-md bg-muted px-1.5 py-0 text-[11px] font-medium leading-5 text-muted-foreground tabular-nums",
              )}
              tabIndex={0}
              aria-label={`还有 ${rest.length} 个状态`}
              data-overview-badge-more
            >
              +{rest.length}
            </span>
          </TooltipTrigger>
          <TooltipContent side="top" align="start" className={OVERVIEW_TOOLTIP_CLASS}>
            <span className="block font-medium text-foreground">全部状态</span>
            <span className="mt-1 flex flex-col gap-0.5">
              {badges.map((badge) => (
                <span key={badge.key} className="whitespace-nowrap">
                  · {badge.text}
                  {badge.title ? <span className="text-muted-foreground">（{badge.title}）</span> : null}
                </span>
              ))}
            </span>
          </TooltipContent>
        </Tooltip>
      ) : null}
    </span>
  );
}

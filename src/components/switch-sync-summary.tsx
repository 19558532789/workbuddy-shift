import { Info } from "lucide-react";

import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import type { LinkGroupCounts } from "@/components/session-link-shared";

/**
 * 切号弹窗顶部常驻摘要（ISS-11-A）。
 *
 * 计数直接取关联会话预览结果（后端 verdict，前端不另算状态），不新增接口；
 * `droppedRemembered` 是上次勾选记忆里本次已不存在而被剔除的组数。
 */
export function SwitchSyncSummary({
  counts,
  droppedRemembered,
}: {
  counts: LinkGroupCounts;
  droppedRemembered: number;
}) {
  return (
    <Alert variant="default" className="min-w-0 shrink-0">
      <Info aria-hidden="true" />
      <AlertTitle className="text-xs leading-4">
        {`本账号有 ${counts.behind} 个关联会话落后、${counts.diverge} 个存在分歧`}
      </AlertTitle>
      {droppedRemembered > 0 && (
        <AlertDescription className="text-[11px] leading-4 text-muted-foreground">
          {`已剔除 ${droppedRemembered} 个不再存在的会话。`}
        </AlertDescription>
      )}
    </Alert>
  );
}

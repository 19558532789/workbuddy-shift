import { Loader2 } from "lucide-react";

import { Checkbox } from "@/components/ui/checkbox";
import { Skeleton } from "@/components/ui/skeleton";
import { SessionTreeList } from "@/components/session-tree";
import { LIST_MIN_H } from "@/components/session-link-shared";
import type { Session } from "@/lib/types";

/** 切号弹窗的「复制会话」tab：只列普通会话（项目会话走项目同步）。 */
export function CopyTab({
  loading,
  sessions,
  empty,
  hint,
  currentUid,
  selected,
  expanded,
  busy,
  archiveClaimed,
  onToggleSession,
  onToggleGroup,
  onToggleExpanded,
  onArchiveChange,
}: {
  loading: boolean;
  sessions: Session[];
  empty: boolean;
  hint: string;
  currentUid: string | null;
  selected: Set<string>;
  expanded: Set<string>;
  busy: boolean;
  archiveClaimed: boolean;
  onToggleSession: (id: string) => void;
  onToggleGroup: (ids: string[]) => void;
  onToggleExpanded: (key: string) => void;
  onArchiveChange: (on: boolean) => void;
}) {
  return (
    <>
      {loading ? (
        // 两行高度对齐真实提示文案（有会话时折成两行）。
        <div className="px-1">
          <Skeleton className="h-4 w-full" />
          <Skeleton className="h-4 w-3/4" />
        </div>
      ) : (
        <p className={empty ? "px-1 text-xs text-warning" : "px-1 text-xs text-muted-foreground"}>{hint}</p>
      )}
      {loading ? (
        <div className={`flex items-center justify-center gap-2 text-sm text-muted-foreground ${LIST_MIN_H}`}>
          <Loader2 className="animate-spin" /> 加载会话…
        </div>
      ) : sessions.length === 0 ? (
        <p className={`flex items-center justify-center px-3 text-center text-sm text-muted-foreground ${LIST_MIN_H}`}>
          {currentUid ? "当前账号暂无普通会话" : "未检测到当前登录账号，无法列出会话"}
        </p>
      ) : (
        <SessionTreeList
          sessions={sessions}
          selected={selected}
          expanded={expanded}
          onToggleSession={onToggleSession}
          onToggleGroup={onToggleGroup}
          onToggleExpanded={onToggleExpanded}
          className={`max-h-[min(22rem,45vh)] overflow-y-auto pr-1 ${LIST_MIN_H}`}
        />
      )}
      {/* 认领后补齐归档（issue #61 方案 2）：本次可取消，默认不勾选（偏好只决定预勾选）。 */}
      <div className="space-y-1 pt-1">
        <label className="flex cursor-pointer items-start gap-2.5 rounded-lg px-2 py-1.5 text-sm hover:bg-muted/60">
          <Checkbox
            checked={archiveClaimed}
            onCheckedChange={(on) => onArchiveChange(Boolean(on))}
            disabled={busy}
            className="mt-0.5"
            aria-label="同时补齐新认领会话的归档状态"
          />
          <span className="min-w-0 flex-1">
            同时补齐新认领会话的归档状态
            <span className="mt-0.5 block text-xs text-muted-foreground">
              仅对「本次新认领、且来源会话已归档」的那几条生效；目标已在生成中、状态未知或没有归档列时跳过并说明原因。
            </span>
          </span>
        </label>
      </div>
    </>
  );
}

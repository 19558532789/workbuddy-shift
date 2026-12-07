import { RefreshCw } from "lucide-react";

import { Button } from "@/components/ui/button";
import { SwitchProjectSelection } from "./project-selection";
import type { SwitchProjectList, SwitchProjectPlan } from "./project-selection";

/**
 * 切号弹窗的「项目复制/同步」tab。
 *
 * 项目列表按**当前登录账号**读取（`sourceAccountId`），`targetAccountId` 只用于
 * 预览/执行时指定目标账号；两者不能混用，否则「目标已有项目」会列成源账号的项目。
 */
export function SwitchProjectTab({
  targetAccountId,
  sourceAccountId,
  currentUid,
  busy,
  loadingSessions,
  loading,
  error,
  data,
  selectionKey,
  onRefresh,
  onChange,
}: {
  targetAccountId: string;
  sourceAccountId: string;
  currentUid: string | null;
  busy: boolean;
  loadingSessions: boolean;
  loading: boolean;
  error: string;
  data: SwitchProjectList | null;
  selectionKey: number;
  onRefresh: () => void;
  onChange: (plan: SwitchProjectPlan | null, selected: boolean) => void;
}) {
  return (
    <div className="min-h-0 space-y-3 overflow-y-auto">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-xs text-muted-foreground">复制或同步 WorkBuddy 原生项目及选中的项目会话。</p>
        <Button type="button" variant="ghost" size="sm" disabled={busy || loading} onClick={onRefresh}>
          <RefreshCw className="size-3.5" />
          重新读取项目列表
        </Button>
      </div>
      {!sourceAccountId && (
        <p className="text-sm text-muted-foreground">
          {currentUid
            ? "当前登录账号不在账号库中，无法读取项目。"
            : loadingSessions
              ? "正在识别当前登录账号…"
              : "未检测到当前登录账号。"}
        </p>
      )}
      {loading && <p className="text-sm text-muted-foreground">正在读取当前账号的原生项目…</p>}
      {error && <p role="alert" className="text-sm text-warning">无法读取当前账号的原生项目：{error}</p>}
      {data && data.projects.length === 0 && (
        <p className="text-sm text-muted-foreground">当前账号没有可复制或同步的原生项目。</p>
      )}
      {targetAccountId && data && data.projects.length > 0 && (
        <SwitchProjectSelection key={selectionKey} target={targetAccountId} data={data} busy={busy} onChange={onChange} />
      )}
    </div>
  );
}

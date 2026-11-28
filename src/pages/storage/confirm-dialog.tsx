import { AlertTriangle, Loader2 } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import type { StorageCleanPlan } from "@/lib/types";

import { formatBytes, formatCount } from "./format";

/** 目标行最多列几个名字：再多就换成「等 N 项」，避免一行小字撑开整个对话框。 */
const LABELS_SHOWN = 3;

/** 计划警告最多列几条：残留批量会为每条会话给一句「云端可能拉回」，39 条就是一堵墙。 */
const WARNINGS_SHOWN = 5;

interface ConfirmCleanDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  plan: StorageCleanPlan | null;
  busy: boolean;
  onConfirm: () => void;
  /**
   * 只有「清理残留文件」批次才显示「同时删除数据库行」复选框。
   *
   * 其它批次（删整条会话 / 清分类 / 清冗余副本）的删行语义在调用处已定，再给一次开关
   * 只会让人不确定「我到底删了什么」。
   */
  showDeleteRowOption: boolean;
  /** 复选框当前值；每开一批由 hook 重置为 `false`（默认不删行）。 */
  deleteRow: boolean;
  onDeleteRowChange: (deleteRow: boolean) => void;
}

/**
 * 清理确认：先展示 dry-run 计划（条目数、体积、将删除的数据库行），再执行。
 *
 * 计划由服务端给出；页面不预演第二遍，避免「确认的内容」与「实际删除的内容」不一致。
 * 「同时删除数据库行」默认不勾：客户端已删除的会话多数只剩数据库行，删行既腾不出空间，
 * 又可能被云端同步重新拉回来。
 */
export function ConfirmCleanDialog({
  open,
  onOpenChange,
  plan,
  busy,
  onConfirm,
  showDeleteRowOption,
  deleteRow,
  onDeleteRowChange,
}: ConfirmCleanDialogProps) {
  const preview = plan?.items.slice(0, 12) ?? [];
  const more = (plan?.items.length ?? 0) - preview.length;
  // 残留批量可能是几十条会话：目标行只列前三个，否则一行小字会把整个对话框顶开。
  const labels = plan?.labels ?? [];
  const shownLabels = labels.slice(0, LABELS_SHOWN).join("、");
  const hiddenLabels = labels.length - Math.min(labels.length, LABELS_SHOWN);
  const warnings = plan?.warnings ?? [];

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-2xl">
        <DialogHeader>
          <DialogTitle>确认清理</DialogTitle>
          <DialogDescription>
            文件会移入回收站（可恢复）；勾选删除数据库行的会话，恢复时会按原 id 重新插入。
          </DialogDescription>
        </DialogHeader>

        {plan ? (
          <div className="space-y-3 text-sm">
            {plan.note ? (
              <div className="rounded-lg border border-warning-border bg-warning-soft px-3 py-2 text-xs leading-5 text-warning-foreground">
                {plan.note}
              </div>
            ) : null}
            <div className="flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground">
              <span title={labels.join("\n")}>
                目标：{shownLabels}
                {hiddenLabels > 0 ? ` 等 ${labels.length} 项` : ""}
              </span>
              <span>
                {plan.items.length} 项 · {formatBytes(plan.bytes)} · {formatCount(plan.files)}
              </span>
              {plan.rows.length > 0 ? (
                <span className="text-danger">将删除 {plan.rows.length} 条数据库行</span>
              ) : null}
            </div>

            <div className="max-h-56 overflow-y-auto rounded-lg border border-border/60 bg-muted/30 p-2 font-mono text-[11px] leading-5">
              {preview.length === 0 ? (
                <div className="px-1 text-muted-foreground">没有实际存在的文件（可能已被外部删除）</div>
              ) : (
                preview.map((item) => (
                  <div key={item.path} className="break-all px-1">
                    {item.path}
                  </div>
                ))
              )}
              {more > 0 ? <div className="px-1 text-muted-foreground">…另有 {more} 项</div> : null}
            </div>

            {warnings.length > 0 ? (
              <div className="flex gap-2 rounded-lg border border-warning-border bg-warning-soft p-3 text-xs leading-5 text-warning-foreground">
                <AlertTriangle className="mt-0.5 size-4 shrink-0" />
                <div className="space-y-1">
                  {warnings.slice(0, WARNINGS_SHOWN).map((warning) => (
                    <div key={warning}>{warning}</div>
                  ))}
                  {warnings.length > WARNINGS_SHOWN ? (
                    <div className="text-muted-foreground">
                      …另有 {warnings.length - WARNINGS_SHOWN} 条会话有同样的云端回拉提示
                    </div>
                  ) : null}
                </div>
              </div>
            ) : null}
          </div>
        ) : (
          <div className="flex items-center gap-2 py-6 text-sm text-muted-foreground">
            <Loader2 className="size-4 animate-spin" /> 正在计算清理计划…
          </div>
        )}

        {showDeleteRowOption ? (
          <div className="rounded-lg border border-border/60 bg-muted/30 p-3">
            <label className="flex cursor-pointer items-start gap-2 text-xs leading-5">
              <Checkbox
                checked={deleteRow}
                disabled={busy}
                onCheckedChange={(checked) => onDeleteRowChange(checked === true)}
                className="mt-0.5"
              />
              <span>
                <span className="font-medium">同时删除数据库行</span>
                <span className="text-muted-foreground">（可能被 WorkBuddy 云端重新拉回）</span>
                <span className="mt-1 block text-muted-foreground">
                  默认不勾：只清残留正文与索引，数据库行原样保留，清理后这些会话在列表里显示为
                  「客户端已删除 · 仅数据库行」。勾上会额外删掉本机数据库里的这些会话行 ——
                  腾不出磁盘空间，且云端同步开启时可能被重新拉回。
                </span>
              </span>
            </label>
          </div>
        ) : null}

        <DialogFooter>
          <Button variant="outline" onClick={() => onOpenChange(false)} disabled={busy}>
            取消
          </Button>
          <Button onClick={onConfirm} disabled={busy || !plan || plan.items.length === 0}>
            {busy ? <Loader2 className="size-4 animate-spin" /> : null}
            确认清理
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

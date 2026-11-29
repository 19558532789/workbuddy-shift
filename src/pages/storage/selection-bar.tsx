import { Eraser, Trash2 } from "lucide-react";

import { Button } from "@/components/ui/button";
import { DemoAction } from "@/components/demo-action";

import { filesOnlyBatchDisabledReason } from "./clean-targets";
import { formatBytes } from "./format";
import type { SelectionSummary } from "./selection";

interface SelectionBarProps {
  summary: SelectionSummary;
  /** 已选但不在当前筛选 / 搜索结果内的条数（保留选择，另行提示）。 */
  hiddenCount: number;
  /** 当前档位软删除条数（「清理全部已删除行」入口的 N）。 */
  softDeletedCount: number;
  /** 当前档位名，按钮文案带上（国内版 / 国际版）。 */
  variantLabel: string;
  disabled: boolean;
  onDeleteRow: () => void;
  onFilesOnly: () => void;
  onCleanSoftDeleted: () => void;
}

/**
 * 吸底批量动作栏（R7-05）：统计已选条数 / 合计体积 / 仅数据库行条数，两个语义分开的按钮 ——
 * 「删除会话（含数据库行）」与「只清残留文件」。另有「清理全部已删除行（N）」入口。
 *
 * 两个按钮互相独立：前者会删行，后者只移文件；选中项全是 0 B 行时后者禁用并给出原因。
 */
export function SelectionBar({
  summary,
  hiddenCount,
  softDeletedCount,
  variantLabel,
  disabled,
  onDeleteRow,
  onFilesOnly,
  onCleanSoftDeleted,
}: SelectionBarProps) {
  const filesOnlyReason = filesOnlyBatchDisabledReason(summary.filesOnlyCount);
  return (
    <div className="sticky bottom-3 z-10 mt-3 flex flex-wrap items-center gap-3 rounded-xl border border-border/60 bg-card/95 px-4 py-3 shadow-[0_8px_24px_rgba(15,23,42,.12)]">
      <div className="text-sm">
        已选 <span className="font-medium tabular-nums">{summary.count}</span> 条 · 合计{" "}
        <span className="font-medium tabular-nums">{formatBytes(summary.bytes)}</span>
        {summary.rowOnly > 0 ? ` · 其中 ${summary.rowOnly} 条仅数据库行` : null}
      </div>
      {hiddenCount > 0 ? (
        <span className="text-[11px] text-muted-foreground">
          另有 {hiddenCount} 条已选但不在当前筛选内（仍会被清理）
        </span>
      ) : null}
      {summary.liveCount > 0 ? (
        <span className="text-[11px] text-danger">其中 {summary.liveCount} 条是存活会话</span>
      ) : null}
      <div className="ml-auto flex flex-wrap items-center gap-2">
        <DemoAction>
          <Button
            size="sm"
            variant="outline"
            className="text-danger"
            disabled={disabled || filesOnlyReason !== null}
            title={filesOnlyReason ?? `只移除 ${summary.filesOnlyCount} 条会话的残留正文与索引，数据库行保留`}
            onClick={onFilesOnly}
          >
            <Eraser className="size-3.5" />
            只清残留文件
          </Button>
        </DemoAction>
        <DemoAction>
          <Button
            size="sm"
            variant="outline"
            className="text-danger"
            disabled={disabled || summary.count === 0}
            title="删除数据库行 + 全部资产 + 关联成员；没有数据库行的会话只清残留文件"
            onClick={onDeleteRow}
          >
            <Trash2 className="size-3.5" />
            删除会话（含数据库行）
          </Button>
        </DemoAction>
        <DemoAction>
          <Button
            size="sm"
            variant="ghost"
            disabled={disabled || softDeletedCount === 0}
            title={`一键清理${variantLabel}全部已删除行（含数据库行），不影响其它档位`}
            onClick={onCleanSoftDeleted}
          >
            清理全部已删除行（{variantLabel} · {softDeletedCount}）
          </Button>
        </DemoAction>
      </div>
    </div>
  );
}

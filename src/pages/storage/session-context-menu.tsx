import { Eraser, FolderSearch, ListChecks, ListX, MousePointerClick, Trash2 } from "lucide-react";

import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import type { StorageSession } from "@/lib/types";

import { filesOnlyDisabledReason } from "./clean-targets";

/** 菜单锚点：视口坐标（右键时的光标位置），菜单在这里展开而不是表格左上角。 */
export interface ContextMenuAnchor {
  x: number;
  y: number;
}

interface SessionContextMenuProps {
  session: StorageSession;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** 光标位置：用 0×0 的固定定位触发器把菜单钉在右键处。 */
  anchor: ContextMenuAnchor;
  /** 当前选中条数：>1 时清理项作用于整批，菜单顶部要说清楚。 */
  selectedCount: number;
  onSelectOnly: () => void;
  onInvert: () => void;
  onSelectAllFiltered: () => void;
  onClear: () => void;
  onDeleteRow: () => void;
  onFilesOnly: () => void;
  onReveal: () => void;
  busy: boolean;
}

/**
 * 行右键菜单（R7-05）：选择类操作 + 两种语义分开的清理 + 定位。
 *
 * 选择项作用于整表选择集合；清理项作用于「右键的这一行」，若这一行已在多选内则作用于整批
 * （与资源管理器惯例一致，菜单顶部会写明条数）。禁用原因随 tooltip 给出，避免灰掉不知所以。
 */
export function SessionContextMenu({
  session,
  open,
  onOpenChange,
  anchor,
  selectedCount,
  onSelectOnly,
  onInvert,
  onSelectAllFiltered,
  onClear,
  onDeleteRow,
  onFilesOnly,
  onReveal,
  busy,
}: SessionContextMenuProps) {
  const filesOnlyReason = filesOnlyDisabledReason(session);
  const batchHint = selectedCount > 1 ? `清理项作用于已选的 ${selectedCount} 条` : null;
  return (
    <DropdownMenu open={open} onOpenChange={onOpenChange}>
      <DropdownMenuTrigger asChild>
        <span
          aria-hidden="true"
          style={{
            position: "fixed",
            left: `${anchor.x}px`,
            top: `${anchor.y}px`,
            width: 1,
            height: 1,
            pointerEvents: "none",
          }}
        />
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" className="w-64">
        {batchHint !== null ? (
          <>
            <div className="px-2 py-1.5 text-[11px] leading-4 text-muted-foreground">{batchHint}</div>
            <DropdownMenuSeparator />
          </>
        ) : null}
        <DropdownMenuItem onSelect={onSelectOnly}>
          <MousePointerClick />
          仅选中此项
        </DropdownMenuItem>
        <DropdownMenuItem onSelect={onInvert}>
          <ListX />
          反选
        </DropdownMenuItem>
        <DropdownMenuItem onSelect={onSelectAllFiltered}>
          <ListChecks />
          选中当前筛选全部
        </DropdownMenuItem>
        <DropdownMenuItem onSelect={onClear}>清除选择</DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuItem onSelect={onDeleteRow} disabled={busy} className="text-danger">
          <Trash2 />
          删除会话（含数据库行）
        </DropdownMenuItem>
        <DropdownMenuItem
          onSelect={onFilesOnly}
          disabled={busy || filesOnlyReason !== null}
          title={filesOnlyReason ?? "只移除残留正文与索引，数据库行保留"}
          className="text-danger"
        >
          <Eraser />
          只清残留文件
        </DropdownMenuItem>
        {filesOnlyReason !== null ? (
          <div className="px-2 py-1 text-[11px] leading-4 text-muted-foreground">{filesOnlyReason}</div>
        ) : null}
        <DropdownMenuSeparator />
        <DropdownMenuItem onSelect={onReveal}>
          <FolderSearch />
          在文件夹中显示
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

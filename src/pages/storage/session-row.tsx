import { ChevronDown, ChevronRight, FolderSearch, Trash2 } from "lucide-react";
import type { CSSProperties, MouseEvent } from "react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { DemoAction } from "@/components/demo-action";
import type { StorageEntryKind, StorageSession } from "@/lib/types";
import { formatPath, isForeignPath } from "@/lib/format";
import { cn } from "@/lib/utils";

import {
  PRESENCE_LABELS,
  PRESENCE_TONES,
  formatBytes,
  formatCount,
  formatTime,
  rowStatusHint,
  rowStatusLabel,
  rowSubLabel,
} from "./format";

/**
 * 宽容器（≥64rem）六列：勾选 / 会话 / 状态 / 工作目录 / 体积 / 操作。
 * 窄容器三列：勾选 / 会话 / 图标操作。
 *
 * 表头与行都通过 `wb-storage-grid` 使用这组变量（见 `storage-layout.css`），
 * 列模板只有这一处来源；不要在 JSX 里另写字面量。
 */
export const WIDE_GRID = "2.5rem minmax(16rem, 1.4fr) 6.5rem minmax(9rem, 1fr) 5.5rem 10rem";
export const COMPACT_GRID = "2.5rem minmax(0, 1fr) 4.5rem";

/** 容器变量：挂在表格外层，表头与所有行继承。 */
export const STORAGE_GRID_STYLE = {
  "--wb-storage-wide-columns": WIDE_GRID,
  "--wb-storage-compact-columns": COMPACT_GRID,
} as CSSProperties;

interface SessionRowProps {
  session: StorageSession;
  presence: string;
  isOpen: boolean;
  picked: StorageEntryKind[];
  checked: boolean;
  busy: boolean;
  onReveal: (path: string, mode: "select" | "open", scope?: "storage" | "cwd") => void;
  onClean: (sessionId: string, entries: StorageEntryKind[], deleteRow: boolean) => void;
  onToggleExpand: () => void;
  onToggleRow: () => void;
  onToggleEntry: (sessionId: string, kind: StorageEntryKind) => void;
  onRowClick: (event: MouseEvent<HTMLDivElement>) => void;
  onRowContextMenu: (event: MouseEvent<HTMLDivElement>) => void;
}

/**
 * 长路径的完整查看入口：`summary` 省略显示，鼠标悬停有 `title`，键盘聚焦后
 * Enter / Space 展开完整路径（`<details>` 原生支持，不依赖鼠标）。
 */
function PathDetails({ path }: { path: string }) {
  return (
    <details className="group min-w-0">
      <summary
        className="block cursor-pointer list-none truncate rounded font-mono text-[10px] text-muted-foreground/70 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/50"
        title={path}
        aria-label={`展开完整路径：${path}`}
      >
        {path}
      </summary>
      <div className="mt-1 break-all rounded bg-background/70 px-1.5 py-0.5 font-mono text-[10px] text-foreground/80">
        {path}
      </div>
    </details>
  );
}

/**
 * 行尾操作。
 *
 * `compact` 只换外观（28px 图标按钮 + `title` / `aria-label`），动作、禁用条件与
 * `DemoAction` 包装完全共用，避免宽窄两套按钮各自漂移。
 */
function ActionButtons({
  session,
  foreign,
  busy,
  onReveal,
  onClean,
  compact = false,
}: {
  session: StorageSession;
  foreign: boolean;
  busy: boolean;
  onReveal: SessionRowProps["onReveal"];
  onClean: SessionRowProps["onClean"];
  compact?: boolean;
}) {
  const revealTitle = foreign
    ? "该会话的工作目录来自其它系统，无法在本机打开"
    : session.cwd
      ? `在文件管理器中打开：${formatPath(session.cwd)}`
      : "该会话没有工作目录，只能定位存储副本所在的目录";
  const cleanTitle =
    session.rowStatus === "none"
      ? "无数据库行，只能删除残留文件"
      : "删除数据库行 + 全部资产 + 关联成员";

  if (compact) {
    return (
      <>
        <DemoAction>
          <Button
            size="icon"
            variant="ghost"
            className="size-7"
            disabled={busy || foreign || !(session.cwd || session.entries[0]?.path)}
            title={revealTitle}
            aria-label={revealTitle}
            onClick={() =>
              onReveal(
                session.cwd || session.entries[0]?.path || "",
                "open",
                session.cwd ? "cwd" : "storage",
              )
            }
          >
            <FolderSearch className="size-4" />
          </Button>
        </DemoAction>
        <DemoAction>
          <Button
            size="icon"
            variant="ghost"
            className="size-7 text-danger"
            disabled={busy || session.rowStatus === "none"}
            title={cleanTitle}
            aria-label={cleanTitle}
            onClick={() => onClean(session.id, [], true)}
          >
            <Trash2 className="size-4" />
          </Button>
        </DemoAction>
      </>
    );
  }

  return (
    <>
      <DemoAction>
        <Button
          size="sm"
          variant="ghost"
          className="h-6 whitespace-nowrap px-1.5"
          disabled={busy || foreign || !(session.cwd || session.entries[0]?.path)}
          title={revealTitle}
          onClick={() =>
            onReveal(
              session.cwd || session.entries[0]?.path || "",
              "open",
              session.cwd ? "cwd" : "storage",
            )
          }
        >
          <FolderSearch className="size-3.5" />
          工作目录
        </Button>
      </DemoAction>
      <DemoAction>
        <Button
          size="sm"
          variant="outline"
          className="h-6 whitespace-nowrap px-1.5 text-danger"
          disabled={busy || session.rowStatus === "none"}
          title={cleanTitle}
          onClick={() => onClean(session.id, [], true)}
        >
          <Trash2 className="size-3.5" />
          删除会话
        </Button>
      </DemoAction>
    </>
  );
}

/** 一条会话资产行：内层 summary grid + 明细块（明细是外层行直接子项，天然通栏）。 */
export function SessionRow({
  session,
  presence,
  isOpen,
  picked,
  checked,
  busy,
  onReveal,
  onClean,
  onToggleExpand,
  onToggleRow,
  onToggleEntry,
  onRowClick,
  onRowContextMenu,
}: SessionRowProps) {
  const foreign = isForeignPath(session.cwd);
  const subLabel = rowSubLabel(session);
  const statusBadge = (
    <span
      className={cn(
        "inline-flex w-fit items-center whitespace-nowrap rounded-full border px-2 py-0.5 text-[10px]",
        PRESENCE_TONES[presence] ?? "",
      )}
    >
      {PRESENCE_LABELS[presence] ?? presence}
    </span>
  );

  return (
    <div
      className={cn("border-t border-border/50 transition-colors", checked ? "bg-primary/5" : undefined)}
      onClick={onRowClick}
      onContextMenu={onRowContextMenu}
    >
      <div className="wb-storage-grid items-start px-1 py-1">
        <div className="flex items-center gap-1 px-1 py-2">
          <Checkbox
            checked={checked}
            aria-label={`选择 ${session.title || "（无标题）"}`}
            onCheckedChange={onToggleRow}
          />
          <button
            type="button"
            className="rounded p-1 text-muted-foreground hover:bg-foreground/5"
            onClick={onToggleExpand}
            aria-label={isOpen ? "收起" : "展开"}
            aria-expanded={isOpen}
          >
            {isOpen ? <ChevronDown className="size-4" /> : <ChevronRight className="size-4" />}
          </button>
        </div>

        {/* 会话：宽容器第 2 列；窄容器第二行压成「时间 · 目录 · 体积 · 文件数」。 */}
        <div className="min-w-0 px-1 py-2">
          <div className="flex min-w-0 items-center gap-1.5 font-medium">
            <span className="min-w-0 truncate">{session.title || "（无标题）"}</span>
            {session.redundant ? (
              <Badge variant="secondary" className="shrink-0 text-[10px]">
                冗余 {session.liveCopies} 份
              </Badge>
            ) : null}
            <span className="wb-compact-only ml-auto shrink-0">{statusBadge}</span>
          </div>
          <div className="mt-0.5 truncate text-[11px] text-muted-foreground">
            {formatTime(session.updatedAt)}
            <span className="wb-compact-only">
              {" · "}
              {formatPath(session.cwd) || "（无工作目录）"}
              {" · "}
              {formatBytes(session.bytes)}
              {" · "}
              {formatCount(session.files)}
            </span>
          </div>
          {subLabel ? <div className="truncate text-[10px] text-muted-foreground/80">{subLabel}</div> : null}
        </div>

        {/* 窄容器第 3 列：只放两个 28px 图标按钮（宽容器隐藏）。 */}
        <div className="wb-compact-only-flex items-center justify-end gap-0.5 py-2 pr-1">
          <ActionButtons
            session={session}
            foreign={foreign}
            busy={busy}
            onReveal={onReveal}
            onClean={onClean}
            compact
          />
        </div>

        {/* 宽容器第 3 列：状态。 */}
        <div className="wb-wide-only px-2 py-2">
          <div className="flex flex-col gap-1">
            {statusBadge}
            <span
              className="text-[10px] text-muted-foreground"
              title={rowStatusHint(session.rowStatus, session.files)}
            >
              {rowStatusLabel(session.rowStatus, session.files)}
            </span>
          </div>
        </div>

        {/* 宽容器第 4 列：工作目录。 */}
        <div className="wb-wide-only min-w-0 px-2 py-2">
          {session.cwd ? (
            <PathDetails path={formatPath(session.cwd)} />
          ) : (
            <span className="text-[11px] text-muted-foreground">（无工作目录）</span>
          )}
        </div>

        {/* 宽容器第 5 列：体积 + 文件数。 */}
        <div className="wb-wide-only whitespace-nowrap px-2 py-2 text-right text-xs tabular-nums">
          <div>{formatBytes(session.bytes)}</div>
          <div className="text-[10px] text-muted-foreground">{formatCount(session.files)}</div>
        </div>

        {/* 宽容器第 6 列：文字按钮。竖排放在操作列内，避免两个按钮横向溢出压到「体积」列。 */}
        <div className="wb-wide-only-flex flex-col items-end gap-1 py-1">
          <ActionButtons session={session} foreign={foreign} busy={busy} onReveal={onReveal} onClean={onClean} />
        </div>
      </div>

      {/* 明细块：外层行的直接子项，宽度 100%，与表头同宽；收起时不影响列位置。 */}
      {isOpen ? (
        <div className="w-full border-t border-border/60 bg-muted/20 px-3 py-2">
          <div className="mb-2 flex flex-wrap items-center gap-2">
            <span className="text-[11px] text-muted-foreground">会话 id</span>
            <span className="break-all font-mono text-[10px] text-foreground/80">{session.id}</span>
          </div>
          <div className="space-y-1">
            {session.entries.map((entry) => {
              const entryId = `entry-${session.id}-${entry.kind}`;
              return (
                <div
                  key={entry.kind}
                  className={cn(
                    "flex items-start gap-2 rounded px-1 py-1 text-xs",
                    entry.exists ? "hover:bg-foreground/5" : "opacity-50",
                  )}
                >
                  <Checkbox
                    id={entryId}
                    checked={picked.includes(entry.kind)}
                    disabled={!entry.exists || busy}
                    onCheckedChange={() => onToggleEntry(session.id, entry.kind)}
                  />
                  <label htmlFor={entryId} className="w-20 shrink-0 cursor-pointer">
                    {entry.label}
                  </label>
                  <span className="w-16 shrink-0 text-right tabular-nums text-muted-foreground">
                    {entry.exists ? formatBytes(entry.bytes) : "缺失"}
                  </span>
                  <div className="min-w-0 flex-1">
                    <PathDetails path={entry.path} />
                  </div>
                  {entry.exists ? (
                    <button
                      type="button"
                      className="shrink-0 text-muted-foreground hover:text-foreground"
                      title="在文件夹中显示"
                      aria-label={`在文件夹中显示：${entry.path}`}
                      onClick={(event) => {
                        event.preventDefault();
                        onReveal(entry.path, "select");
                      }}
                    >
                      <FolderSearch className="size-3.5" />
                    </button>
                  ) : null}
                </div>
              );
            })}
          </div>
          <div className="flex flex-wrap items-center gap-2 pt-2">
            <Button
              size="sm"
              variant="outline"
              disabled={busy || picked.length === 0}
              onClick={() => onClean(session.id, picked, false)}
            >
              <Trash2 className="size-3.5" />
              删除选中子项（{picked.length}）
            </Button>
            <span className="text-[11px] text-muted-foreground">
              删正文 → 正文缺失；删其它项 → 部分缺失；都不会自动删数据库行
            </span>
          </div>
        </div>
      ) : null}
    </div>
  );
}

import { ChevronDown, ChevronRight, FolderSearch, Trash2 } from "lucide-react";
import type { MouseEvent } from "react";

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

/** 行尾操作（宽屏列与窄屏堆叠区共用同一套按钮，避免两处文案/禁用态漂移）。 */
function ActionButtons({
  session,
  foreign,
  busy,
  onReveal,
  onClean,
}: {
  session: StorageSession;
  foreign: boolean;
  busy: boolean;
  onReveal: SessionRowProps["onReveal"];
  onClean: SessionRowProps["onClean"];
}) {
  return (
    <>
      <DemoAction>
        <Button
          size="sm"
          variant="ghost"
          disabled={busy || foreign || !(session.cwd || session.entries[0]?.path)}
          title={
            foreign
              ? "该会话的工作目录来自其它系统，无法在本机打开"
              : session.cwd
                ? `在文件管理器中打开：${formatPath(session.cwd)}`
                : "该会话没有工作目录，只能定位存储副本所在的目录"
          }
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
          className="text-danger whitespace-nowrap"
          disabled={busy || session.rowStatus === "none"}
          title={
            session.rowStatus === "none"
              ? "无数据库行，只能删除残留文件"
              : "删除数据库行 + 全部资产 + 关联成员"
          }
          onClick={() => onClean(session.id, [], true)}
        >
          <Trash2 className="size-3.5" />
          删除会话
        </Button>
      </DemoAction>
    </>
  );
}

/** 一条会话资产行：宽屏六列，窄屏把状态、体积、工作目录与操作堆到会话信息下。 */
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
  return (
    <div
      className={cn(
        "grid grid-cols-[2.5rem_minmax(0,1fr)] items-start gap-x-2 border-t border-border/50 py-1.5 transition-colors min-[1600px]:grid-cols-[2.5rem_minmax(18rem,1.4fr)_7.5rem_minmax(12rem,1fr)_7rem_11.5rem] min-[1600px]:gap-x-3 min-[1600px]:py-0",
        checked ? "bg-primary/5" : undefined,
      )}
      onClick={onRowClick}
      onContextMenu={onRowContextMenu}
    >
      <div className="flex items-center gap-1 px-1 py-2 min-[1600px]:px-2">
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

      {/* 会话信息：宽屏是第 2 列；窄屏把状态/体积/工作目录/操作堆到这里下方。 */}
      <div className="min-w-0 px-1 py-2 min-[1600px]:px-3">
        <div className="flex min-w-0 flex-wrap items-center gap-1.5 font-medium">
          <span className="break-words">{session.title || "（无标题）"}</span>
          {session.redundant ? (
            <Badge variant="secondary" className="text-[10px]">
              冗余 {session.liveCopies} 份
            </Badge>
          ) : null}
        </div>
        <div className="mt-0.5 break-all text-[11px] text-muted-foreground">
          {formatTime(session.updatedAt)}
          <span className="min-[1600px]:hidden">
            {" · "}
            {formatPath(session.cwd) || "（无工作目录）"}
          </span>
        </div>
        {subLabel ? <div className="text-[10px] text-muted-foreground/80">{subLabel}</div> : null}
        <div className="break-all font-mono text-[10px] text-muted-foreground/70">{session.id}</div>

        {/* 窄屏（< 1600px）把状态、体积、工作目录与操作全部堆叠在会话信息下。 */}
        <div className="mt-2 flex flex-wrap items-start gap-x-4 gap-y-2 border-t border-border/40 pt-2 text-[11px] min-[1600px]:hidden">
          <div className="flex flex-col gap-1">
            <span
              className={cn(
                "inline-flex w-fit items-center rounded-full border px-2 py-0.5 text-[10px]",
                PRESENCE_TONES[presence] ?? "",
              )}
            >
              {PRESENCE_LABELS[presence] ?? presence}
            </span>
            <span className="text-[10px] text-muted-foreground" title={rowStatusHint(session.rowStatus, session.files)}>
              {rowStatusLabel(session.rowStatus, session.files)}
            </span>
          </div>
          <div className="tabular-nums">
            <div className="text-xs">{formatBytes(session.bytes)}</div>
            <div className="text-[10px] text-muted-foreground">{formatCount(session.files)}</div>
          </div>
          <div className="min-w-0 basis-full sm:basis-[calc(100%-8rem)]">
            <div className="text-[10px] text-muted-foreground">工作目录</div>
            {session.cwd ? (
              <PathDetails path={formatPath(session.cwd)} />
            ) : (
              <span className="text-[11px] text-muted-foreground">（无工作目录）</span>
            )}
          </div>
          <div className="flex flex-wrap gap-2">
            <ActionButtons session={session} foreign={foreign} busy={busy} onReveal={onReveal} onClean={onClean} />
          </div>
        </div>

        {isOpen ? (
          <div className="mt-2 space-y-1 rounded-lg border border-border/60 bg-muted/20 p-2">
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
            <div className="flex flex-wrap items-center gap-2 pt-1">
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

      {/* 宽屏（≥ 1600px）列：状态 / 工作目录 / 体积 / 操作，完整可见不截断。 */}
      <div className="hidden px-3 py-3 min-[1600px]:flex min-[1600px]:flex-col min-[1600px]:gap-1">
        <span
          className={cn(
            "inline-flex w-fit items-center rounded-full border px-2 py-0.5 text-[10px]",
            PRESENCE_TONES[presence] ?? "",
          )}
        >
          {PRESENCE_LABELS[presence] ?? presence}
        </span>
        <span className="text-[10px] text-muted-foreground" title={rowStatusHint(session.rowStatus, session.files)}>
          {rowStatusLabel(session.rowStatus, session.files)}
        </span>
      </div>
      <div className="hidden min-w-0 px-3 py-3 min-[1600px]:block">
        {session.cwd ? (
          <PathDetails path={formatPath(session.cwd)} />
        ) : (
          <span className="text-[11px] text-muted-foreground">（无工作目录）</span>
        )}
      </div>
      <div className="hidden whitespace-nowrap px-3 py-3 text-right text-xs tabular-nums min-[1600px]:block">
        <div>{formatBytes(session.bytes)}</div>
        <div className="text-[10px] text-muted-foreground">{formatCount(session.files)}</div>
      </div>
      <div className="hidden px-3 py-3 min-[1600px]:flex min-[1600px]:flex-col min-[1600px]:items-end min-[1600px]:gap-1">
        <ActionButtons session={session} foreign={foreign} busy={busy} onReveal={onReveal} onClean={onClean} />
      </div>
    </div>
  );
}

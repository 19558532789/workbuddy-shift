import { useMemo, useState, type ReactNode } from "react";
import { ListSortAscending, Trash2 } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { DemoAction } from "@/components/demo-action";
import { usePersistedPreferenceState } from "@/lib/persisted-preference";
import type { StorageCleanTarget, StorageEntryKind, StorageSession } from "@/lib/types";

import {
  formatBytes,
} from "./format";
import { batchSessionPathsTargets, sessionPathsTarget } from "./clean-targets";
import {
  hiddenSelectionCount,
  invertSelection,
  rangeSelect,
  selectAllInFilter,
  summarizeSelection,
  toggleGroupSelection,
  toggleRow,
  type SelectionSummary,
} from "./selection";
import { SessionContextMenu } from "./session-context-menu";
import { SessionRow, STORAGE_GRID_STYLE } from "./session-row";
import { SelectionBar } from "./selection-bar";
import "./storage-layout.css";
import {
  SORT_KEYS,
  defaultDirFor,
  groupSessions,
  isDirectionalKey,
  isGroupingKey,
  sortSessions,
  STORAGE_SORT_PREFERENCE,
  type SortKey,
} from "./sort";

interface SessionListProps {
  sessions: StorageSession[];
  /** 一键清理会删掉的条数（服务端算，Σ(每组每账号存活数-1)）；不自己数，避免口径打架。 */
  redundantCleanable: number;
  clientRunning: boolean;
  busy: boolean;
  /** 状态筛选**受控**：页面顶部提示条的「查看这些会话」要能把它切到 `softDeleted`。 */
  filter: StatusFilter;
  onFilterChange: (filter: StatusFilter) => void;
  /** 已按外部校验刷新的 presence（外部删除后 focus 重校验的结果）。 */
  presenceOverrides: Record<string, string>;
  onClean: (sessionId: string, entries: StorageEntryKind[], deleteRow: boolean) => void;
  /** 一键清理冗余副本（同组同账号多份 → 每组保留最新一条，跨账号副本不删）。 */
  onCleanRedundant: () => void;
  /** `scope: "cwd"` 只读打开任意绝对目录（工作目录在白名单外也能开）。 */
  onReveal: (path: string, mode: "select" | "open", scope?: "storage" | "cwd") => void;
  /** R7-05：批量目标一次提交（同一档位合并成一次请求）。 */
  onBatchClean: (targets: StorageCleanTarget[]) => void;
  /** R7-07：一键清理当前档位全部已删除行（含数据库行）。 */
  onCleanSoftDeleted: () => void;
  /** 当前档位软删除条数（动作栏入口的 N）：取 `scan.sessions.counts.softDeleted`。 */
  softDeletedCount: number;
  /** 当前档位名（国内版 / 国际版），按钮文案带上。 */
  variantLabel: string;
  /** 初始展开的行（深链/测试预置；正常交互仍由行内箭头切换）。 */
  initialExpandedId?: string | null;
}

export type StatusFilter = "all" | "live" | "softDeleted" | "orphan" | "redundant" | "missing";

/** 非分组模式下的渲染截断：选择 / 全选仍作用于完整筛选结果，不受此限（R7-05）。 */
const RENDER_LIMIT = 200;

/** 分组模式下每个组一次渲染多少行（组内「显示更多」翻页，不套整表 200 条截断）。 */
const GROUP_PAGE_SIZE = 50;

/** 右键菜单的锚点：`x` / `y` 是视口坐标，用它把菜单放在光标处。 */
interface MenuAnchor {
  id: string;
  x: number;
  y: number;
}

/** 会话资产：行级多选 + 右键批量清理；可展开逐文件勾选单条清理。 */
export function SessionList({
  sessions,
  redundantCleanable,
  clientRunning,
  busy,
  filter,
  onFilterChange,
  presenceOverrides,
  onClean,
  onCleanRedundant,
  onReveal,
  onBatchClean,
  onCleanSoftDeleted,
  softDeletedCount,
  variantLabel,
  initialExpandedId = null,
}: SessionListProps) {
  const [query, setQuery] = useState("");
  const [expanded, setExpanded] = useState<string | null>(initialExpandedId);
  const [selection, setSelection] = useState<Record<string, StorageEntryKind[]>>({});
  const [rowSelection, setRowSelection] = useState<ReadonlySet<string>>(new Set());
  const [anchorId, setAnchorId] = useState<string | null>(null);
  const [menu, setMenu] = useState<MenuAnchor | null>(null);
  const [groupPages, setGroupPages] = useState<Record<string, number>>({});
  const [sortPreference, setSortPreference] = usePersistedPreferenceState(STORAGE_SORT_PREFERENCE);

  const visible = useMemo(() => {
    const text = query.trim().toLowerCase();
    return sessions.filter((session) => {
      const presence = presenceOverrides[session.id] ?? session.presence;
      if (filter === "live" && session.rowStatus !== "live") return false;
      if (filter === "softDeleted" && session.rowStatus !== "softDeleted") return false;
      if (filter === "orphan" && presence !== "orphan") return false;
      if (filter === "redundant" && !session.redundant) return false;
      if (filter === "missing" && presence === "present") return false;
      if (!text) return true;
      return (
        session.title.toLowerCase().includes(text) ||
        session.id.toLowerCase().includes(text) ||
        session.cwd.toLowerCase().includes(text)
      );
    });
  }, [sessions, query, filter, presenceOverrides]);

  const visibleIds = useMemo(() => visible.map((session) => session.id), [visible]);

  // 先筛后排：排序只影响呈现顺序，不影响「当前筛选 N 条」与选择集合。
  const sorted = useMemo(
    () => sortSessions(visible, sortPreference.key, sortPreference.dir),
    [visible, sortPreference.key, sortPreference.dir],
  );

  const grouped = isGroupingKey(sortPreference.key);
  const groups = useMemo(
    () => (grouped ? groupSessions(sorted, sortPreference.key) : []),
    [grouped, sorted, sortPreference.key],
  );
  const shown = grouped ? [] : sorted.slice(0, RENDER_LIMIT);

  const summary: SelectionSummary = useMemo(
    () => summarizeSelection(sessions, rowSelection),
    [sessions, rowSelection],
  );
  const hiddenCount = useMemo(
    () => hiddenSelectionCount(visible, rowSelection),
    [visible, rowSelection],
  );

  const allVisibleSelected = visible.length > 0 && visible.every((s) => rowSelection.has(s.id));
  const someVisibleSelected = visible.some((s) => rowSelection.has(s.id));

  /** 行点击的三态语义：Shift 范围选 / Ctrl·Cmd 反选 / 普通点击反选并落锚点。 */
  function handleRowClick(
    event: { shiftKey: boolean; ctrlKey: boolean; metaKey: boolean; target: EventTarget | null },
    session: StorageSession,
  ) {
    // 行内按钮、勾选框、展开箭头、链接是自己处理的事件，不能被行选择吞掉。
    const target = event.target;
    if (target instanceof Element && target.closest("button,input,label,a,select")) return;
    if (event.shiftKey) {
      setRowSelection((current) => rangeSelect(visibleIds, anchorId, session.id, current));
    } else {
      setRowSelection((current) => toggleRow(current, session.id));
    }
    setAnchorId(session.id);
  }

  function handleHeaderToggle() {
    setRowSelection((current) =>
      allVisibleSelected ? invertSelection(visibleIds, current) : selectAllInFilter(visible, current),
    );
  }

  function toggleEntry(sessionId: string, kind: StorageEntryKind) {
    setSelection((current) => {
      const picked = current[sessionId] ?? [];
      const next = picked.includes(kind)
        ? picked.filter((item) => item !== kind)
        : [...picked, kind];
      return { ...current, [sessionId]: next };
    });
  }

  function handleSortKeyChange(key: SortKey) {
    // 换键就回到该键的默认方向：固定顺序键本来就不看方向，可翻转键默认「大的在前」。
    setSortPreference({ key, dir: defaultDirFor(key) });
  }

  /** 选中项 → 批量目标；语义由 `mode` 决定（删行 / 只清文件）。 */
  function selectedTargets(mode: "deleteRow" | "filesOnly"): StorageCleanTarget[] {
    return batchSessionPathsTargets(sessions, rowSelection, mode);
  }

  function renderRow(session: StorageSession) {
    const presence = presenceOverrides[session.id] ?? session.presence;
    const isOpen = expanded === session.id;
    const picked = selection[session.id] ?? [];
    const checked = rowSelection.has(session.id);
    return (
      <SessionRow
        key={session.id}
        session={session}
        presence={presence}
        isOpen={isOpen}
        picked={picked}
        checked={checked}
        busy={busy}
        onReveal={onReveal}
        onClean={onClean}
        onToggleExpand={() => setExpanded(isOpen ? null : session.id)}
        onToggleRow={() => setRowSelection((current) => toggleRow(current, session.id))}
        onToggleEntry={toggleEntry}
        onRowClick={(event) => handleRowClick(event, session)}
        onRowContextMenu={(event) => {
          event.preventDefault();
          // 右键未选中的行时先把它纳入选择：否则「删除会话」删的东西和用户点的那行不一致。
          if (!rowSelection.has(session.id)) {
            setRowSelection((current) => {
              const next = new Set(current);
              next.add(session.id);
              return next;
            });
          }
          setAnchorId(session.id);
          setMenu({ id: session.id, x: event.clientX, y: event.clientY });
        }}
      />
    );
  }

  const menuSession = menu === null ? undefined : sessions.find((item) => item.id === menu.id);
  const sortHint = SORT_KEYS.find((item) => item.key === sortPreference.key)?.hint ?? "";

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-2">
        <Input
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          placeholder="搜索标题 / 会话 id / 工作目录"
          className="h-9 w-full max-w-xs"
        />
        <div className="flex flex-wrap gap-1">
          {(
            [
              ["all", "全部"],
              ["live", "存活"],
              ["softDeleted", "客户端已删除"],
              ["orphan", "孤儿"],
              ["redundant", "冗余副本"],
              ["missing", "不完整"],
            ] as [StatusFilter, string][]
          ).map(([value, label]) => (
            <Button
              key={value}
              size="sm"
              variant={filter === value ? "secondary" : "ghost"}
              onClick={() => onFilterChange(value)}
            >
              {label}
            </Button>
          ))}
        </div>
        <Select value={sortPreference.key} onValueChange={(value) => handleSortKeyChange(value as SortKey)}>
          <SelectTrigger
            size="sm"
            className="w-auto min-w-28 gap-1.5 bg-background text-xs"
            aria-label="排序方式"
            title={sortHint}
          >
            <ListSortAscending className="size-4" aria-hidden="true" />
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {SORT_KEYS.map((item) => (
              <SelectItem key={item.key} value={item.key}>
                {item.label}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        {isDirectionalKey(sortPreference.key) ? (
          <Button
            size="sm"
            variant="ghost"
            className="text-xs text-muted-foreground"
            onClick={() =>
              setSortPreference({
                ...sortPreference,
                dir: sortPreference.dir === "desc" ? "asc" : "desc",
              })
            }
            title="切换升 / 降序"
          >
            {sortPreference.dir === "desc" ? "降序" : "升序"}
          </Button>
        ) : (
          <span className="text-xs text-muted-foreground" title={sortHint}>
            固定顺序
          </span>
        )}
        <span className="text-xs text-muted-foreground">
          共 {visible.length} 条
          {!grouped && shown.length < visible.length ? `，显示前 ${shown.length} 条` : ""}
        </span>
        {summary.count > 0 ? (
          <span className="text-xs text-muted-foreground">
            已选 {summary.count} 条{hiddenCount > 0 ? "（含未显示）" : ""}
          </span>
        ) : null}
        <DemoAction className="ml-auto">
          <Button
            size="sm"
            variant="outline"
            className="text-danger"
            disabled={busy || clientRunning || redundantCleanable === 0}
            title={
              clientRunning
                ? "客户端正在运行：请先退出 WorkBuddy 客户端再清理"
                : redundantCleanable === 0
                  ? "没有检测到冗余副本（同组同账号多份才算冗余）"
                  : `删除 ${redundantCleanable} 条同账号重复副本，每组保留最新一条；跨账号的合法副本不会删除`
            }
            onClick={onCleanRedundant}
          >
            <Trash2 className="size-3.5" />
            一键清理冗余副本{redundantCleanable > 0 ? `（${redundantCleanable} 条）` : ""}
          </Button>
        </DemoAction>
      </div>

      {clientRunning ? (
        <div className="rounded-lg border border-warning-border bg-warning-soft px-3 py-2 text-xs text-warning-foreground">
          客户端正在运行：会话清理会被拒绝。请先退出 WorkBuddy 客户端再操作（单文件勾选、一键清理冗余副本同样要求退出）。
        </div>
      ) : null}

      <div
        className="wb-storage-table overflow-hidden rounded-xl border border-border/60"
        style={STORAGE_GRID_STYLE}
      >
        {/* 表头与行共用 `.wb-storage-grid` + 同一组列变量（见 storage-layout.css）。 */}
        <div className="wb-storage-grid wb-storage-header bg-muted/40 px-1 text-[11px] text-muted-foreground">
          <div className="px-1 py-2">
            <Checkbox
              checked={allVisibleSelected ? true : someVisibleSelected ? "indeterminate" : false}
              aria-label="全选当前筛选结果"
              title={`全选当前筛选的全部 ${visible.length} 条（不受 200 条渲染截断限制）`}
              onCheckedChange={handleHeaderToggle}
            />
          </div>
          <div className="px-1 py-2 text-left font-medium">会话</div>
          {/* 窄容器第三列：只有「操作」标签；宽容器隐藏，让状态/目录/体积/操作各占一列。 */}
          <div className="wb-compact-only px-1 py-2 text-right font-medium">操作</div>
          <div className="wb-wide-only px-2 py-2 text-left font-medium">状态</div>
          <div className="wb-wide-only px-2 py-2 text-left font-medium">工作目录</div>
          <div className="wb-wide-only px-2 py-2 text-right font-medium">体积</div>
          <div className="wb-wide-only px-2 py-2 text-right font-medium">操作</div>
        </div>
        <div>
          {grouped
            ? groups.flatMap((group) => {
                const pageKey = `${sortPreference.key}:${group.key}`;
                const limit = groupPages[pageKey] ?? GROUP_PAGE_SIZE;
                const pageSessions = group.sessions.slice(0, limit);
                const remaining = group.sessions.length - pageSessions.length;
                const groupIds = group.sessions.map((session) => session.id);
                const selectedInGroup = groupIds.filter((id) => rowSelection.has(id)).length;
                const allInGroup = selectedInGroup === groupIds.length && groupIds.length > 0;
                const rows: ReactNode[] = [
                  <div key={`group-${pageKey}`} className="border-t border-border/60 bg-muted/30 px-2 py-2">
                    <div className="flex flex-wrap items-center gap-2">
                      <Checkbox
                        checked={allInGroup ? true : selectedInGroup > 0 ? "indeterminate" : false}
                        onCheckedChange={() =>
                          setRowSelection((current) => toggleGroupSelection(current, groupIds))
                        }
                        aria-label={`全选本组 ${group.label}（${group.count} 条）`}
                        title={`全选本组全部 ${group.count} 条（与整表选择互不串扰）`}
                      />
                      <span className="font-medium">{group.label}</span>
                      <span className="text-[11px] text-muted-foreground">
                        {group.count} 条 · {formatBytes(group.bytes)}
                        {group.rowOnly > 0 ? ` · 其中 ${group.rowOnly} 条仅数据库行` : ""}
                      </span>
                      {selectedInGroup > 0 ? (
                        <span className="text-[11px] text-muted-foreground">
                          已选本组 {selectedInGroup} 条
                        </span>
                      ) : null}
                    </div>
                  </div>,
                ];
                rows.push(...pageSessions.map(renderRow));
                if (remaining > 0) {
                  rows.push(
                    <div key={`more-${pageKey}`} className="border-t border-border/50 px-3 py-2 text-center">
                      <Button
                        size="sm"
                        variant="ghost"
                        className="text-xs"
                        onClick={() =>
                          setGroupPages((current) => ({
                            ...current,
                            [pageKey]: limit + GROUP_PAGE_SIZE,
                          }))
                        }
                      >
                        显示本组更多（还有 {remaining} 条未显示，全选本组仍覆盖全部{" "}
                        {group.count} 条）
                      </Button>
                    </div>,
                  );
                }
                return rows;
              })
            : shown.map(renderRow)}
        </div>
      </div>

      {summary.count > 0 ? (
        <SelectionBar
          summary={summary}
          hiddenCount={hiddenCount}
          softDeletedCount={softDeletedCount}
          variantLabel={variantLabel}
          disabled={busy || clientRunning}
          onDeleteRow={() => onBatchClean(selectedTargets("deleteRow"))}
          onFilesOnly={() => onBatchClean(selectedTargets("filesOnly"))}
          onCleanSoftDeleted={onCleanSoftDeleted}
        />
      ) : null}

      {menuSession && menu !== null ? (
        <SessionContextMenu
          session={menuSession}
          open
          anchor={{ x: menu.x, y: menu.y }}
          selectedCount={summary.count}
          onOpenChange={(open) => {
            if (!open) setMenu(null);
          }}
          onSelectOnly={() => {
            setRowSelection(new Set([menuSession.id]));
            setAnchorId(menuSession.id);
            setMenu(null);
          }}
          onInvert={() => {
            setRowSelection((current) => invertSelection(visibleIds, current));
            setMenu(null);
          }}
          onSelectAllFiltered={() => {
            setRowSelection((current) => selectAllInFilter(visible, current));
            setMenu(null);
          }}
          onClear={() => {
            setRowSelection(new Set());
            setMenu(null);
          }}
          onDeleteRow={() => {
            // 右键的行在多选内 → 整批一起删；否则只删这一行（符合资源管理器惯例）。
            onBatchClean(
              rowSelection.has(menuSession.id)
                ? selectedTargets("deleteRow")
                : [sessionPathsTarget(menuSession, "deleteRow")],
            );
            setMenu(null);
          }}
          onFilesOnly={() => {
            onBatchClean(
              rowSelection.has(menuSession.id)
                ? selectedTargets("filesOnly")
                : [sessionPathsTarget(menuSession, "filesOnly")],
            );
            setMenu(null);
          }}
          onReveal={() => {
            onReveal(
              menuSession.cwd || menuSession.entries[0]?.path || "",
              "open",
              menuSession.cwd ? "cwd" : "storage",
            );
            setMenu(null);
          }}
          busy={busy}
        />
      ) : null}
    </div>
  );
}

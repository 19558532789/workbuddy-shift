/**
 * 总览页的工具栏：汇总 pill + 筛选 + 排序（R14 T02）。
 *
 * # 三块的职责边界
 *
 * - **汇总 pill**：永远按全库算（`summarizeOverview` 在页面里对全库行调用一次），
 *   顺序固定「需重登 → 7 天内 → 积分异常 → 共 N」，不随筛选跳动；
 * - **筛选**：一次性浏览意图，不持久化（规格 §6 只要求排序持久化）；
 * - **排序**：6 种，选择持久化到 `overview-prefs.ts` 的偏好键，下次打开还是这个顺序。
 *
 * 三块在窄屏都换行（`flex-wrap`），375 宽度下不出现横向滚动。
 */

import { Check } from "lucide-react";

import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { cn } from "@/lib/utils";

import {
  OVERVIEW_FILTERS,
  OVERVIEW_FILTER_LABELS,
  OVERVIEW_SORT_KEYS,
  OVERVIEW_SORT_LABELS,
  overviewPills,
  type OverviewFilter,
  type OverviewSortKey,
  type OverviewSummary,
} from "./overview-sort";

/** pill 的语气 → 类名（`danger` / `warning` 用淡底强调，`info` 是「都正常」的正反馈）。 */
const PILL_TONE_CLASS = {
  danger: "border-danger-border bg-danger-soft text-danger",
  warning: "border-warning-border bg-warning-soft text-warning",
  info: "border-primary/30 bg-primary-soft text-primary-soft-foreground",
  neutral: "border-border/60 bg-card text-foreground",
} as const;

export interface OverviewToolbarProps {
  summary: OverviewSummary;
  filter: OverviewFilter;
  onFilterChange: (filter: OverviewFilter) => void;
  sort: OverviewSortKey;
  onSortChange: (sort: OverviewSortKey) => void;
  /** 「全部正常」时附一句最近一轮保活时间；`null` = 不加这句。 */
  lastCycleText: string | null;
}

/** 工具栏。 */
export function OverviewToolbar({
  summary,
  filter,
  onFilterChange,
  sort,
  onSortChange,
  lastCycleText,
}: OverviewToolbarProps) {
  const pills = overviewPills(summary);

  return (
    <div className="mb-1 flex flex-wrap items-center gap-x-2 gap-y-2" data-overview-toolbar>
      <div className="flex min-w-0 flex-wrap items-center gap-1.5" role="group" aria-label="全库汇总">
        {pills.map((pill) => (
          <span
            key={pill.key}
            className={cn(
              "inline-flex items-center gap-1 whitespace-nowrap rounded-full border px-3 py-[3px] text-[12.5px]",
              PILL_TONE_CLASS[pill.tone],
            )}
            data-overview-pill={pill.key}
          >
            {pill.key === "total" ? (
              <>
                共 <b className="tabular-nums">{pill.value}</b> 个账号
              </>
            ) : pill.key === "healthy" ? (
              <>
                <b className="tabular-nums">{pill.value}</b> 个账号都正常
              </>
            ) : (
              <>
                {pill.label} <b className="tabular-nums">{pill.value}</b>
              </>
            )}
          </span>
        ))}
        {lastCycleText ? (
          <span className="text-[11.5px] text-muted-foreground" data-overview-last-cycle>
            最近一轮保活 {lastCycleText} 完成
          </span>
        ) : null}
      </div>

      <div
        role="group"
        aria-label="筛选账号"
        className="inline-flex flex-wrap items-center gap-1 rounded-[10px] border border-border/60 bg-card p-[3px]"
      >
        {OVERVIEW_FILTERS.map((option) => (
          <Button
            key={option}
            type="button"
            size="sm"
            variant={filter === option ? "secondary" : "ghost"}
            aria-pressed={filter === option}
            className={cn(
              "h-6 rounded-[7px] px-2.5 text-[12.5px] font-normal",
              filter === option && "bg-primary text-primary-foreground hover:bg-primary/90",
            )}
            onClick={() => onFilterChange(option)}
          >
            {OVERVIEW_FILTER_LABELS[option]}
          </Button>
        ))}
      </div>

      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button
            type="button"
            size="sm"
            variant="outline"
            className="h-8 gap-1.5 rounded-[10px] px-2.5 text-[12.5px] font-normal"
            aria-label={`排序：${OVERVIEW_SORT_LABELS[sort]}`}
            data-overview-sort-trigger
          >
            排序：{OVERVIEW_SORT_LABELS[sort]}
            <span aria-hidden="true" className="text-muted-foreground">
              ▾
            </span>
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="w-[190px] rounded-[10px]">
          {OVERVIEW_SORT_KEYS.map((key, index) => (
            <span key={key} className="block">
              {/* 前三项（需处理 / 到期 / 最近活动）与后三项之间有一条分隔线，与规格的下拉分组一致。 */}
              {index === 3 ? <DropdownMenuSeparator /> : null}
              <DropdownMenuItem
                className={cn("gap-2 rounded-[7px] text-[12.5px]", sort === key && "bg-primary-soft text-primary-soft-foreground")}
                onSelect={() => onSortChange(key)}
                data-overview-sort-option={key}
              >
                {OVERVIEW_SORT_LABELS[key]}
                {sort === key ? <Check className="ml-auto size-3.5" aria-hidden="true" /> : null}
              </DropdownMenuItem>
            </span>
          ))}
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  );
}

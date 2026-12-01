import { ChevronLeft, ChevronRight } from "lucide-react";

import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Button } from "@/components/ui/button";
import {
  usePersistedPreferenceState,
  type PersistedPreferenceOptions,
} from "@/lib/persisted-preference";

/**
 * 明细表每页条数。`all` 表示不切页，一次渲染全部。
 *
 * 存字符串而不是数字：`all` 无法用数字表达，存字符串也让 localStorage 里的值自解释。
 */
export type PageSize = 10 | 20 | 50 | 100 | 200 | "all";

/** 可选档位；顺序即下拉菜单顺序。 */
export const PAGE_SIZE_OPTIONS: readonly PageSize[] = [10, 20, 50, 100, 200, "all"];

/** 默认 50 条：一屏放不下但有足够上下文，且不会像「全部」那样一次渲染两百多行。 */
export const DEFAULT_PAGE_SIZE: PageSize = 50;

/** 下拉里显示的文案。 */
export function pageSizeLabel(size: PageSize): string {
  return size === "all" ? "全部" : `${size} 条/页`;
}

function parsePageSize(raw: string): PageSize | null {
  if (raw === "all") return "all";
  const parsed = Number(raw);
  return (PAGE_SIZE_OPTIONS as readonly unknown[]).includes(parsed) ? (parsed as PageSize) : null;
}

/**
 * 每页条数的偏好：**积分明细与请求用量共用同一个键**。
 *
 * 两页是同一张卡片里的两个 Tab，用户在一个 Tab 里选了「100 条/页」，切到另一个
 * Tab 时不该退回 50——那是同一个「我想一次看多少」的意图。
 */
export const DetailPageSizePreference: PersistedPreferenceOptions<PageSize> = {
  key: "workbuddy-shift.credit-detail-page-size",
  fallback: DEFAULT_PAGE_SIZE,
  parse: parsePageSize,
  serialize: (value) => String(value),
  eventName: "workbuddy-shift:credit-detail-page-size-changed",
};

/** 读取并订阅每页条数偏好（两页共用）。 */
export function useDetailPageSize(): [PageSize, (size: PageSize) => void] {
  return usePersistedPreferenceState(DetailPageSizePreference);
}

/** 某一页的真实条数：`all` 时等于总数。 */
export function pageSizeValue(size: PageSize, total: number): number {
  return size === "all" ? Math.max(total, 1) : size;
}

/** 切片所需的全部派生值，抽成纯函数便于单测。 */
export interface PageSlice<T> {
  /** 已裁剪到有效范围后的页码（0 基）。 */
  page: number;
  pageCount: number;
  /** 本页起止下标（`start` 含、`end` 不含）。 */
  start: number;
  end: number;
  rows: T[];
}

/**
 * 按 `size` 切出第 `page` 页。
 *
 * 页码越界（换了筛选条件、数据变少）时夹回最后一页而不是回退到空表：调用方通常
 * 也会在条件下变化时把页码重置为 0，这里是兜底，避免出现「明明有数据却显示空」。
 */
export function slicePage<T>(rows: readonly T[], page: number, size: PageSize): PageSlice<T> {
  const perPage = pageSizeValue(size, rows.length);
  const pageCount = Math.max(1, Math.ceil(rows.length / perPage));
  const safePage = Math.min(Math.max(page, 0), pageCount - 1);
  const start = safePage * perPage;
  const end = Math.min(start + perPage, rows.length);
  return { page: safePage, pageCount, start, end, rows: rows.slice(start, end) };
}

/**
 * 明细表底部的分页条：左边「第 a–b 条，共 N 条」+ 每页条数下拉，右边翻页。
 *
 * 条数不足一页时**仍然渲染**：用户需要看到「共 212 条」这个事实，也需要能改每页条数。
 * 只有一页时隐藏翻页按钮，但保留「x / y」以外的信息量。
 */
export function TablePager({
  total,
  slice,
  size,
  onSizeChange,
  onPageChange,
}: {
  total: number;
  slice: PageSlice<unknown>;
  size: PageSize;
  onSizeChange: (size: PageSize) => void;
  onPageChange: (page: number) => void;
}) {
  if (total === 0) return null;
  const multiPage = slice.pageCount > 1;
  return (
    <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-2 border-t border-border/60 px-4 py-2 text-[11px] text-muted-foreground sm:px-5">
      <span className="min-w-0 tabular-nums">
        第 {slice.start + 1}–{slice.end} 条，共 {total} 条
      </span>
      <div className="flex items-center gap-2">
        <Select value={String(size)} onValueChange={(value) => onSizeChange(parsePageSize(value) ?? DEFAULT_PAGE_SIZE)}>
          <SelectTrigger size="sm" className="h-7 cursor-pointer text-[11px]" aria-label="每页显示条数">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {PAGE_SIZE_OPTIONS.map((option) => (
              <SelectItem key={String(option)} value={String(option)} className="text-xs">
                {pageSizeLabel(option)}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        {multiPage && (
          <>
            <Button
              variant="ghost"
              size="sm"
              className="h-7 px-2 text-[11px]"
              disabled={slice.page === 0}
              onClick={() => onPageChange(slice.page - 1)}
            >
              <ChevronLeft className="size-3.5" />
              上一页
            </Button>
            <span className="tabular-nums">
              {slice.page + 1} / {slice.pageCount}
            </span>
            <Button
              variant="ghost"
              size="sm"
              className="h-7 px-2 text-[11px]"
              disabled={slice.page >= slice.pageCount - 1}
              onClick={() => onPageChange(slice.page + 1)}
            >
              下一页
              <ChevronRight className="size-3.5" />
            </Button>
          </>
        )}
      </div>
    </div>
  );
}

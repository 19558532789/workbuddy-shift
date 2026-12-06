import { Info } from "lucide-react";

import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";

interface InfoHintProps {
  /**
   * 浮层里逐段展示的说明。空字符串 / `null` / `undefined` 会被过滤，
   * 因此调用方可以直接把「可能没有」的提示（未合并、无历史行等）丢进来；
   * 全部为空时整个图标不渲染，不会留一个点不出东西的入口。
   */
  lines: Array<string | null | undefined>;
  /** 入口的无障碍名称，读屏用户会先听到它。 */
  label?: string;
  className?: string;
}

/**
 * 过滤空行并按文案精确去重。
 *
 * 去重不只是省地方：这份列表同时充当 React 的 `key`，调用方把同一句话传两遍时
 * （动态口径与静态说明偶尔会重合成一句话）重复 key 会让 React 报警，并且把同一段话
 * 渲染成两个段落。导出成纯函数是为了让单测能直接断言这份列表——浮层内容由 Radix
 * 的 Portal 承载，只在客户端挂载，静态渲染结果里看不到它。
 */
export function hintLines(lines: Array<string | null | undefined>): string[] {
  const kept = lines.filter((line): line is string => Boolean(line && line.trim()));
  return Array.from(new Set(kept));
}

/**
 * 页头灰色小字的「收起版」：默认只留一行摘要，细节挂在图标浮层里。
 *
 * 为什么用 Tooltip 而不是常驻段落：统计页页头原先最多叠 4~5 行 11px 说明，
 * 首屏的大半高度被解释性文字占掉。行为上也不该删——「与另一个标签页数字重叠」
 * 「未归属含 CLI 用量」这类口径一旦不写，用户会把重叠当成重复计费、把筛选当成 bug。
 * 所以保留全部文案，只是折进悬停入口。
 *
 * 触发按钮是真 `<button>`：Tooltip 依赖 focus 打开，纯 span 会让键盘用户拿不到内容。
 */
export function InfoHint({ lines, label = "口径说明", className }: InfoHintProps) {
  const items = hintLines(lines);
  if (items.length === 0) return null;

  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <button
          type="button"
          aria-label={label}
          className={cn(
            // 命中区按 WCAG 2.5.8 做到 24px（图标本身仍是 14px）：`size-4` 的 16px 按钮
            // 鼠标要瞄、触控板上很容易落空。多出来的 8px 用 `-m-1` 的负边距还回去，
            // 布局占位仍是 16px —— 直接放大占位会把页头这行 `leading-5` 撑开，整页页头跟着变高。
            "inline-flex size-6 -m-1 shrink-0 cursor-help items-center justify-center rounded-full align-middle text-muted-foreground/60 transition-colors hover:text-foreground focus-visible:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
            className,
          )}
        >
          <Info className="size-3.5" aria-hidden="true" />
        </button>
      </TooltipTrigger>
      <TooltipContent className="max-w-sm space-y-1.5 text-left leading-5">
        {items.map((line) => (
          <p key={line}>{line}</p>
        ))}
      </TooltipContent>
    </Tooltip>
  );
}

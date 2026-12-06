import { InfoHint } from "@/components/info-hint";
import { cn } from "@/lib/utils";

interface StatsCaliberLineProps {
  /** 动态口径串；为空时退回一句静态兜底标签（首屏加载中 / 取数失败没有动态口径可写）。 */
  text: string | null | undefined;
  /** 折进浮层的逐段说明；空项由 `InfoHint` 过滤，全空时只留可见文案、不留点不出东西的图标。 */
  lines: Array<string | null | undefined>;
  className?: string;
}

/**
 * 统计页页头那行 11px 灰字：动态口径摘要 + 「口径说明」入口。
 *
 * **这一行永远渲染，条件判断留在调用方。** 取数结果（积分页的 `stats`、Token 页的
 * `source`）为空时，静态口径与被折叠的诊断（月份退化说明、三段取数耗时）恰恰最需要能
 * 点开，所以行本身不能带 `stats ? … : null` 这类分支。抽成组件不只是去重：分支搬到
 * 调用方之后，「行不依赖取数结果」就成了一条可以直接断言的组件契约
 * （见 `stats-caliber-line.test.tsx`），不必去锁页面源码的形状——那种字符串断言既脆，
 * 也照不到「谁又把整行包回条件里」。
 *
 * 兜底文案是「口径说明」而不是与 `aria-label` 同名的「统计口径说明」：可见文本必须是
 * 无障碍名称的子串（WCAG 2.5.3「label in name」），顺带也让读屏不必把同一句话读两遍。
 *
 * 类名与两页原先内联的 `<p>` 逐字一致，DOM 仍是 `<p><span/><button/></p>`：
 * 这次抽取只搬位置，不改呈现。
 */
export function StatsCaliberLine({ text, lines, className }: StatsCaliberLineProps) {
  // 全空白也算「没有动态口径」：`dataRange === "all"` 之类的分支会拼出空串。
  const shown = text && text.trim() ? text : "口径说明";
  return (
    <p
      className={cn(
        "mt-1 flex max-w-2xl flex-wrap items-center gap-x-1.5 text-[11px] leading-5 text-muted-foreground",
        className,
      )}
    >
      <span>{shown}</span>
      <InfoHint label="统计口径说明" lines={lines} />
    </p>
  );
}

import { type ReactElement, type ReactNode } from "react";
import { ChevronDown, RotateCcw } from "lucide-react";
import { AccordionContent, AccordionItem, AccordionTrigger } from "@/components/ui/accordion";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { cn } from "@/lib/utils";
import { DemoAction } from "@/components/demo-action";
import { NumberFieldSpec } from "./helpers";

interface SettingsGroupProps {
  id: string;
  title: string;
  children: ReactNode;
}

/**
 * 折叠面板的底部分隔线。
 *
 * 用伪元素而不是 border：面板自身无边距，border 会从卡片边缘拉到边缘，与其它行
 * （左右各缩进 mx-4 / sm:mx-5）的线对不齐。线要跟着整块内容走，标题与内容之间不留线。
 * 末行不传此项，但面板仍须保留 relative——行尾箭头是绝对定位，缺定位祖先会飘到页面上。
 */
const ACCORDION_DIVIDER =
  "after:absolute after:inset-x-4 after:bottom-0 after:h-px after:bg-border/50 sm:after:inset-x-5";

/**
 * 合并卡里的一段：小标题 + 该段的内容。
 *
 * 合并多个小卡片时，段标题必须留在卡**内部**（不能提成新的 `SettingsGroup`），
 * 否则卡片数没减少、只是换了个位置。`id` 承接被合并前的节锚点：旧深链
 * （`/settings#settings-error-log`）跳到这个 id 上，仍然落在同一张卡里对应的那一段。
 */
/**
 * 合并卡里的段：`title` 为空表示**不渲染段标题**，只靠分隔线区分。
 *
 * 只有一行内容的段不需要小标题——标题会和那一行的行标题几乎重复
 * （「切换账号时的归档」+「切换账号时默认勾选归档同步」），读起来像同一句话说两遍。
 */
export interface SettingsCardSection {
  id: string;
  /** 段标题；空字符串 = 不显示标题，只留锚点与分隔线。 */
  title: string;
  children: ReactNode;
}

export function SettingsGroup({ id, title, children }: SettingsGroupProps) {
  return (
    <section className="min-w-0 space-y-2.5" aria-labelledby={id}>
      <div className="px-1">
        {/*
          `scroll-mt-24`：这一行就是目录跳转与 `#hash` 深链的落点。滚动到「贴顶」会被
          sticky 的应用顶栏盖住标题（跳过去只看到半张卡片），留出顶栏高度的余量。
        */}
        <h2 id={id} className="scroll-mt-24 text-[13px] font-medium leading-5">
          {title}
        </h2>
      </div>
      <Card className="min-w-0 gap-0 overflow-hidden rounded-xl py-0 shadow-none">{children}</Card>
    </section>
  );
}

/**
 * 段标题：卡片内的小标题，比节标题轻一档。
 *
 * 视觉上是**分隔标签**而不是第二个标题：灰底、小一号、不加粗，读者把它当「这一块讲什么」
 * 的提示，不会和下面的行标题抢层级。标题为空时只留一个锚点占位（深链要能落上来）。
 */
function SectionHeading({ id, title }: { id: string; title: string }) {
  if (!title) {
    // 无标题段：锚点仍要挂在 DOM 上，旧深链才能定位到这一段。
    return <span id={id} className="block scroll-mt-24" aria-hidden="true" />;
  }
  return (
    <div className="bg-muted/20 px-4 py-1.5 sm:px-5">
      <h3 id={id} className="scroll-mt-24 text-[11px] font-normal leading-4 text-muted-foreground">
        {title}
      </h3>
    </div>
  );
}

/**
 * 合并后的卡片：一张 `Card` 里放多段，每段带小标题。
 *
 * 与 `SettingsGroup` 的区别只在「节标题是否在卡外」——这里只有一个节标题，
 * 段标题在卡内，所以卡片总数真的减少了，而不是把小卡片堆成一列。
 * `legacyIds` 里的每个旧 id 都挂到对应段上，旧深链继续可用。
 */
export function SettingsMergedCard({
  id,
  title,
  sections,
}: {
  id: string;
  title: string;
  sections: SettingsCardSection[];
}) {
  return (
    <SettingsGroup id={id} title={title}>
      {sections.map((section, index) => (
        <div key={section.id} className={cn("min-w-0", index > 0 && "border-t border-border/50")}>
          <SectionHeading id={section.id} title={section.title} />
          {section.children}
        </div>
      ))}
    </SettingsGroup>
  );
}

function SettingsRow({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <div
      className={cn(
        "mx-4 flex min-w-0 items-center justify-between gap-3 border-b border-border/50 px-0 py-2.5 sm:mx-5",
        className,
      )}
    >
      {children}
    </div>
  );
}

interface SettingsFieldRowProps {
  label: ReactNode;
  description?: ReactNode;
  htmlFor?: string;
  children: ReactNode;
  className?: string;
  operational?: boolean;
}

export function SettingsFieldRow({
  label,
  description,
  htmlFor,
  children,
  className,
  operational = false,
}: SettingsFieldRowProps) {
  return (
    <SettingsRow className={cn("flex-col items-stretch gap-2 sm:flex-row sm:items-center", className)}>
      <div className="min-w-0 flex-1">
        {htmlFor ? (
          <Label htmlFor={htmlFor} className="text-[13px] leading-4">
            {label}
          </Label>
        ) : (
          <div className="text-[13px] font-medium leading-4">{label}</div>
        )}
        {description && (
          <p className="mt-0.5 text-xs leading-4 text-muted-foreground/75">{description}</p>
        )}
      </div>
      <div className="flex min-w-0 w-full shrink-0 justify-end sm:w-auto">
        {operational ? <DemoAction className="w-full sm:w-auto">{children as ReactElement}</DemoAction> : children}
      </div>
    </SettingsRow>
  );
}

/** 展开内容的内嵌卡片：与外层行同一左右缩进，内部各行自带分隔线。 */
export const INSET_PANEL = "mx-4 rounded-lg bg-foreground/[0.04] px-3 py-1 sm:mx-5";
/** 放进内嵌卡片的参数行：去掉外层缩进，改由卡片统一提供。 */
export const PANEL_ROW = "mx-0 sm:mx-0";

interface AccordionSettingsRowProps {
  value: string;
  label: ReactNode;
  description?: ReactNode;
  /** 行内常驻操作（开关、按钮等）；有值时箭头改画在行尾，避开操作区。 */
  actions?: ReactNode;
  /** 是否带底部分隔线；末行传 false。 */
  divider?: boolean;
  children: ReactNode;
}

/**
 * 手风琴设置行：标题可点展开，展开内容在其下方。
 *
 * 行内带 Switch / Button 时触发区只能覆盖标题（button 不能嵌套 button），
 * 此时关掉触发区自带箭头、绝对定位到行尾，避免它落在标题与控件之间。
 */
export function AccordionSettingsRow({
  value,
  label,
  description,
  actions,
  divider = true,
  children,
}: AccordionSettingsRowProps) {
  return (
    <AccordionItem value={value} className={cn("relative", divider && ACCORDION_DIVIDER)}>
      <div
        className={cn(
          "relative mx-4 flex min-w-0 flex-col items-stretch justify-between gap-2 py-2.5 sm:mx-5 sm:flex-row sm:items-center",
          actions ? "sm:pr-7" : undefined,
        )}
      >
        <AccordionTrigger chevron={!actions} className="min-w-0 flex-1 gap-0 py-0">
          <div className="min-w-0 flex-1">
            <div className="text-[13px] font-medium leading-4">{label}</div>
            {description && (
              <p className="mt-0.5 text-xs leading-4 text-muted-foreground/75">{description}</p>
            )}
          </div>
          {actions && (
            // -right-1 抵消 p-1：让图形右缘与触发区自带箭头落在同一条线上。
            <ChevronDown className="absolute -right-1 top-1/2 hidden size-4 -translate-y-1/2 box-content p-1 text-muted-foreground transition-transform duration-200 sm:block" />
          )}
        </AccordionTrigger>
        {actions && (
          <div className="flex min-w-0 w-full shrink-0 flex-wrap items-center justify-end gap-2 sm:w-auto">
            {actions}
          </div>
        )}
      </div>
      <AccordionContent className="pt-1.5 pb-4">{children}</AccordionContent>
    </AccordionItem>
  );
}

interface NumberSettingRowProps {
  id: string;
  spec: NumberFieldSpec;
  description: ReactNode;
  value: string;
  onChange: (text: string) => void;
  /**
   * 提交一次落盘。第二个参数是**这次提交专用的成功提示**（字段级恢复默认要用
   * 「已恢复默认：X = N」而不是「X 已保存」）；不传时沿用卡的默认提示。
   */
  onCommit: (raw: string, successTitle?: string) => void;
  /**
   * 出厂默认值（Q22 字段级恢复）。
   *
   * **必须来自后端下发的 `defaults`**，前端不写第二份：两份默认值必然漂移，
   * 漂移的后果是用户点「恢复默认」却得到既不是默认、也不是自己设置的中间值。
   * 旧后端没有 `defaults` 时传 `undefined` → 不渲染 ↺（不是渲染一个点了没反应的按钮）。
   */
  defaultValue?: number;
  /** 正在保存：恢复按钮跟着禁用，避免在途提交与恢复交错。 */
  disabled?: boolean;
  /** 作为折叠区最后一行时传 border-b-0，避免与容器底部分隔线叠成双线。 */
  className?: string;
}

/**
 * 数字参数行：输入期间只改本地草稿文本，失焦 / 回车才提交。
 *
 * 用文本草稿而不是直接写回配置数值，才能区分「清空」与「0」，让空值在失焦时回退原值。
 *
 * Q22 字段级恢复：当前显示值与 `defaultValue` 不同时，右侧出现一个小 ↺。它只回填
 * **这一个字段**（走同一条提交链，因此失败回滚、成功后 toast 与手改完全一致），
 * 同卡其它字段不受影响；点击后草稿由提交链清空，输入框不会残留旧值。
 */
export function NumberSettingRow({
  id,
  spec,
  description,
  value,
  onChange,
  onCommit,
  defaultValue,
  disabled = false,
  className,
}: NumberSettingRowProps) {
  const restoreVisible = defaultValue !== undefined && value.trim() !== String(defaultValue);
  return (
    <SettingsFieldRow
      className={className}
      label={spec.label}
      description={description}
      htmlFor={id}
      operational
    >
      <div className="flex w-full items-center justify-end gap-1.5 sm:w-auto">
        <Input
          id={id}
          className="w-full sm:w-48"
          type="number"
          min={spec.min}
          max={spec.max}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          onBlur={(e) => onCommit(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") e.currentTarget.blur();
          }}
        />
        {restoreVisible ? (
          <Button
            type="button"
            size="icon"
            variant="ghost"
            className="size-7 shrink-0 text-muted-foreground"
            aria-label={`恢复 ${spec.label} 的默认值`}
            title={`恢复默认：${spec.label} = ${defaultValue}`}
            disabled={disabled}
            onClick={() => {
              const raw = String(defaultValue);
              // 先清掉草稿文本再提交：否则输入框会继续显示旧草稿（Q22 风险第一条）。
              onChange(raw);
              onCommit(raw, `已恢复默认：${spec.label} = ${defaultValue}`);
            }}
          >
            <RotateCcw className="size-3.5" />
          </Button>
        ) : null}
      </div>
    </SettingsFieldRow>
  );
}


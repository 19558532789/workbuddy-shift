import { useEffect, useState } from "react";
import { Check, ChevronDown, Ellipsis, Folder, MessageCircle, Trash2 } from "lucide-react";
import { CodeBuddyCnIdeMark, JetbrainsMark, VscodeExtMark, WorkBuddyAiMark, WorkBuddyMark } from "@/components/product-marks";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { Card, CardContent } from "@/components/ui/card";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import { Skeleton } from "@/components/ui/skeleton";
import { CONTENT_STATE_LABEL, describeContentCount } from "@/components/session-link-shared";
import { formatDateTime } from "@/lib/format";
import type {
  SessionGroupClient,
  SessionGroupSummary,
  WbVariant,
} from "@/lib/types";
import type { SessionGroupSection } from "./hooks/use-session-groups";
import { emptyBucketHint } from "./list-view";

/** A15：单节首屏渲染上限；「显示更多」每次追加同样数量。 */
export const RENDER_LIMIT = 200;

export function ClientMark({ client, variantScope }: { client: SessionGroupClient; variantScope?: WbVariant }) {
  if (client === "workbuddy") return variantScope === "ai" ? <WorkBuddyAiMark size={34} /> : <WorkBuddyMark size={34} />;
  if (client === "codebuddyIde") return <CodeBuddyCnIdeMark size={34} />;
  if (client === "jetbrains") return <JetbrainsMark size={34} className="text-foreground" />;
  return <VscodeExtMark size={34} className="text-foreground" />;
}

export function GroupSkeleton() {
  return <div className="grid min-w-0 grid-cols-1 gap-3 sm:grid-cols-2" aria-label="正在加载会话组">
    {Array.from({ length: 4 }, (_, index) => <Card key={index} className="gap-3 rounded-xl py-3 shadow-none"><CardContent className="space-y-3 px-3"><Skeleton className="h-4 w-2/3" /><Skeleton className="h-3 w-1/2" /><Skeleton className="h-7 w-full" /></CardContent></Card>)}
  </div>;
}

/**
 * 批量选择态（页面级唯一状态，卡片与分组节只负责渲染）。
 *
 * `enabled = false` 时卡片完全保持原有行为（整卡点开详情）；进入选择模式后整卡点击变成
 * 「勾选 / 取消」，避免误触打开详情弹窗——但复选框仍然是一个独立的、可聚焦的按钮，
 * 键盘用户不必先点卡片。
 */
export interface GroupSelection {
  enabled: boolean;
  checkedIds: ReadonlySet<string>;
  onToggle: (groupId: string) => void;
}

export function SessionGroupCard({ group, selected, onSelect, onRequestDelete, selection }: { group: SessionGroupSummary; selected: boolean; onSelect: () => void; onRequestDelete: () => void; selection: GroupSelection }) {
  // JetBrains 的「工作区」不是 md5(工作目录) 而是安装级会话桶（全机同一个值），只有项目名能
  // 区分同一标题的两条会话（「无项目」桶 vs 某个项目桶）——所以第 4 张卡把项目放到**行尾**。
  // 其余三个客户端维持既有版式：位置标签在行首、相对时间在行尾。
  const projectAtTail = group.client === "jetbrains";
  const projectLabel = group.projectLabel || "未归属项目";
  /** 选择模式下选中态由复选框表达；否则仍是「当前打开的详情」。两者互斥，不叠加两套高亮。 */
  const checkable = selection.enabled;
  const checked = checkable && selection.checkedIds.has(group.groupId);
  const highlighted = checkable ? checked : selected;
  // 「…」不能嵌在整卡按钮里（button 不能嵌套 button），所以绝对定位到卡片右上角。
  return <div className="relative min-w-0">
    {checkable && <button type="button" role="checkbox" aria-checked={checked} aria-label={`选择「${group.title}」`} title={checked ? "取消选择" : "选择该组"} onClick={() => selection.onToggle(group.groupId)} className={`absolute left-2 top-2.5 z-10 flex size-5 items-center justify-center rounded border transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring ${checked ? "border-brand bg-brand text-brand-foreground" : "border-border bg-background text-transparent hover:border-brand/60"}`}><Check className="size-3.5" aria-hidden="true" /></button>}
    <button type="button" onClick={checkable ? () => selection.onToggle(group.groupId) : onSelect} aria-pressed={highlighted} className={`w-full min-w-0 cursor-pointer rounded-lg border bg-card ${checkable ? "pl-11 pr-4" : "px-4"} py-3.5 text-left transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring ${highlighted ? "border-brand shadow-sm" : "border-border hover:border-brand/50"}`}>
      <div className="flex min-w-0 items-center justify-between gap-2 pr-7 text-xs text-muted-foreground">
        <span className="flex min-w-0 items-center gap-2">
          <Folder className="size-4 shrink-0" />
          {projectAtTail
            ? <span className="shrink-0 tabular-nums" title={formatDateTime(group.latestActivityAt)}>{relativeDate(group.latestActivityAt)}</span>
            : <span className="truncate" title={projectLabel}>{projectLabel}</span>}
        </span>
        <span className="flex min-w-0 items-center gap-2">
          {projectAtTail && <span className="truncate text-right" title={projectLabel}>{projectLabel}</span>}
          {!projectAtTail && <span className="shrink-0" title={formatDateTime(group.latestActivityAt)}>{relativeDate(group.latestActivityAt)}</span>}
        </span>
      </div>
      <h3 className={`truncate text-base font-semibold ${group.excerpt ? "mb-1.5 mt-3" : "my-3"}`} title={group.title}>{group.title}</h3>
      {/* 摘要：一眼看出「这条会话聊了什么」。没有可读消息时不占位（不渲染空行）。 */}
      {group.excerpt && <p className="mb-3 line-clamp-2 break-words text-xs leading-5 text-muted-foreground" title={group.excerpt}>{group.excerpt}</p>}
      <div className="flex flex-wrap items-center justify-between gap-2 text-sm text-muted-foreground"><span className="flex items-center gap-2" title={group.accountNames.join("、")}><MessageCircle className="size-4" />{group.memberCount} 个账号</span><span className="flex min-w-0 items-center gap-2 text-xs"><span className={`size-2 shrink-0 rounded-full ${group.summaryStatus === "latest" ? "bg-success" : group.summaryStatus === "behind" ? "bg-warning" : group.summaryStatus === "diverge" ? "bg-danger" : "bg-muted-foreground"}`} /><span className="truncate" title={group.summaryText}>{{ latest: "内容一致", behind: "待同步", diverge: "有分歧", missing: "内容缺失", unknown: "无法确认" }[group.summaryStatus]}</span></span></div>
      {/* 「N 条内容（M 处已合并）」：与组详情、同步预览共用 `describeContentCount`。
          列表 / 详情 / 预览三处同一份数据必须落到同一句话，否则用户不知道该信哪一句。 */}
      <p className="mt-1 flex flex-wrap items-center gap-1.5 text-xs tabular-nums text-muted-foreground">
        <span data-content-count>{describeContentCount(group.recordCount ?? null, group.contentRepairs, group.contentDiagnostic)}</span>
        {group.contentRepairs && (group.contentRepairs.merged > 0 || group.contentRepairs.dropped > 0) && <Badge variant="warning" className="text-[10px]">{CONTENT_STATE_LABEL.damaged}</Badge>}
        {/* 条数取最新副本（ISS-07-A）：代表副本按 activity_at 最大的那份，不代表所有账号内容一致。 */}
        <span className="text-[10px] text-muted-foreground/80" title="条数取活动时间最新的那份副本，不代表所有账号内容一致">条数取最新副本</span>
      </p>
      {/* 正文不可验证时在卡片上直接给出「哪一行 + 哪个文件」：与组详情、同步预览共用同一份
          诊断。这里只放纯文本——整张卡是 `<button>`，不能再嵌可点的「在文件夹中显示」，
          那两个按钮在打开详情后由 `SessionContentDiagnosticBlock` 提供。 */}
      {group.contentDiagnostic && <p className="mt-2 break-all text-[11px] leading-4 text-warning" data-content-diagnostic-hint>{`正文第 ${group.contentDiagnostic.line} 行无法解析：${group.contentDiagnostic.path}`}</p>}
    </button>
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button variant="ghost" size="icon" className="absolute right-2 top-2.5 size-6 text-muted-foreground hover:text-foreground" aria-label={`${group.title} 的操作`} title="更多操作"><Ellipsis className="size-3.5" /></Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-36">
        <DropdownMenuItem onSelect={onRequestDelete}><Trash2 />删除关联</DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  </div>;
}

function relativeDate(timestamp: number): string {
  if (!timestamp) return "—";
  const minutes = Math.floor((Date.now() - timestamp) / 60000);
  if (minutes < 1) return "刚刚";
  if (minutes < 60) return `${minutes}分钟前`;
  if (minutes < 1440) return `${Math.floor(minutes / 60)}小时前`;
  return formatDateTime(timestamp);
}

/**
 * 按项目分组的一节：`项目 X · N 个会话` 折叠节头 + 节内卡片。
 *
 * 默认展开（`useState(true)`）：分组的意义是「先看到项目」，默认全收起会变成多一次点击。
 * 折叠状态是**本节局部**的：换页、搜索、刷新都不该把它记到别处（不保存可推导状态）。
 */
export function ProjectSection({ section, columns, selectedGroupId, onSelectGroup, onRequestDelete, selection }: {
  section: SessionGroupSection;
  /** 节内卡片网格的列数类名，与平铺模式共用同一套断点。 */
  columns: string;
  selectedGroupId: string | null;
  onSelectGroup: (groupId: string) => void;
  onRequestDelete: (group: SessionGroupSummary) => void;
  selection: GroupSelection;
}) {
  const [open, setOpen] = useState(true);
  // A15：一个项目下上千个组时，一次全量挂载会让整页失去交互。只渲染前 RENDER_LIMIT 个，
  // 余下按「显示更多」分批追加；组数不足时 UI 与改造前完全一致（不出现按钮）。
  const [limit, setLimit] = useState(RENDER_LIMIT);
  useEffect(() => {
    setLimit(RENDER_LIMIT);
  }, [section.groups]);
  const visibleGroups = section.groups.length > limit ? section.groups.slice(0, limit) : section.groups;
  const remaining = section.groups.length - visibleGroups.length;
  const projectLabel = section.project || "未归属项目";
  // 空桶的成因只有 WorkBuddy 说得清（临时工作区没保存到项目空间），判定见 `emptyBucketHint`。
  // 节来自 `listSessionGroups(client)` 的单客户端列表，取首条会话的 client 即代表本节。
  const emptyProjectHint = emptyBucketHint(section.groups[0]?.client, section.project) ?? undefined;
  const labelTitle = emptyProjectHint ?? projectLabel;
  return <Collapsible open={open} onOpenChange={setOpen} asChild>
    <section className="min-w-0" aria-label={`项目 ${projectLabel}`}>
      <CollapsibleTrigger asChild>
        <button type="button" title={labelTitle} className="flex w-full min-w-0 cursor-pointer items-center gap-2 rounded-lg px-1 py-1.5 text-left text-xs text-muted-foreground hover:bg-accent/60 hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring">
          <ChevronDown className={`size-4 shrink-0 transition-transform ${open ? "" : "-rotate-90"}`} aria-hidden="true" />
          <span className="truncate font-medium text-foreground" title={labelTitle}>{projectLabel}</span>
          <span className="shrink-0 tabular-nums" aria-label={`${section.groups.length} 个会话`}>· {section.groups.length} 个会话</span>
        </button>
      </CollapsibleTrigger>
      <CollapsibleContent className="min-w-0">
        <div className={`mt-2 grid min-w-0 gap-3 ${columns}`}>
          {visibleGroups.map((group) => <SessionGroupCard key={group.key} group={group} selected={group.groupId === selectedGroupId} onSelect={() => onSelectGroup(group.groupId)} onRequestDelete={() => onRequestDelete(group)} selection={selection} />)}
          {remaining > 0 && (
            <div className="col-span-full flex justify-center">
              <Button variant="outline" size="sm" onClick={() => setLimit((current) => current + RENDER_LIMIT)}>
                显示更多（剩余 {remaining} 个）
              </Button>
            </div>
          )}
        </div>
      </CollapsibleContent>
    </section>
  </Collapsible>;
}

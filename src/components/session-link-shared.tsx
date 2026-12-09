import { useState } from "react";
import { ChevronRight, CircleAlert } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { Skeleton } from "@/components/ui/skeleton";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { SessionContentDiagnosticBlock } from "@/components/session-content-diagnostic";
import { cn } from "@/lib/utils";
import type {
  SessionContentDiagnostic,
  SessionGroupMemberDetail,
  SessionLinkPreviewGroup,
  SessionLinksPreview,
  SessionRepairSummary,
  SessionSyncMode,
  SessionSyncSelection,
  SessionSyncVerdict,
} from "@/lib/types";

/**
 * 「关联会话」区块的纯展示件与勾选逻辑（WorkBuddy 与 VS Code 插件共用）。
 *
 * 只放两边**完全一致**的部分：判定文案表、列表骨架、卡片、勾选组装与一句摘要。
 * 数据加载仍留在各自的 section（数据源命令与档位约定不同）。
 */

/** 关联会话区块对父组件暴露的状态（tab 徽标 / 常驻提示用）。 */
export interface SessionLinksMeta {
  /** 该区块是否应渲染（不支持时为 false，父组件不渲染本 tab） */
  available: boolean;
  /** 可同步的会话数量（tab 徽标数字，0 时父组件不显示徽标） */
  groupCount: number;
  /** 预览请求失败的原因；非空时父组件在 tab 之上常驻提示 */
  error: string;
  /** 关联存储状态；unavailable 时父组件常驻提示原因 */
  storeStatus: SessionLinksPreview["storeStatus"] | null;
  storeError: string;
  /**
   * 上次勾选记忆中、本次预览已不存在而被剔除的组数（ISS-11-C）。
   * 父组件在顶部摘要里说明；0 表示没有记忆或记忆全部有效。
   */
  droppedRemembered: number;
}

/** 判定结果的中文标签（与 core 的 verdict 一一对应，只表达状态，动作交给摘要句）。 */
export const VERDICT_LABEL: Record<SessionSyncVerdict, string> = {
  fastForward: "可同步",
  diverge: "双方都有更新",
  ahead: "目标账号有更新",
  identical: "内容一致",
  unknown: "无法确认",
};

export const VERDICT_BADGE: Record<SessionSyncVerdict, "success" | "warning" | "outline" | "secondary"> = {
  fastForward: "success",
  diverge: "warning",
  ahead: "warning",
  identical: "secondary",
  unknown: "outline",
};

/**
 * 内容状态词表（多一档 `damaged`）。
 *
 * `damaged` 是「读得出、但这次读取修过」：能确认条数，只是其中有跨行记录被合并或有坏行
 * 被显式跳过。它不等于 `unavailable`（无法确认），文案必须分开，否则出现了修复反而
 * 比彻底读不出来更让人恐慌。
 */
export const CONTENT_STATE_LABEL: Record<SessionGroupMemberDetail["contentState"], string> = {
  ready: "内容完整",
  damaged: "部分损坏",
  missing: "内容缺失",
  unavailable: "无法确认",
};

/**
 * 三处视图（列表卡 / 组详情 / 同步预览）共用的「内容条数」文案。
 *
 * 为什么必须共用：issue #45 的原始体验是列表说「无法确认」、详情说「第 223428 行无法
 * 识别」，用户不知道该信哪一句。条数、修复处数与诊断都从这里出，同一份数据在任何一
 * 处都得到同一句话。
 *
 * @param count 已确认的记录条数；`null` = 无法确认。
 * @param repairs 本次读取的修复计数（缺省视为没有修复）。
 * @param diagnostic 无法确认时的诊断；有它时把行号一并说清，用户才知道去改哪一行。
 */
export function describeContentCount(
  count: number | null,
  repairs?: SessionRepairSummary,
  diagnostic?: SessionContentDiagnostic | null,
): string {
  if (count == null) {
    return diagnostic ? `无法确认（第 ${diagnostic.line} 行）` : "无法确认";
  }
  const merged = repairs?.merged ?? 0;
  const dropped = repairs?.dropped ?? 0;
  const notes: string[] = [];
  if (merged > 0) notes.push(`${merged} 处已合并`);
  if (dropped > 0) notes.push(`${dropped} 处已跳过`);
  return notes.length > 0 ? `${count} 条内容（${notes.join("，")}）` : `${count} 条内容`;
}

/**
 * 列表区最小高度：加载骨架、空态与「少量会话」的结果态共用同一下沿。
 *
 * 弹窗是垂直居中定位（`translate-y-[-50%]` 按自身高度算），内容高度一跳弹窗就上下撑开。
 * 打开时先渲染加载态、数据到达后换成结果，两端高度差越大跳得越明显；固定下沿让这段跳变收窄。
 */
export const LIST_MIN_H = "min-h-[min(7.5rem,26vh)]";
/** 状态块高度：约等于结果态「全选行 + 列表 + 提示行」的最小高度，供空态与骨架对齐。 */
export const STATUS_MIN_H = "min-h-[min(11rem,34vh)]";

/** 加载骨架：结构与结果态一致（全选行 + 列表 + 提示行），避免数据到达时弹窗高度跳变。 */
export function LinksSkeleton() {
  return (
    <div className={cn("space-y-2", STATUS_MIN_H)} aria-hidden>
      <div className="flex items-center gap-2.5 px-1">
        <Skeleton className="size-3.5 shrink-0 rounded-sm" />
        <Skeleton className="h-5 w-40" />
        <Skeleton className="ml-auto h-5 w-16" />
      </div>
      <div className={cn("divide-y rounded-md border", LIST_MIN_H)}>
        {[0, 1].map((index) => (
          <div key={index} className="flex items-start gap-2.5 px-3 py-2.5">
            <Skeleton className="mt-0.5 size-3.5 shrink-0 rounded-sm" />
            <div className="min-w-0 flex-1 space-y-2">
              <Skeleton className="h-4 w-1/2" />
              <Skeleton className="h-3 w-2/3" />
            </div>
          </div>
        ))}
      </div>
      <Skeleton className="h-4 w-56" />
    </div>
  );
}

/** 可勾选的模式：判定只允许一个模式，取后端给出的第一个。 */
export function primaryMode(group: SessionLinkPreviewGroup): SessionSyncMode | null {
  return group.availableModes.length > 0 ? group.availableModes[0] : null;
}

/** 仅同步归档：`archiveAction` 由后端给出，不随用户勾选变化。 */
export function archiveOnly(group: SessionLinkPreviewGroup): boolean {
  return group.archiveAction === "statusOnly";
}

/**
 * 该项能否勾选：有正文写入模式，或后端授权了仅同步归档（须带预览凭据）。
 *
 * 只归档项的 `availableModes` 为空，必须靠 `archiveAction` 放行，否则内容一致的
 * 会话永远传导不到归档状态。
 */
export function isActionable(group: SessionLinkPreviewGroup): boolean {
  if (!group.previewToken) return false;
  return primaryMode(group) !== null || archiveOnly(group);
}

/** 可直接同步项：全选只作用于这类会话，覆盖必须单独勾选。 */
export function isDirectlySyncable(group: SessionLinkPreviewGroup): boolean {
  return isActionable(group) && primaryMode(group) === "fastForward";
}

/**
 * 关联会话预览的分档计数（ISS-11-A）。
 *
 * 口径全部来自后端 `verdict`（由后端 `versionStatus` 判定得出），前端不另算状态：
 * - `behind`：`fastForward`，目标副本落后、可安全快进；
 * - `diverge`：`diverge`，双方都改过，必须显式勾选才覆盖；
 * - 其余档位只计数，不进可同步候选。
 */
export interface LinkGroupCounts {
  behind: number;
  diverge: number;
  ahead: number;
  identical: number;
  unknown: number;
}

export function countLinkGroups(groups: readonly SessionLinkPreviewGroup[]): LinkGroupCounts {
  const counts: LinkGroupCounts = { behind: 0, diverge: 0, ahead: 0, identical: 0, unknown: 0 };
  for (const group of groups) {
    if (group.verdict === "fastForward") counts.behind += 1;
    else if (group.verdict === "diverge") counts.diverge += 1;
    else counts[group.verdict] += 1;
  }
  return counts;
}

/**
 * 防遗忘拦截条件（ISS-11-B）：存在可安全快进的组、但一项都没勾。
 *
 * 只数 `isDirectlySyncable` 的快进项；用户明确不勾的分歧组不算「遗忘」，不拦。
 * 同一次弹窗内只拦一次：选择「仍然切换」后调用方置位，不再进入这里。
 */
export function shouldPromptUnsynced(syncableCount: number, selectedCount: number): boolean {
  return syncableCount > 0 && selectedCount === 0;
}

/**
 * 成员相对安全来源的关系文案（与后端 `versionStatus` 一一对应，只翻译、不放宽写入许可）。
 *
 * `unknown` 恒为「无法判定」：系统判不出先后时不覆盖任何一份，前端也不补模式。
 */
export const MEMBER_RELATION_LABEL: Record<SessionGroupMemberDetail["versionStatus"], string> = {
  latest: "与来源一致",
  behind: "落后于来源",
  diverge: "分叉",
  missing: "内容缺失",
  unknown: "无法判定",
  stale: "已失效",
  superseded: "已替代",
};

/**
 * 决定切号弹窗初始化时该关联会话是否默认预先勾选（#165 方案 3）。
 *
 * 规则：
 * 1. 项本身必须可勾选且有凭据（isActionable）；
 * 2. 满足下列其一即可预先勾选：
 *    - 后端显式指定默认勾选（如 fastForward 正文快进）；
 *    - 用户开启了自动同步归档偏好（autoArchive），且该项为纯归档项（具备 archiveAction 且 primaryMode === null）。
 *
 * 绝对边界：Diverge（覆盖模式，primaryMode === "overwrite"）无论是否具备归档资格，绝不自动预选！
 */
export function shouldDefaultSelect(
  group: SessionLinkPreviewGroup,
  autoArchive: boolean,
): boolean {
  return (
    isActionable(group) &&
    (group.defaultChecked ||
      (autoArchive && archiveOnly(group) && primaryMode(group) === null))
  );
}

/**
 * 组装提交给后端的同步选择：只有「用户勾选 + 后端给出模式与预览凭据」的组才发送。
 * 前端不推断模式，也不为禁选项补默认值。
 */
export function buildSelections(
  groups: SessionLinkPreviewGroup[],
  checked: Set<string>,
): SessionSyncSelection[] {
  return groups.flatMap((group) => {
    if (!checked.has(group.groupId)) return [];
    if (!group.previewToken) return [];
    // 正文模式优先：有正文写入就提交该模式，归档作为它的副作用一并由后端处理。
    const mode = primaryMode(group);
    if (mode) return [{ groupId: group.groupId, previewToken: group.previewToken, mode }];
    // 没有正文模式时，仅同步归档才是可提交的独立动作。
    if (archiveOnly(group)) {
      return [
        { groupId: group.groupId, previewToken: group.previewToken, mode: "statusOnly" as const },
      ];
    }
    return [];
  });
}

/** 卡片摘要句：一句人话说清发生了什么；条数与原始原因收进「查看详情」。 */
export function summarySentence(group: SessionLinkPreviewGroup, targetLabel: string): string {
  // 只归档项：正文判定会说「无需同步/本次不同步」，但本次确实要改状态，必须说清。
  if (archiveOnly(group) && primaryMode(group) === null) {
    return "仅同步归档，保留正文";
  }
  const base = bodySummarySentence(group, targetLabel);
  // 正文同步附带归档时，在正文句之后补一句，避免用户以为只同步了正文。
  return archiveOnly(group) ? `${base}，目标会话一并归档` : base;
}

/** 纯按正文判定给出的摘要句（不含归档补充）。 */
function bodySummarySentence(group: SessionLinkPreviewGroup, targetLabel: string): string {
  switch (group.verdict) {
    case "fastForward":
      return `将当前账号的新内容同步到「${targetLabel}」`;
    case "diverge":
      return "勾选将用当前账号内容覆盖目标全文。";
    case "ahead":
      return "保留目标内容，本次不同步";
    case "identical":
      return "无需同步";
    case "unknown":
      return "暂时无法确认两边内容，本次不会同步";
  }
}

export const RECORD_COUNT_HINT = "按会话内容的条数统计，不是对话轮数；条数相同也不代表内容顺序完全一致。";

/** 会话行：勾选框 + 标题 + 一句摘要 + 判定徽标 + 折叠箭头（路径 / 条数 / 原因）。 */
export function SessionLinkCard({
  group,
  targetLabel,
  checked,
  disabled,
  onToggle,
}: {
  group: SessionLinkPreviewGroup;
  targetLabel: string;
  checked: boolean;
  disabled?: boolean;
  onToggle: (next: boolean) => void;
}) {
  const [open, setOpen] = useState(false);
  const canSelect = isActionable(group);
  const overwrite = primaryMode(group) === "overwrite";
  const title = group.title || "(无标题)";

  return (
    <Collapsible open={open} onOpenChange={setOpen} className="px-3 py-2.5">
      <div className="flex items-start gap-2.5">
        {canSelect ? (
          <Checkbox
            className="mt-0.5"
            checked={checked}
            disabled={disabled}
            onCheckedChange={(state) => onToggle(state === true)}
            aria-label={`同步会话 ${title}`}
          />
        ) : (
          <span className="mt-0.5 size-3.5 shrink-0" aria-hidden />
        )}
        <div className="min-w-0 flex-1 space-y-0.5">
          <div className="flex items-center gap-2">
            <span className="min-w-0 flex-1 truncate text-sm font-medium" title={group.title}>
              {title}
            </span>
            <Badge variant={VERDICT_BADGE[group.verdict]} className="shrink-0 text-[10px]">
              {VERDICT_LABEL[group.verdict]}
            </Badge>
            <CollapsibleTrigger asChild>
              <Button
                variant="ghost"
                size="icon"
                className="size-6 shrink-0 text-muted-foreground"
                aria-label="查看详情"
              >
                <ChevronRight className={cn("size-4 transition-transform", open && "rotate-90")} />
              </Button>
            </CollapsibleTrigger>
          </div>
          <p className="text-xs text-muted-foreground">{summarySentence(group, targetLabel)}</p>
          {overwrite && (
            <p className="flex items-start gap-1 text-xs text-warning">
              <CircleAlert className="mt-px size-3.5 shrink-0" />
              <span>{`目标独有 ${group.extraB} 条记录将被替换，无法通过本工具撤销。`}</span>
            </p>
          )}
        </div>
      </div>

      <CollapsibleContent className="space-y-1.5 pt-1 text-xs text-muted-foreground">
        {group.cwd && (
          <span className="block truncate" title={group.cwd}>
            {group.cwd}
          </span>
        )}
        <Tooltip>
          <TooltipTrigger asChild>
            <span className="block w-fit cursor-help" tabIndex={0}>
              {`内容条数：当前账号 ${describeContentCount(group.recordCount.source, group.contentRepairs, group.contentDiagnostic)} · 目标账号 ${describeContentCount(group.recordCount.target, group.contentRepairs, null)}`}
              {group.recordCount.baseline !== null && ` · 上次一致 ${group.recordCount.baseline} 条`}
              {group.extraB > 0 && ` · 目标账号独有 ${group.extraB} 条`}
            </span>
          </TooltipTrigger>
          <TooltipContent side="top" className="max-w-xs">
            {RECORD_COUNT_HINT}
          </TooltipContent>
        </Tooltip>
        <span className="block">{group.reason}</span>
        {/* 与列表卡、组详情共用同一个诊断块：同一份路径与行号，三处说法必须一致。 */}
        {group.contentDiagnostic && <SessionContentDiagnosticBlock diagnostic={group.contentDiagnostic} />}
      </CollapsibleContent>
    </Collapsible>
  );
}

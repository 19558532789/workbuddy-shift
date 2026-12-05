/**
 * 总览页的行列表（R14 T02 整页重写的展示层；本文件承接原 20 列表格的职责）。
 *
 * # 为什么从「表格」改成「分组行列表」
 *
 * 20 列在 1080 宽的窗口里必然横向滚动，用户看一屏要来回拖；而总览真正要回答的是
 * 「哪个号快不行了、下一步做什么」。方案 A 把一屏的信息压成**两行 + 仅异常行的建议行**：
 *
 * ```text
 * ● 账号名  邮箱        国内版 [徽标1] [徽标2] [+N]   还剩 24 天 12/29 ▬▬▬  ›
 *   手动 2 天前 09:10 成功 · 后台 今天 20:53 跳过（未到期） · 切号 2 天前 · 今日 已签
 *   ⚠ 已被上游吊销、自动续期已停止。请在账号卡片里点「重新登录」恢复。
 * ```
 *
 * # 交互（规格 §6）
 *
 * | 交互 | 行为 |
 * | --- | --- |
 * | 普通单击行 | 跳账号页（`/`），**不**强制滚动 |
 * | Ctrl + 单击名称 | `/?focus=<id>` 精准跳转（账号页切档位 + 滚动 + 高亮 2 秒 + 消费参数） |
 * | 名称悬停 | 手型 + 极浅底色（不加下划线）；Tooltip 说明 Ctrl 单击的用法 |
 * | 组折叠 | 「需要处理」恒展开不可折叠；「状态正常」默认展开、可收起（不持久化） |
 *
 * # 只读
 *
 * 本页没有任何写操作：行内没有按钮（除了可点的名称），建议行里的动作只有「去设置」这类跳转。
 */

import * as React from "react";
import { ChevronRight } from "lucide-react";

import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";

import { DOT_CLASS, OVERVIEW_TOOLTIP_CLASS, primaryBadgeTone, StatusBadges } from "./overview-badges";
import type { CheckinSegment, CreditTone, ExpiryTone, LastUsedSegment, OverviewRow } from "./overview-model";
import type { ActivityView, ActivityTone } from "./overview-activity";
import { groupOverviewRows, type OverviewSortKey } from "./overview-sort";
import type { OverviewSuggestion, SuggestionTone } from "./overview-status";

/** 到期文字色。 */
const EXPIRY_TEXT_CLASS: Readonly<Record<ExpiryTone, string>> = {
  normal: "text-foreground",
  soon: "text-warning",
  expired: "text-danger",
  unknown: "text-muted-foreground",
};

/** 到期细条颜色（56px 细条，宽度按剩余比例）。 */
const EXPIRY_BAR_CLASS: Readonly<Record<ExpiryTone, string>> = {
  normal: "bg-primary",
  soon: "bg-warning",
  expired: "bg-danger",
  unknown: "bg-muted-foreground/30",
};

/** 第二行「结果」的颜色：成功用主题蓝（正向但不刺眼）、失败用红、跳过/无记录用灰。 */
const ACTIVITY_TONE_CLASS: Readonly<Record<ActivityTone, string>> = {
  ok: "font-medium text-primary-soft-foreground",
  bad: "font-medium text-danger",
  skip: "text-muted-foreground",
  muted: "text-muted-foreground",
};

/** 积分位颜色。 */
const CREDIT_TONE_CLASS: Readonly<Record<CreditTone, string>> = {
  normal: "text-foreground",
  warning: "text-warning",
  danger: "text-danger",
  muted: "text-muted-foreground",
};

/** 建议行底色：按语气取淡底（不用实心底，避免抢红色主结论的权重）。 */
const SUGGESTION_CLASS: Readonly<Record<SuggestionTone, string>> = {
  danger: "bg-danger-soft text-danger-foreground",
  warning: "bg-warning-soft text-warning",
  info: "bg-primary-soft text-primary-soft-foreground",
  muted: "bg-muted text-muted-foreground",
};

/** 建议行前缀图标（`!` 表示要动手，`i` 表示只是说明）。 */
function suggestionMark(tone: SuggestionTone): string {
  return tone === "info" ? "i" : "!";
}

/** 第二行里的一段：`手动` / `后台` 这类小标签 + 时间 + 结果。 */
function ActivitySegment({ label, view }: { label: string; view: ActivityView }) {
  return (
    <span className="inline-flex min-w-0 items-baseline gap-1">
      <span
        className="rounded-[5px] border border-border/60 bg-muted/40 px-1 text-[10.5px] leading-4 text-muted-foreground"
      >
        {label}
      </span>
      <span className="whitespace-nowrap font-medium tabular-nums text-foreground/80" title={view.title ?? undefined}>
        {view.when}
      </span>
      {view.result && view.result !== view.when ? (
        <span className={cn("whitespace-nowrap", ACTIVITY_TONE_CLASS[view.tone])}>{view.result}</span>
      ) : null}
    </span>
  );
}

/** 第二行的「上次切号」段。 */
function LastUsedSegment({ segment }: { segment: LastUsedSegment }) {
  return (
    <span className="inline-flex min-w-0 items-baseline gap-1">
      <span className="whitespace-nowrap">切号</span>
      <span className="whitespace-nowrap font-medium tabular-nums text-foreground/80" title={segment.title ?? undefined}>
        {segment.text}
      </span>
      {segment.clientText ? <span className="whitespace-nowrap text-muted-foreground">· {segment.clientText}</span> : null}
    </span>
  );
}

/** 第二行的「今日签到」段（国际版恒「—」，说明在 tooltip 里）。 */
function CheckinView({ segment }: { segment: CheckinSegment }) {
  return (
    <span className="inline-flex min-w-0 items-baseline gap-1" title={segment.title ?? undefined}>
      <span className="whitespace-nowrap">今日</span>
      <span className={cn("whitespace-nowrap font-medium", segment.tone === "ok" ? "text-primary-soft-foreground" : "text-muted-foreground")}>
        {segment.text}
      </span>
    </span>
  );
}

/** 建议行（只在「需要处理」组出现）。 */
function SuggestionLine({ suggestion }: { suggestion: OverviewSuggestion }) {
  return (
    <div
      className={cn(
        "mt-1.5 flex w-fit max-w-full items-start gap-1.5 rounded-[7px] px-2 py-1 text-[11.5px] leading-[1.55]",
        SUGGESTION_CLASS[suggestion.tone],
      )}
      data-overview-suggestion
    >
      <span className="shrink-0 font-extrabold" aria-hidden="true">
        {suggestionMark(suggestion.tone)}
      </span>
      <span className="min-w-0">
        {suggestion.text}
        {suggestion.action ? (
          <>
            {" "}
            <a
              href={suggestion.action.href}
              onClick={(event) => event.stopPropagation()}
              className="font-medium underline underline-offset-2"
            >
              {suggestion.action.label}
            </a>
          </>
        ) : null}
      </span>
    </div>
  );
}

export interface OverviewRowItemProps {
  row: OverviewRow;
  /** 普通单击行：跳账号页，不强制滚动。 */
  onOpen: (accountId: string) => void;
  /** Ctrl + 单击名称：精准跳转。 */
  onFocusAccount: (accountId: string) => void;
}

/** 一行（两行 + 仅异常行的建议行）。 */
export function OverviewRowItem({ row, onOpen, onFocusAccount }: OverviewRowItemProps) {
  const tone = primaryBadgeTone(row.badges);
  // 状态点跟着主徽标走；「积分异常」不占徽标（短标签在积分位），所以它按严重度补琥珀色——
  // 有异常的行走蓝色点会与「一切正常」混淆。
  const dotClass = tone ? DOT_CLASS[tone] : row.severity === "credit" ? "bg-warning" : "bg-primary";

  function onNameClick(event: React.MouseEvent<HTMLButtonElement>) {
    event.stopPropagation();
    if (event.ctrlKey || event.metaKey) {
      event.preventDefault();
      onFocusAccount(row.id);
      return;
    }
    onOpen(row.id);
  }

  return (
    <li className="border-t border-border/60 first:border-t-0">
      <div
        className="cursor-pointer px-3 py-2.5 outline-none transition-colors hover:bg-primary-soft/25 sm:px-4"
        onClick={() => onOpen(row.id)}
        data-overview-row={row.id}
        data-overview-severity={row.severity}
      >
        <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
          <span className={cn("size-[7px] shrink-0 rounded-full", dotClass)} aria-hidden="true" />
          <span className="min-w-0 flex-[0_1_auto]">
            <Tooltip>
              <TooltipTrigger asChild>
                <button
                  type="button"
                  onClick={onNameClick}
                  className="block max-w-[16rem] cursor-pointer truncate rounded px-0.5 text-left text-[13.5px] font-semibold leading-5 outline-none transition-colors hover:bg-primary-soft focus-visible:ring-2 focus-visible:ring-ring/50"
                  aria-label={`${row.name}（Ctrl + 单击精准跳转）`}
                  data-overview-row-name={row.id}
                >
                  {row.name}
                </button>
              </TooltipTrigger>
              <TooltipContent side="top" align="start" className={OVERVIEW_TOOLTIP_CLASS}>
                Ctrl + 单击 → 跳到该账号卡片
              </TooltipContent>
            </Tooltip>
            <span className="block max-w-[16rem] truncate pl-0.5 text-[10.5px] leading-4 text-muted-foreground">
              {row.identity}
            </span>
          </span>

          <span className="shrink-0 rounded-[5px] bg-muted/60 px-1.5 text-[10.5px] leading-5 text-muted-foreground">
            {row.variantText}
          </span>
          {row.enterprise ? (
            // 企业名可能很长（「示例企业（华东研发中心）」这类）：超宽时截断，全文进 title，
            // 不用 overflow 硬裁——`truncate` 自带省略号，窄屏也不会把同行挤成歪的（规格 #25）。
            <span
              className="max-w-[13rem] shrink truncate rounded-[5px] bg-muted/60 px-1.5 text-[10.5px] leading-5 text-muted-foreground"
              title={row.enterpriseName ?? "企业版账号"}
              data-overview-identity-chip="enterprise"
            >
              {row.enterpriseName ? `企业版 · ${row.enterpriseName}` : "企业版"}
            </span>
          ) : null}
          {row.mark ? (
            <span
              className="max-w-[10rem] shrink truncate rounded-[5px] bg-muted/60 px-1.5 text-[10.5px] leading-5 text-muted-foreground"
              title={row.mark}
              data-overview-identity-chip="mark"
            >
              {row.mark}
            </span>
          ) : null}

          <StatusBadges badges={row.badges} />

          {/* 积分位：给一个上限宽度，超长时省略而不是把「到期」挤到下一行
              （1080 档第二行必须单行、第一行不该因为一句失败文案断成两行）。
              全文与原始错误在 title 里，不靠硬裁吞掉信息。 */}
          <span
            className={cn("min-w-0 max-w-[12rem] truncate text-[11.5px] tabular-nums xl:max-w-[15rem]", CREDIT_TONE_CLASS[row.creditTone])}
            title={row.creditTitle ?? undefined}
            data-overview-credit
          >
            {row.creditText}
          </span>

          <span className="ml-auto flex shrink-0 items-center gap-1.5" data-overview-expiry>
            <span className={cn("whitespace-nowrap text-[12.5px] font-semibold tabular-nums", EXPIRY_TEXT_CLASS[row.expiryTone])} title={row.expiryTitle ?? undefined}>
              {row.expiryText}
            </span>
            {row.expiryDate ? (
              <span className="text-[11px] tabular-nums text-muted-foreground">{row.expiryDate}</span>
            ) : null}
            {row.expiryRatio !== null ? (
              <span className="h-1 w-14 overflow-hidden rounded-full bg-muted" aria-hidden="true">
                <span
                  className={cn("block h-full rounded-full", EXPIRY_BAR_CLASS[row.expiryTone])}
                  style={{ width: `${Math.round(row.expiryRatio * 100)}%` }}
                />
              </span>
            ) : null}
            <ChevronRight className="size-3.5 shrink-0 text-muted-foreground/50" aria-hidden="true" />
          </span>
        </div>

        {/* 第二行：只有三段 —— 手动 / 后台最近一次、上次切号、今日签到。
            刷新凭据、积分包到期这些刻意不进这一行（规格 §2）。 */}
        <div className="mt-1 flex flex-wrap items-baseline gap-x-1.5 gap-y-0.5 pl-4 text-[11.5px] leading-5 text-muted-foreground">
          <ActivitySegment label="手动" view={row.manual} />
          <span className="text-border" aria-hidden="true">
            ·
          </span>
          <ActivitySegment label="后台" view={row.auto} />
          <span className="text-border" aria-hidden="true">
            ·
          </span>
          <LastUsedSegment segment={row.lastUsed} />
          <span className="text-border" aria-hidden="true">
            ·
          </span>
          <CheckinView segment={row.checkin} />
        </div>

        {row.suggestion ? <SuggestionLine suggestion={row.suggestion} /> : null}
      </div>
    </li>
  );
}

/** 组标题（`需要处理 5 个 ────────`；正常组多一个折叠按钮）。 */
function GroupHeading({
  title,
  count,
  collapse,
}: {
  title: string;
  count: number;
  collapse?: { collapsed: boolean; onToggle: () => void };
}) {
  return (
    <div className="mt-4 flex items-center gap-2 first:mt-2">
      <h3 className="text-[12.5px] font-semibold leading-5">{title}</h3>
      <span className="text-[11.5px] tabular-nums text-muted-foreground" data-overview-group-count>
        {count} 个
      </span>
      <span className="h-px flex-1 bg-border/60" aria-hidden="true" />
      {collapse ? (
        <button
          type="button"
          onClick={collapse.onToggle}
          aria-expanded={!collapse.collapsed}
          className="cursor-pointer rounded-[6px] px-1.5 text-[11.5px] font-medium text-primary outline-none transition-colors hover:bg-primary-soft focus-visible:ring-2 focus-visible:ring-ring/50"
          data-overview-group-toggle
        >
          {collapse.collapsed ? "展开" : "收起"}
        </button>
      ) : null}
    </div>
  );
}

export interface OverviewRowListProps {
  /** 已排序的行（组内顺序沿用排序结果）。 */
  rows: readonly OverviewRow[];
  /** 「状态正常」组是否收起（不持久化）。 */
  normalCollapsed: boolean;
  onToggleNormal: () => void;
  onOpen: (accountId: string) => void;
  onFocusAccount: (accountId: string) => void;
  /** 账号库是否还在加载（只影响空态文案）。 */
  loading?: boolean;
  /** 排序方式（仅用于空态说明，不参与渲染顺序）。 */
  sort?: OverviewSortKey;
}

/**
 * 分组行列表。
 *
 * 三种空态刻意分开，因为下一步动作完全不同：
 * 1. 账号库加载中 → 「正在加载账号…」；
 * 2. 筛选后为空 → 「没有符合当前筛选条件的账号」+ 提示切换筛选；
 * 3. 账号库为空 → 由页面层渲染专门的空态（OAuth 登录 / 导入备份两个入口），不进这里。
 */
export function OverviewRowList({
  rows,
  normalCollapsed,
  onToggleNormal,
  onOpen,
  onFocusAccount,
  loading = false,
}: OverviewRowListProps) {
  const groups = groupOverviewRows(rows);

  if (rows.length === 0) {
    return (
      <div className="rounded-xl border border-dashed border-border/70 px-4 py-10 text-center text-sm text-muted-foreground">
        {loading ? "正在加载账号…" : "没有符合当前筛选条件的账号。切换上方筛选查看其它账号。"}
      </div>
    );
  }

  return (
    <div className="space-y-4" data-overview-groups>
      {groups.attention.length > 0 ? (
        <section aria-label="需要处理" data-overview-group="attention">
          <GroupHeading title="需要处理" count={groups.attention.length} />
          <ul className="mt-1 overflow-hidden rounded-xl border border-border/60 bg-card">
            {groups.attention.map((row) => (
              <OverviewRowItem key={row.id} row={row} onOpen={onOpen} onFocusAccount={onFocusAccount} />
            ))}
          </ul>
        </section>
      ) : null}

      {groups.normal.length > 0 ? (
        <section aria-label="状态正常" data-overview-group="normal">
          <GroupHeading
            title="状态正常"
            count={groups.normal.length}
            collapse={{ collapsed: normalCollapsed, onToggle: onToggleNormal }}
          />
          {normalCollapsed ? null : (
            <ul className="mt-1 overflow-hidden rounded-xl border border-border/60 bg-card">
              {groups.normal.map((row) => (
                <OverviewRowItem key={row.id} row={row} onOpen={onOpen} onFocusAccount={onFocusAccount} />
              ))}
            </ul>
          )}
        </section>
      ) : null}
    </div>
  );
}

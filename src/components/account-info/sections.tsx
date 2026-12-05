/**
 * 「账号信息」弹窗的分区块（Q18）：账号健康 / 续期状态 / 积分摘要 / 最近使用 / 快捷动作 / 诊断。
 *
 * # 为什么单独一个模块
 *
 * 弹窗本体只负责装配（取数、开合、保存），区块本身是**纯展示 + 受控折叠**，两者拆开后
 * 弹窗保持在 500 行门禁以内（`scripts/check-structure.mjs`），区块也可以被
 * `renderToStaticMarkup` 单独断言「默认收起 / 顺序 / 文案」。
 *
 * # 折叠状态归调用方
 *
 * 「积分摘要」与「诊断信息」默认收起且**每次打开重置**（Q18 方案第 5 条）。折叠状态放在
 * 弹窗里（受控），弹窗在 `open` 变 true 时把它复位；把 `useState` 放在本模块里就没法保证复位。
 */
import { useState, type ReactNode } from "react";
import { Check, ChevronDown, Coins, Copy, Loader2, LogIn, RefreshCw } from "lucide-react";
import { toast } from "sonner";

import { chipClass } from "@/components/account-card/status-chips";
import {
  creditResources,
  formatCreditExpiry,
  formatCreditUpdatedAt,
  formatLastUsedAgo,
  lastUsedClientLabel,
} from "@/components/account-card/formatters";
import { DemoAction } from "@/components/demo-action";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { creditResourceName } from "@/lib/credit-package-names";
import { formatAmount, formatFullDateTime } from "@/lib/format";
import { cn } from "@/lib/utils";
import * as api from "@/lib/api";
import type { AccountMeta, CreditExpiry, TravelStatus } from "@/lib/types";

import type { AccountHealthSummary, RenewalStatusRow, StatusTone } from "./renewal-status";

/** 强度 → 文字色。与卡片状态 chip 的语义一致（`neutral` 不上色）。 */
const TONE_TEXT: Record<StatusTone, string> = {
  neutral: "text-muted-foreground",
  warning: "text-warning",
  danger: "text-danger",
  success: "text-success",
};

/** 强度 → 徽标底色（`neutral` 走 `secondary`，与卡片「凭据」chip 同款）。 */
const TONE_BADGE: Record<StatusTone, "secondary" | "warning" | "danger" | "success"> = {
  neutral: "secondary",
  warning: "warning",
  danger: "danger",
  success: "success",
};

/** 区块小标题（与弹窗既有 `dl` / 备注区标签同一套字号与颜色）。 */
function SectionTitle({ children, trailing }: { children: string; trailing?: ReactNode }) {
  return (
    <div className="flex items-baseline justify-between gap-2">
      <span className="text-[11px] font-medium text-muted-foreground">{children}</span>
      {trailing}
    </div>
  );
}

/** 「已复制」反馈与失败提示的唯一实现：弹窗里两处复制（UID / 内部 ID）共用。 */
export function CopyButton({ value, label }: { value: string; label: string }) {
  const [copied, setCopied] = useState(false);

  async function copy() {
    try {
      await navigator.clipboard.writeText(value);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch (error) {
      toast.error("复制失败", { description: api.asError(error) });
    }
  }

  return (
    <button
      type="button"
      className="shrink-0 cursor-pointer rounded-md p-1 text-muted-foreground transition-colors hover:bg-muted hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
      onClick={() => void copy()}
      aria-label={label}
      title={label}
    >
      {copied ? <Check className="size-3.5 text-primary" /> : <Copy className="size-3.5" />}
    </button>
  );
}

/* -------------------------------------------------------------------------- */
/* 账号健康（Q18：常显一行徽标）                                               */
/* -------------------------------------------------------------------------- */

/**
 * 账号健康（Q18）：一行徽标 + 原因原文。
 *
 * `summary === null` 表示「健康到不需要说」——剩余天数 `>= keepalive_days` 时整块不渲染，
 * 避免在正常账号上多出一行绿徽标（Q18 验收：`>=7 天不显示`）。
 */
export function AccountHealthSection({ summary }: { summary: AccountHealthSummary | null }) {
  if (!summary) return null;
  return (
    <div className="space-y-1.5">
      <SectionTitle>账号健康</SectionTitle>
      <div className="flex items-start gap-2 rounded-lg border px-3 py-2.5 text-xs">
        <Badge variant={TONE_BADGE[summary.tone]} className={chipClass}>
          {summary.label}
        </Badge>
        {summary.detail && (
          <p className={cn("min-w-0 flex-1 break-words leading-5", TONE_TEXT[summary.tone])}>
            {summary.detail}
          </p>
        )}
      </div>
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/* 续期状态（Q10：三行 + 三层风险说明）                                         */
/* -------------------------------------------------------------------------- */

export function RenewalStatusSection({
  rows,
  needsRelogin,
  riskNotes,
}: {
  rows: RenewalStatusRow[];
  /** `needsRelogin` 覆盖逐行状态色：凭据已死时逐行再按天数上色会自相矛盾。 */
  needsRelogin: boolean;
  riskNotes: string[];
}) {
  return (
    <div className="space-y-1.5">
      <SectionTitle
        trailing={
          needsRelogin ? (
            <Badge variant="danger" className={chipClass}>
              需重新登录
            </Badge>
          ) : undefined
        }
      >
        续期状态
      </SectionTitle>
      <dl className="divide-y divide-border/70 rounded-lg border text-xs">
        {rows.map((row) => {
          const tone: StatusTone = needsRelogin ? "neutral" : row.tone;
          return (
            <div key={row.key} className="flex items-baseline gap-3 px-3 py-2.5" data-row={row.key}>
              <dt className="w-[5.5rem] shrink-0 text-muted-foreground">{row.label}</dt>
              <dd className="min-w-0 flex-1">
                {row.clock ? (
                  <>
                    <span className="tabular-nums">{row.clock}</span>
                    {row.relative && (
                      <span className={cn("ml-1.5 tabular-nums", TONE_TEXT[tone])}>({row.relative})</span>
                    )}
                  </>
                ) : (
                  <span className="text-muted-foreground" title={row.missingHint}>
                    未知
                  </span>
                )}
              </dd>
            </div>
          );
        })}
      </dl>
      <ul className="space-y-0.5 text-[11px] leading-4 text-muted-foreground">
        {riskNotes.map((note) => (
          <li key={note}>{note}</li>
        ))}
      </ul>
      <p className="text-[11px] leading-4 text-muted-foreground">
        第一行只记录本工具自己的刷新；官方客户端可能已单独续期。
      </p>
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/* 积分摘要（Q18：默认收起，展开后给全部积分包）                                 */
/* -------------------------------------------------------------------------- */

export function CreditsSummarySection({
  credit,
  creditLoading,
  creditUpdatedAt,
  open,
  onOpenChange,
}: {
  credit?: CreditExpiry;
  creditLoading?: boolean;
  creditUpdatedAt?: number;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const resources = creditResources(credit);
  // 摘要行常显（总剩余 + 包数量），明细折叠：扫一眼就知道还剩多少，想看全再展开。
  const summaryText = credit
    ? credit.ok === false
      ? credit.error || "积分查询失败"
      : credit.unlimited
        ? "企业配额 · 不限量"
        : `${formatAmount(credit.totalRemaining ?? 0)} 积分 · ${resources.length} 个积分包`
    : creditLoading
      ? "积分查询中…"
      : "积分未加载";

  return (
    <Collapsible open={open} onOpenChange={onOpenChange} className="space-y-1.5">
      <div className="flex items-baseline justify-between gap-2">
        <span className="text-[11px] font-medium text-muted-foreground">积分摘要</span>
        <CollapsibleTrigger asChild>
          <button
            type="button"
            className="inline-flex cursor-pointer items-center gap-1 rounded-md text-[11px] font-medium text-primary transition-colors hover:text-primary/80 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30"
            aria-expanded={open}
          >
            {open ? "收起" : "查看全部积分包"}
            <ChevronDown className={cn("size-3.5 transition-transform", open && "rotate-180")} />
          </button>
        </CollapsibleTrigger>
      </div>
      <div className="flex items-center gap-2 rounded-lg border px-3 py-2.5 text-xs">
        <Coins className="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
        <span
          className={cn("min-w-0 flex-1 truncate", credit?.ok === false && "text-danger")}
          title={credit?.ok === false ? credit.error : summaryText}
        >
          {summaryText}
        </span>
        <span className="shrink-0 text-[11px] tabular-nums text-muted-foreground">
          {creditUpdatedAt ? `${formatCreditUpdatedAt(creditUpdatedAt)} 更新` : "—"}
        </span>
      </div>
      <CollapsibleContent>
        <div className="max-h-56 overflow-y-auto rounded-lg border">
          {resources.length === 0 ? (
            <p className="px-3 py-2.5 text-xs text-muted-foreground">
              {credit?.unlimited ? "企业配额不限量，没有可列出的积分包。" : "当前没有可展示的积分包。"}
            </p>
          ) : (
            <ul className="divide-y divide-border/70 text-xs">
              {resources.map((resource, index) => (
                <li
                  key={`${resource.packageCode ?? "resource"}-${resource.expireAt ?? "none"}-${index}`}
                  className="flex items-baseline gap-3 px-3 py-2"
                >
                  <span
                    className="min-w-0 flex-1 truncate"
                    title={creditResourceName(resource, "未命名资源包")}
                  >
                    {creditResourceName(resource, "未命名资源包")}
                  </span>
                  <span className="shrink-0 tabular-nums">{formatAmount(resource.remaining)}</span>
                  <span className="w-14 shrink-0 text-right text-[11px] tabular-nums text-muted-foreground">
                    {formatCreditExpiry(resource.expireAt)}
                  </span>
                </li>
              ))}
            </ul>
          )}
        </div>
      </CollapsibleContent>
    </Collapsible>
  );
}

/* -------------------------------------------------------------------------- */
/* 最近使用 + 今日状态（Q18：常显）                                             */
/* -------------------------------------------------------------------------- */

/**
 * 最近一次切换的文案：`3 小时前 · VS Code 插件` / `从未使用`。
 *
 * 相对时长复用卡片的 `formatLastUsedAgo`（同一套「刚刚 / N 分钟前 / N 小时前 / N 天前」），
 * 绝对时刻放在 `title` 里——280px 宽的行内塞不下两种写法，而弹窗的续期状态三行已经
 * 用过「相对 + 绝对」双写法，这里不重复占宽。
 *
 * 与卡片徽标的差别是**要说「从未使用」**：徽标在无记录时不渲染（免得变成噪音），
 * 但弹窗是信息面板，「没有记录」本身就是要回答的问题。
 */
export function lastUsedText(account: AccountMeta, now: number): string {
  const lastUsedAt = account.lastUsedAt;
  if (typeof lastUsedAt !== "number" || !Number.isFinite(lastUsedAt) || lastUsedAt <= 0) {
    return "从未使用";
  }
  const client = lastUsedClientLabel(account.lastUsedClient);
  const ago = formatLastUsedAgo(lastUsedAt, now) ?? formatFullDateTime(lastUsedAt);
  return client ? `${ago} · ${client}` : ago;
}

/** 「上次切换」的 hover 文案：绝对时刻 + 来源端（相对时长已在行内）。 */
export function lastUsedTooltip(account: AccountMeta): string | undefined {
  const lastUsedAt = account.lastUsedAt;
  if (typeof lastUsedAt !== "number" || !Number.isFinite(lastUsedAt) || lastUsedAt <= 0) {
    return undefined;
  }
  const client = lastUsedClientLabel(account.lastUsedClient);
  const absolute = formatFullDateTime(lastUsedAt);
  return client ? `${absolute} · ${client}` : absolute;
}

/** 今日签到文案：`今日已签到` / `今日未签到` / `签到状态未知`（查询中或该档位不支持签到）。 */
export function checkinStateText(todayCheckedIn: boolean | undefined): string {
  if (todayCheckedIn === undefined) return "签到状态未知";
  return todayCheckedIn ? "今日已签到" : "今日未签到";
}

/**
 * 旅行文案（与卡片 `travelTooltip` 同一套档位，不新造状态）：
 * `未旅行` / `无 Buddy` / `旅行中 · 地点 · 预计 +N` / `已结束 · 地点 · +N`。
 */
export function travelStateText(travelStatus: TravelStatus | undefined): string {
  if (!travelStatus) return "旅行状态未获取";
  const points = travelStatus.rewardCredit != null ? `+${travelStatus.rewardCredit}` : null;
  const place = travelStatus.locationName?.trim() || null;
  switch (travelStatus.label) {
    case "traveling":
      return ["旅行中", place, points ? `预计 ${points}` : null].filter(Boolean).join(" · ");
    case "finished":
      return ["已结束", place, points].filter(Boolean).join(" · ");
    case "no-buddy":
      return "无 Buddy";
    case "untraveled":
    default:
      return "未旅行";
  }
}

export function RecentUsageSection({
  account,
  now,
  todayCheckedIn,
  travelStatus,
}: {
  account: AccountMeta;
  now: number;
  todayCheckedIn?: boolean;
  travelStatus?: TravelStatus;
}) {
  const lastUsed = lastUsedText(account, now);
  const rows: Array<{ label: string; value: string; title?: string }> = [
    { label: "上次切换", value: lastUsed, title: lastUsedTooltip(account) },
    { label: "今日签到", value: checkinStateText(todayCheckedIn) },
    { label: "今日旅行", value: travelStateText(travelStatus) },
  ];
  return (
    <div className="space-y-1.5">
      <SectionTitle>最近使用与今日状态</SectionTitle>
      <dl className="divide-y divide-border/70 rounded-lg border text-xs">
        {rows.map((row) => (
          <div key={row.label} className="flex items-baseline gap-3 px-3 py-2">
            <dt className="w-[5.5rem] shrink-0 text-muted-foreground">{row.label}</dt>
            <dd className="min-w-0 flex-1 truncate" title={row.title}>
              {row.value}
            </dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/* 快捷动作（Q18：复用账号页现有 handler，不另写一套）                           */
/* -------------------------------------------------------------------------- */

/** 快捷动作的键（同一时刻只允许一个动作在跑，避免同一账号并发刷新）。 */
export type QuickActionKey = "token" | "credits" | null;

export function QuickActionsSection({
  busy,
  onRefreshToken,
  onRefreshCredits,
  onRelogin,
}: {
  busy: QuickActionKey;
  /** 缺省即不渲染可用动作（老调用方 / 截图测试不传 handler 时按钮置灰，不静默失效）。 */
  onRefreshToken?: () => void;
  onRefreshCredits?: () => void;
  onRelogin?: () => void;
}) {
  /**
   * 三个动作都只是 `page.onRefresh` / `refreshCredits` / `relogin` 的入口转发：
   * 结果提示（含 Q8 的 `kept_plaintext`「无需手动刷新」分支）与失败分类全部由账号页负责，
   * 弹窗不复制一份文案，否则两处必然漂移成「弹窗说成功、卡片说跳过」。
   */
  const actions: Array<{ key: QuickActionKey; label: string; icon: ReactNode; run?: () => void }> = [
    { key: "token", label: "立即续期", icon: <RefreshCw className="size-3.5" />, run: onRefreshToken },
    { key: "credits", label: "刷新积分", icon: <Coins className="size-3.5" />, run: onRefreshCredits },
    // 重新登录不占 busy 位：它打开新的扫码弹窗，本弹窗随即关闭。
    { key: null, label: "重新登录", icon: <LogIn className="size-3.5" />, run: onRelogin },
  ];
  return (
    <div className="space-y-1.5">
      <SectionTitle>快捷动作</SectionTitle>
      <div className="flex flex-wrap gap-2">
        {actions.map((action) => (
          <DemoAction key={action.label}>
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={busy !== null || !action.run}
              onClick={action.run}
            >
              {busy !== null && busy === action.key ? <Loader2 className="animate-spin" /> : action.icon}
              {action.label}
            </Button>
          </DemoAction>
        ))}
      </div>
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/* 诊断（Q18：默认收起）                                                       */
/* -------------------------------------------------------------------------- */

export function DiagnosticsSection({
  account,
  open,
  onOpenChange,
}: {
  account: AccountMeta;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  return (
    <Collapsible open={open} onOpenChange={onOpenChange} className="space-y-1.5">
      <div className="flex items-baseline justify-between gap-2">
        <span className="text-[11px] font-medium text-muted-foreground">诊断信息</span>
        <CollapsibleTrigger asChild>
          <button
            type="button"
            className="inline-flex cursor-pointer items-center gap-1 rounded-md text-[11px] font-medium text-primary transition-colors hover:text-primary/80 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30"
            aria-expanded={open}
          >
            {open ? "收起" : "展开"}
            <ChevronDown className={cn("size-3.5 transition-transform", open && "rotate-180")} />
          </button>
        </CollapsibleTrigger>
      </div>
      <CollapsibleContent>
        <dl className="divide-y divide-border/70 rounded-lg border text-xs">
          <div className="flex items-center gap-3 px-3 py-2">
            <dt className="w-[5.5rem] shrink-0 text-muted-foreground">内部 ID</dt>
            <dd
              className="min-w-0 flex-1 truncate font-mono text-[11px] text-muted-foreground"
              title={account.id}
            >
              {account.id}
            </dd>
            <CopyButton value={account.id} label="复制内部 ID" />
          </div>
          <div className="flex items-baseline gap-3 px-3 py-2">
            <dt className="w-[5.5rem] shrink-0 text-muted-foreground">创建时间</dt>
            <dd className="min-w-0 flex-1 tabular-nums">
              {formatFullDateTime(account.createdAt, "未知")}
            </dd>
          </div>
        </dl>
      </CollapsibleContent>
    </Collapsible>
  );
}

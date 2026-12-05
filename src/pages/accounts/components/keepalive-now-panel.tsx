import { ChevronDown, Loader2, RotateCw, X } from "lucide-react";
import { useEffect, useState } from "react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import type { AccountMeta } from "@/lib/types";
import { cn } from "@/lib/utils";

import {
  keepaliveNowPanelModel,
  type KeepaliveNowBadge,
  type KeepaliveNowState,
} from "../keepalive-now-result";

interface Props {
  /** 账号库全量（含另一档位）：结果行的 `accountId` 要在这里查显示名。 */
  accounts: AccountMeta[];
  /** 进行中 / 最近结果 / 最近失败原因。 */
  state: KeepaliveNowState;
  /** 关闭面板（进行中不允许关闭）。 */
  onDismiss: () => void;
}

/** 徽标档位 → `Badge` 的 variant（同名字段，避免组件里再写一层 switch）。 */
const BADGE_VARIANT: Record<KeepaliveNowBadge, KeepaliveNowBadge> = {
  success: "success",
  secondary: "secondary",
  warning: "warning",
  danger: "danger",
};

/**
 * 账号页「续期」的页面内结果面板（Q13）。
 *
 * 为什么不再用 toast：一轮续期最多十几行结论，toast 的折叠区只有 `max-h-48` 高、15 秒后
 * 自动消失，用户核对「第 7 个账号为什么跳过」时已经点不到了。面板常驻在工具栏下方，
 * 直到用户主动关闭或下一轮开始；**永不自动消失**。
 *
 * 四条结构约束（验收条款）：
 * 1. 标题行就是计数摘要（成功 / 跳过 / 需重登 / 失败），不开明细也能读到结论；
 * 2. 明细**可折叠**：默认展开（结果第一时间可见），账号多时可以收起来；
 * 3. 明细区 `max-h-64 overflow-y-auto` 内滚：十几个账号不会把下面的卡片挤出屏幕；
 * 4. 单行 `break-words` + 账号名 `truncate` + `title`：长账号名（备注可以是任意长）
 *    不横向撑破面板。
 *
 * 四种状态（已续期 / 已采用 / 需重登 / 跳过…）由 `../keepalive-now-result.tsx` 判定，
 * 这里只负责渲染 —— 判定与文案有单测，组件不重复实现。
 */
export function KeepaliveNowPanel({ accounts, state, onDismiss }: Props) {
  const { running, result, error } = state;
  const [detailsOpen, setDetailsOpen] = useState(true);
  // 新一轮开始 / 新结果落地时重新展开明细：上一轮用户可能收起了明细，
  // 若沿用折叠态，新结果会藏在「展开明细」后面，等于没给结论。
  useEffect(() => {
    setDetailsOpen(true);
  }, [result]);
  const visible = running || result !== null || error !== null;
  if (!visible) return null;

  const model = result ? keepaliveNowPanelModel(result, accounts) : null;

  return (
    <div
      className="mb-4 min-w-0 rounded-xl border border-border bg-muted/30 px-4 py-3"
      role="status"
      aria-live="polite"
      aria-busy={running || undefined}
    >
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <h3 className="flex items-center gap-1.5 text-sm font-semibold text-foreground">
            <RotateCw className="size-3.5" aria-hidden="true" />
            {model ? model.title : "续期"}
            {running && <span className="font-normal text-muted-foreground">进行中…</span>}
          </h3>
          <p className="mt-1 text-xs leading-5 break-words text-muted-foreground">
            {running
              ? "正在逐个续期（发请求 → 写回账号库），完成前不能重复触发，请勿关闭窗口…"
              : model
                ? model.summary
                : "上一轮没有拿到结果"}
          </p>
          {/*
            作用范围单独一行（Q19）：面板的明细只会列本次范围内的账号，用户如果以为
            「另一个档位也刷了」，看明细根本发现不了 —— 这里必须写清这一轮换了哪批人。
            Q7：整轮没开始时也留着 —— 「没开始」不等于「范围变了」，用户下一次还要靠它判断。
          */}
          {model && (
            <p className="mt-0.5 text-[11px] leading-4 break-words text-muted-foreground">
              本轮范围：
              <span className={model.scoped ? "font-medium text-foreground" : undefined}>
                {model.scope}
              </span>
            </p>
          )}
          {/*
            Q7：本轮没开始时的下一步。**只给可等待 / 可排障的方向，不给预计剩余时间**——
            剩余时间估不准，写出来就是承诺。
          */}
          {model?.hint && (
            <p className="mt-0.5 text-[11px] leading-4 break-words text-muted-foreground">
              {model.hint}
            </p>
          )}
        </div>
        <div className="flex shrink-0 items-center gap-1">
          {running && (
            <Loader2 className="size-4 animate-spin text-muted-foreground" aria-hidden="true" />
          )}
          {model && model.rows.length > 0 && (
            <Button
              variant="ghost"
              size="sm"
              className="h-7 gap-1 rounded-md px-2 text-[11px] font-normal text-muted-foreground"
              onClick={() => setDetailsOpen((open) => !open)}
              aria-expanded={detailsOpen}
              aria-controls="keepalive-now-details"
            >
              {detailsOpen ? "收起明细" : "展开明细"}
              <span className="tabular-nums">（{model.rows.length}）</span>
              <ChevronDown
                className={cn("size-3.5 transition-transform", detailsOpen && "rotate-180")}
                aria-hidden="true"
              />
            </Button>
          )}
          <Button
            variant="ghost"
            size="icon"
            className="size-7 rounded-md"
            onClick={onDismiss}
            disabled={running}
            aria-label="关闭续期结果面板"
            title={running ? "本轮还在进行中，完成后再关闭" : "关闭"}
          >
            <X />
          </Button>
        </div>
      </div>

      {/*
        整体失败（例如连不上本地服务）：只在面板里加一条说明，**不清空**已有结果行 ——
        用户仍能看到上一轮的逐账号结论。
      */}
      {error && (
        <p className="mt-2 break-words rounded-md border border-destructive/30 bg-destructive/10 px-2.5 py-1.5 text-xs leading-5 text-destructive">
          本轮失败：{error}
        </p>
      )}

      {model && model.rows.length > 0 && detailsOpen && (
        <ul
          id="keepalive-now-details"
          className="mt-3 max-h-64 space-y-1.5 overflow-y-auto pr-1"
          role="list"
        >
          {model.rows.map((row) => (
            <li
              key={row.key}
              className="flex min-w-0 items-start justify-between gap-3 rounded-lg border border-border/60 bg-background/60 px-3 py-2"
            >
              <div className="min-w-0">
                {/* 账号名可以是任意长的备注：截断 + `title` 兜底，绝不横向撑破面板。 */}
                <p className="truncate text-xs font-medium text-foreground" title={row.label}>
                  {row.label}
                </p>
                <p className="mt-0.5 break-words text-[11px] leading-4 text-muted-foreground">
                  {row.detail}
                </p>
              </div>
              <Badge variant={BADGE_VARIANT[row.badge]} className="mt-0.5 shrink-0">
                {row.badgeLabel}
              </Badge>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

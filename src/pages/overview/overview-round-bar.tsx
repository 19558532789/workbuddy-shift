/**
 * 总览页顶部的「轮次条」（R14 T02）。
 *
 * 两行：
 *
 * 1. 后台保活**最近一轮**：在不在跑 / 多久之前 / 检查了几个账号 / 本轮续期了几个；
 * 2. **频率行**：扫描间隔 + 续期间隔（档位）+「改频率 →」深链到 `设置 → 保活与续期`。
 *
 * # 为什么不用浏览器时钟
 *
 * `ageMs` 由后端算好（`KeepaliveStateSnapshot.lastCycle.ageMs`）：WebUI 可能开在另一台
 * 机器上，两边差几分钟就会把「刚刚跑过」显示成「已 2 小时未运行」。前端只用这个数，
 * 不自己拿 `Date.now()` 减 `finishedAt`。
 *
 * # 数据缺口（明确标注）
 *
 * `KeepaliveCycleSnapshot` 只有 `processed`（本轮续期成功数）与 `elapsedMs`，
 * **没有「本轮请求数」**。规格 §1 的示例写「本轮 0 次请求」，这里如实写「本轮续期 N 个」，
 * 不编一个请求数。
 */

import { Link } from "react-router-dom";

import type { CheckinConfig, KeepaliveStateSnapshot } from "@/lib/types";
import { cn } from "@/lib/utils";

/** 健康阈值：与设置页同源（`2 × 扫描间隔`），前端不写死 15 分钟。 */
const HEALTH_FACTOR = 2;

/** 「改频率 →」的落点：设置页「保活与续期」卡。 */
export const KEEPALIVE_SETTINGS_HREF = "/settings#settings-keepalive";

/** 毫秒 → 「刚刚 / N 分钟前 / N 小时前 / N 天前」（输入是后端算好的 `ageMs`）。 */
export function formatAgeText(ageMs: number): string {
  if (!Number.isFinite(ageMs) || ageMs < 60_000) return "刚刚";
  const minutes = Math.floor(ageMs / 60_000);
  if (minutes < 60) return `${minutes} 分钟前`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} 小时前`;
  return `${Math.floor(hours / 24)} 天前`;
}

/** 两行里的一段（颜色由 `tone` 决定，不写死颜色）。 */
type SegmentTone = "normal" | "muted" | "danger";

/** 续期间隔档位文案：与设置页的三档一致；手改过的数字显示「自定义」，不四舍五入。 */
export function intervalTierLabel(hours: number): string {
  if (!Number.isFinite(hours)) return "自定义";
  switch (Math.trunc(hours)) {
    case 4:
      return "积极档";
    case 12:
      return "标准档";
    case 72:
      return "保守档";
    default:
      return "自定义";
  }
}

export interface RoundBarProps {
  state: KeepaliveStateSnapshot | null;
  config: CheckinConfig | null;
  /** 账号总数（「检查 N 个」用全库数量，不是当前档位）。 */
  accountCount: number;
  /** 读取失败时的说明（只补一行灰字，不把整条换成红色错误）。 */
  error: string | null;
}

interface RoundLine {
  /** 主状态短语：`后台保活在跑` / `后台保活已关闭` / `后台轮次已 3 小时未运行`。 */
  headline: string;
  headlineTone: SegmentTone;
  /** 其余短语：最近一轮 / 检查数 / 本轮续期数。 */
  details: string[];
}

/** 第一行的文案（纯函数，便于单测）。 */
export function describeRoundLine(
  state: KeepaliveStateSnapshot | null,
  config: CheckinConfig | null,
  accountCount: number,
): RoundLine {
  if (config === null) {
    return { headline: "后台保活配置读取中…", headlineTone: "muted", details: [] };
  }
  if (config.keepalive_days <= 0) {
    return { headline: "后台保活已关闭", headlineTone: "muted", details: ["到期不会自动续"] };
  }
  if (state === null || state.lastCycle === null) {
    return { headline: "后台保活：暂无轮次记录", headlineTone: "muted", details: [] };
  }
  const cycle = state.lastCycle;
  const healthyMs = Math.max(1, state.scanIntervalMs) * HEALTH_FACTOR;
  const stale = Number.isFinite(cycle.ageMs) && cycle.ageMs > healthyMs;
  const details = [
    `最近一轮 ${formatAgeText(cycle.ageMs)}`,
    `检查 ${accountCount} 个`,
    `本轮续期 ${cycle.processed} 个`,
  ];
  if (!state.runningInThisProcess) details.push("由另一进程运行");
  if (stale) {
    const hours = Math.max(1, Math.floor(cycle.ageMs / 3_600_000));
    return { headline: `后台轮次已 ${hours} 小时未运行`, headlineTone: "danger", details };
  }
  return { headline: "后台保活在跑", headlineTone: "normal", details };
}

/** 第二行的频率描述（纯函数，便于单测）。 */
export function describeFrequency(
  state: KeepaliveStateSnapshot | null,
  config: CheckinConfig | null,
): { scan: string; interval: string } {
  const scanMs = state?.scanIntervalMs ?? 0;
  const scanMinutes = scanMs > 0 ? Math.max(1, Math.round(scanMs / 60_000)) : 15;
  if (config === null) return { scan: `扫描 每 ${scanMinutes} 分钟`, interval: "续期间隔读取中…" };
  if (config.keepalive_days <= 0) {
    return { scan: `扫描 每 ${scanMinutes} 分钟`, interval: "续期间隔：已关闭" };
  }
  const hours = config.keepalive_max_idle_hours;
  const tier = intervalTierLabel(hours);
  const suffix = config.keepalive_only_when_due ? " · 仅在临期时续期" : "";
  return {
    scan: `扫描 每 ${scanMinutes} 分钟`,
    interval: `续期间隔 ${hours} 小时（${tier}）${suffix}`,
  };
}

const HEADLINE_TONE_CLASS: Readonly<Record<SegmentTone, string>> = {
  normal: "font-medium text-foreground",
  muted: "font-medium text-muted-foreground",
  danger: "font-medium text-danger",
};

/**
 * 轮次条本体。
 *
 * 频率行在窄屏换行到第二行（`flex-wrap`），不横向滚动；「改频率 →」是唯一可点元素，
 * 跳到设置页的「续期间隔」行（T03 的深链行为）。
 */
export function OverviewRoundBar({ state, config, accountCount, error }: RoundBarProps) {
  const line = describeRoundLine(state, config, accountCount);
  const frequency = describeFrequency(state, config);
  const dotTone: SegmentTone = line.headlineTone === "danger" ? "danger" : line.headlineTone === "muted" ? "muted" : "normal";

  return (
    <section
      aria-label="后台保活状态"
      className="mb-3 rounded-[10px] border border-border/60 bg-card px-3 py-2"
      data-overview-round-bar
    >
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-[12px] text-muted-foreground">
        <span
          className={cn(
            "size-1.5 shrink-0 rounded-full",
            dotTone === "danger" ? "bg-danger" : dotTone === "muted" ? "bg-muted-foreground/50" : "bg-success",
          )}
          aria-hidden="true"
        />
        <span className={HEADLINE_TONE_CLASS[line.headlineTone]}>{line.headline}</span>
        {line.details.map((detail) => (
          <span key={detail} className="flex items-center gap-2">
            <span className="text-border" aria-hidden="true">
              ·
            </span>
            <span className="tabular-nums">{detail}</span>
          </span>
        ))}
        <span className="ml-auto flex flex-wrap items-center gap-x-2 gap-y-1 border-border/60 pl-2 sm:border-l">
          <span className="text-muted-foreground">
            频率：<span className="tabular-nums">{frequency.scan}</span>
            <span className="mx-1 text-border" aria-hidden="true">
              ·
            </span>
            <span className="tabular-nums">{frequency.interval}</span>
          </span>
          <Link
            to={KEEPALIVE_SETTINGS_HREF}
            className="whitespace-nowrap font-medium text-primary outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring/50"
            data-overview-frequency-link
          >
            改频率 →
          </Link>
        </span>
      </div>
      {error ? (
        <p className="mt-1 text-[11px] leading-4 text-muted-foreground">保活状态读取失败：{error}</p>
      ) : null}
    </section>
  );
}

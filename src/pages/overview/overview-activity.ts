/**
 * 总览页「最近一次手动 / 后台续期」的展示口径（R14 T02/T04）。
 *
 * # 数据来源与边界
 *
 * 入参是 T01 的 `getRefreshActivity()` 回包（`refresh-audit.jsonl` 的只读聚合），
 * 本模块**只翻译、不推断**：
 *
 * - 记录为 `null`（审计里查不到，含被 500 行环形日志裁掉）→ 「无记录」。**不写「从未」**——
 *   数据上无法把「从来没续过」与「记录被裁掉」区分开，写「从未」会造出一个假事实；
 * - 整个回包为空数组（文件缺失 / 损坏 / 为空）→ 同样按「无记录」处理，不报错；
 * - `outcome` 是受控枚举原样透传，这里按前缀分三组（成功 / 失败 / 跳过）后配中文；
 *   后端已经给了中文 `reason`，直接上屏，不再二次翻译（否则同一份原因会出现两种措辞）。
 *
 * # 为什么不显示「未到期」「官方客户端在用」这类跳过原因
 *
 * 那几种原因只存在于 `run_keepalive_now` 的逐账号结论里（`skipped.reason`），
 * `refresh-audit.jsonl` 一行都不记（它只有 7 个 outcome）。总览页按 T01 的契约只读审计，
 * 因此**只显示审计里确实写着的原因**：查不到就给「跳过」，绝不替后端编一个原因。
 * 这类状态由「建议行 / 保活徽标」表达（见 `overview-status.ts`），不在第二行猜。
 */

import { formatStatusClock } from "@/components/account-info/renewal-status";
import { pad2 } from "@/lib/format";
import { isUsableTimestamp } from "@/lib/format";
import type { RefreshActivityEntry } from "@/lib/types";

const DAY_MS = 86_400_000;

/** 结果语义：成功 / 失败 / 跳过 / 无记录。颜色与文案都由它决定。 */
export type ActivityTone = "ok" | "bad" | "skip" | "muted";

/** 一条已就绪的记录（组件不再做任何兜底）。 */
export interface ActivityView {
  /** 相对时间：`今天 20:53` / `昨天 09:10` / `3 天前` / `12/29` / `无记录`。 */
  when: string;
  /** 结果：`成功` / `失败（已吊销）` / `跳过（加密信封不改库）` / `无记录`。 */
  result: string;
  tone: ActivityTone;
  /** 绝对时刻 + 原始 outcome，只进 tooltip（英文枚举不上屏）。 */
  title: string | null;
  /** 记录时刻；`null` = 无记录（排序/统计用）。 */
  at: number | null;
}

/** 当天零点（本地时区）：用来算「今天 / 昨天 / N 天前」。 */
function startOfDay(ts: number): number {
  const date = new Date(ts);
  date.setHours(0, 0, 0, 0);
  return date.getTime();
}

/** `12/29`：到期列的绝对日期（不带年份，总览页只需要「哪一天」）。 */
export function shortDate(ts: number | null | undefined): string | null {
  if (!isUsableTimestamp(ts)) return null;
  const date = new Date(ts);
  if (Number.isNaN(date.getTime())) return null;
  return `${pad2(date.getMonth() + 1)}/${pad2(date.getDate())}`;
}

/**
 * 记录时刻 → 第二行的时间短语。
 *
 * 口径：当天给「今天 HH:mm」，昨天给「昨天 HH:mm」，一周内给「N 天前」，
 * 更早给 `MM/DD`（绝对日期，跨月也不会读成「37 天前」）。
 * 缺失 / 非法一律「无记录」，绝不出现 `NaN` 或「Invalid Date」。
 */
export function formatActivityWhen(at: number | null | undefined, now: number): string {
  if (!isUsableTimestamp(at)) return "无记录";
  const date = new Date(at);
  if (Number.isNaN(date.getTime())) return "无记录";
  const clock = `${pad2(date.getHours())}:${pad2(date.getMinutes())}`;
  const diffDays = Math.round((startOfDay(now) - startOfDay(at)) / DAY_MS);
  if (diffDays <= 0) return `今天 ${clock}`;
  if (diffDays === 1) return `昨天 ${clock}`;
  if (diffDays < 7) return `${diffDays} 天前`;
  return shortDate(at) ?? "无记录";
}

/** outcome 分组。未知值按「失败」处理：宁可让用户看一眼，也不把异常静默成成功。 */
function outcomeGroup(outcome: string): ActivityTone {
  if (outcome === "refreshed" || outcome === "adopted") return "ok";
  if (outcome.startsWith("skipped") || outcome === "kept_plaintext") return "skip";
  return "bad";
}

/** 结果文案：`成功` / `失败（原因）` / `跳过（原因）`；跳过没有原因时只写「跳过」。 */
function resultText(entry: RefreshActivityEntry, tone: ActivityTone): string {
  if (tone === "ok") return "成功";
  const reason = entry.reason?.trim() ?? "";
  if (tone === "skip") return reason ? `跳过（${reason}）` : "跳过";
  return reason ? `失败（${reason}）` : "失败";
}

/** 一条记录 → 视图；`null` 记录给「无记录」（占位不可省略，否则用户分不清「没记录」与「没显示」）。 */
export function activityView(
  entry: RefreshActivityEntry | null | undefined,
  now: number,
  source: "manual" | "auto",
): ActivityView {
  if (!entry || !isUsableTimestamp(entry.at)) {
    return {
      when: "无记录",
      result: "无记录",
      tone: "muted",
      title: source === "manual" ? "审计日志里没有手动续期记录" : "审计日志里没有后台续期记录",
      at: null,
    };
  }
  const tone = outcomeGroup(entry.outcome);
  const clock = formatStatusClock(entry.at);
  return {
    when: formatActivityWhen(entry.at, now),
    result: resultText(entry, tone),
    tone,
    title: clock ? `${clock} · ${entry.outcome}` : entry.outcome,
    at: entry.at,
  };
}

/** 「最近活动」排序用的时刻：手动 / 后台 / 上次切号三者取最大；全无 → `null`。 */
export function latestActivityAt(candidates: readonly (number | null | undefined)[]): number | null {
  let latest: number | null = null;
  for (const candidate of candidates) {
    if (!isUsableTimestamp(candidate)) continue;
    if (latest === null || candidate > latest) latest = candidate;
  }
  return latest;
}

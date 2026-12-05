import type { KeepaliveStateSnapshot } from "@/lib/types";

/**
 * 「后台保活状态」区块的文案与判据（Q15）——**纯函数**，不碰 DOM、不读时钟。
 *
 * 为什么单独一层：这三行是用户唯一能验证「不打开窗口时到底有没有在保活」的地方，
 * 判据错一次就是「明明在跑却报警」或「早就停了却说正常」。把它从卡片里拆出来，
 * 单测能逐条钉住时钟回拨、无记录、由另一进程运行、超时告警四种边界
 * （对应 `keepalive-state.test.ts`）。
 *
 * 时间**一律用后端算好的 `ageMs`**：网页版可能开在另一台机器上，浏览器时钟与服务端
 * 差几分钟就会把「刚跑过」判成「已 2 小时未运行」。`finishedAt` 只用于显示 HH:MM。
 */

/** 状态行的语气：正常 / 中性（不需要担心）/ 警告。 */
export type StatusTone = "ok" | "muted" | "warning";

export interface StatusLine {
  tone: StatusTone;
  text: string;
}

/**
 * 健康阈值倍数：超过 `2 × 扫描间隔` 才告警。
 *
 * 取 2 而不是 1：扫描间隔是 15 分钟，一次 tick 被上一轮挡掉（跨进程「刚跑过」窗口）、
 * 或机器刚好在睡眠，1× 立刻报警只会制造噪声；2× 仍然能在「真的停了」时及时说话。
 */
export const STALE_INTERVAL_MULTIPLIER = 2;

/** 扫描间隔缺失/非法时的兜底（等于 core 的 15 分钟）：宁可晚报警，也不报假警。 */
const FALLBACK_SCAN_INTERVAL_MS = 15 * 60_000;

/** 健康阈值（毫秒）。间隔来自接口，前端不写死 15 分钟。 */
export function stalenessThresholdMs(scanIntervalMs: number): number {
  const interval =
    Number.isFinite(scanIntervalMs) && scanIntervalMs > 0
      ? scanIntervalMs
      : FALLBACK_SCAN_INTERVAL_MS;
  return interval * STALE_INTERVAL_MULTIPLIER;
}

/** `finishedAt` → 本地 `HH:MM`；非法/缺失返回空串（调用方据此省略这段）。 */
export function formatClock(finishedAt: number): string {
  if (!Number.isFinite(finishedAt) || finishedAt <= 0) return "";
  const date = new Date(finishedAt);
  const hours = date.getHours();
  const minutes = date.getMinutes();
  if (!Number.isFinite(hours) || !Number.isFinite(minutes)) return "";
  return `${String(hours).padStart(2, "0")}:${String(minutes).padStart(2, "0")}`;
}

/** 毫秒 → 「0.5」/「2.5」/「26」（不带单位，单位由调用方的句子给）。 */
export function formatAgeHours(ageMs: number): string {
  if (!Number.isFinite(ageMs) || ageMs <= 0) return "0";
  const hours = ageMs / 3_600_000;
  if (hours < 10) {
    const rounded = Math.round(hours * 10) / 10;
    return Number.isInteger(rounded) ? String(rounded) : rounded.toFixed(1);
  }
  return String(Math.round(hours));
}

/**
 * 第二行「当前进程」。
 *
 * 三种状态在这里分叉，**关键是不能把「另一进程在跑」说成「没在跑」**：
 * - 本进程写的上一轮 → 「运行中（上次 HH:MM，处理 N 个）」；
 * - 另一进程写的、且很新 → 「由另一进程运行（…）」——WebUI/Docker 在跑、桌面端没开时，
 *   用户看到的必须是「有人在做」，不是「没检测到」；
 * - 完全没有记录（老版本 / 从未跑过 / 文件被删）→ 「暂无轮次记录」，不是错误。
 */
export function describeCurrentProcess(state: KeepaliveStateSnapshot): StatusLine {
  const cycle = state.lastCycle;
  if (!cycle) return { tone: "muted", text: "暂无轮次记录" };
  const clock = formatClock(cycle.finishedAt);
  if (!clock) return { tone: "muted", text: "上次轮次未记录完成时间" };
  const detail = `上次 ${clock}，处理 ${cycle.processed} 个`;
  return state.runningInThisProcess
    ? { tone: "ok", text: `运行中（${detail}）` }
    : { tone: "ok", text: `由另一进程运行（${detail}）` };
}

/**
 * 第三行「轮次健康」。
 *
 * `keepaliveDisabled` 优先：用户把保活关了，就不该看到「后台轮次已 N 小时未运行」这种
 * 看起来像故障的告警——那时**确实不会有轮次**，这是配置意图，不是健康问题。
 */
export function describeHealth(
  state: KeepaliveStateSnapshot,
  keepaliveDisabled: boolean,
): StatusLine {
  if (keepaliveDisabled) {
    return { tone: "muted", text: "后台保活已关闭，不会有新的轮次" };
  }
  const cycle = state.lastCycle;
  if (!cycle) return { tone: "muted", text: "还没有后台轮次记录" };
  if (!formatClock(cycle.finishedAt)) {
    return { tone: "muted", text: "上次轮次未记录完成时间" };
  }
  const ageMs = Number.isFinite(cycle.ageMs) ? Math.max(0, cycle.ageMs) : 0;
  if (ageMs > stalenessThresholdMs(state.scanIntervalMs)) {
    return { tone: "warning", text: `后台轮次已 ${formatAgeHours(ageMs)} 小时未运行` };
  }
  if (ageMs < 60_000) return { tone: "ok", text: "正常（刚刚跑过）" };
  return { tone: "ok", text: `正常（${Math.round(ageMs / 60_000)} 分钟前跑过）` };
}

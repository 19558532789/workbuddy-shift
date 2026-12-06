/**
 * 保活「临期」徽标（Q9）：判据从「距上次续期多久」改成「凭据还有多久到期」。
 *
 * # 为什么改判据
 *
 * 旧判据是「闲置超过 `keepalive_max_idle_hours` 的两倍」→ 弹「已 N 小时未续期」。当前账号由
 * 官方客户端续期时本工具**不会**推进 `refreshedAt`，于是剩余 25 天（609 小时）的健康账号被
 * 报成「已 62 小时未续期」——用户看到的是一条永远不会消失的误报。到期时间是上游给的客观值，
 * 用它判定既准确，又能和托盘（`keepalive_overdue_accounts` → `overdue_from_expiry`）同源。
 *
 * # 阈值与分级（只有一份来源）
 *
 * 阈值 = 设置里的 `keepalive_days`（默认 7 天；`<= 0` 表示关闭后台保活，整条判据不生效）。
 * 分级与「账号信息」弹窗（Q10）共用 `renewal-status.ts` 的 `expiryTone`：
 * 剩余 ≥ 阈值不显示 / < 阈值 warning / < 3 天 danger / 已过期 danger。
 * 天数与小时的切换点也复用它（`formatExpiryRemaining`），同一账号在卡片与弹窗里读数一致。
 *
 * # `expiresAt` 缺失时退化（兜底，不新增误报）
 *
 * 账号库里没有到期时间时，退回旧的闲置判据（与 core 的 `overdue_from_idle` 逐字一致：
 * 闲置两倍间隔、最低 6 小时），文案仍是「已 N 小时未续期」。用户开了「仅在临期时续期」
 * （`keepalive_only_when_due`）后闲置维度不参与续期，兜底也一并关闭——否则会报一个本工具
 * 根本不会去续期的账号。
 *
 * # 兜底文案的三级：续期时间 → 检查时间 → 未知
 *
 * 1. `refreshedAt` 可用 → `已 N 小时未续期`（真正的闲置时长）；
 * 2. `refreshedAt` 不可用但 `lastCheckedAt` 可用 → `最近检查：N 小时前`。信封 / 已吊销账号
 *    永远走不到「推进 refreshedAt」那一步，但它们**每次被检查**都会在审计里留一行，
 *    后端把它聚合成 `lastCheckedAt` 下发；
 * 3. 两个都没有 → `续期时间未知`。绝不拿 `createdAt` 冒充（R14 线上「已 408 小时未续期」
 *    就是账号年龄被当成了闲置时长）。
 */
import {
  expiryTone,
  formatExpiryRemaining,
  normalizeKeepaliveDays,
} from "@/components/account-info/renewal-status";
import { isUsableTimestamp } from "@/lib/format";
import type { AccountMeta, CheckinConfig } from "@/lib/types";

import { keepaliveWarningHours } from "../keepalive-notices";

const HOUR_MS = 3_600_000;
const MINUTE_MS = 60_000;

/**
 * 「多久以前检查的」：分钟 → 小时 → 天。
 *
 * 取整一律向下（`floor`）：宁可说「3 小时前」也不说「4 小时前」，避免把时间往旧了说。
 * 负数（时钟回拨 / 时间戳在未来）压成 0 → 「刚刚」，不显示 `-3 小时前` 这种鬼话。
 */
function formatCheckedAgo(elapsedMs: number): string {
  const minutes = Math.max(0, Math.floor(elapsedMs / MINUTE_MS));
  if (minutes < 1) return "刚刚";
  if (minutes < 60) return `${minutes} 分钟前`;
  const hours = Math.floor(minutes / 60);
  if (hours < 48) return `${hours} 小时前`;
  return `${Math.floor(hours / 24)} 天前`;
}

/** 徽标颜色的两档（`warning` 黄 / `danger` 红）。 */
export type KeepaliveOverdueLevel = "warning" | "danger";

/**
 * hover 说明：一句话说清「为什么报」。
 *
 * 不再写「超过 N 小时预警阈值」——那是旧判据的说法，用户已经不关心「多久没续期」，
 * 只关心「到期前有没有续上」。
 */
export const KEEPALIVE_OVERDUE_HINT = "后台保活尚未成功续期，可能被上游回收";

/**
 * 只有「检查时间」可用时的 hover 说明。
 *
 * 与上面那条的区别：这里**不能**断言「没续上」——信封账号每次检查都会得出「不改库」的
 * 结论，根本走不到续期那一步。说明只解释这条文案是什么，不制造新的误报。
 */
export const KEEPALIVE_LAST_CHECKED_HINT =
  "这个账号没有可用的到期 / 续期时间；这里显示的是后台最近一次检查它的时刻";

export interface KeepaliveOverdueChipState {
  /** 徽标文案（`还剩 N 天到期` / `已过期 N 天` / 兜底：`已 N 小时未续期`）。 */
  label: string;
  /** hover 说明，见 [`KEEPALIVE_OVERDUE_HINT`]。 */
  hint: string;
  /** 颜色分级：`warning` 黄、`danger` 红（含已过期）。 */
  level: KeepaliveOverdueLevel;
  /**
   * 判据来源：`expiry` = 到期（主路径）；`idle` = `expiresAt` 不可用时的兜底。
   *
   * 只用于诊断与单测断言，卡片不直接展示它——两种判据的文案已经各自写清了。
   */
  criterion: "expiry" | "idle";
}

/**
 * 到期文案：`还剩 N 天到期` / `已过期 N 天`。
 *
 * 数字部分**复用** Q10 的 `formatExpiryRemaining`（≥48 小时说天、≥1 小时说小时、不足一小时
 * 说分钟、过期后同理），只在「还没过期」那一支补上「到期」两个字；过期文案本身已经完整，
 * 再加「到期」会读成「已过期 2 天到期」。
 */
function expiryLabel(expiresAt: number, now: number): string {
  const remaining = formatExpiryRemaining(expiresAt, now);
  if (!remaining) return "到期时间未知";
  return remaining.startsWith("已过期") ? remaining : `${remaining}到期`;
}

/**
 * 卡片上的保活临期徽标；`null` = 不显示（健康、判据不生效或账号已被吊销）。
 *
 * 判定顺序与 core 的 `keepalive_overdue_accounts` 完全一致（见文件头）：
 * 1. 关闭后台保活（`keepalive_days <= 0`）或 `needsRelogin` → 不显示；
 * 2. `expiresAt` 可用 → 只按到期判据，健康就是健康；
 * 3. `expiresAt` 不可用 → 退化到闲置判据（`keepalive_only_when_due` 开启时不退化）。
 */
export function keepaliveOverdueChip(
  account: AccountMeta,
  config: CheckinConfig | null | undefined,
  now: number,
): KeepaliveOverdueChipState | null {
  if (!config || account.needsRelogin) return null;
  // 时钟本身不可用时不猜（否则所有差值都会变成 NaN）。
  if (!Number.isFinite(now)) return null;
  const keepaliveDays = normalizeKeepaliveDays(config.keepalive_days);
  if (keepaliveDays <= 0) return null;

  // 1）到期判据（主路径）。`expiryTone` 已经把「缺失 / 已过期 / <3 天 / <N 天」四档算好，
  //    这里只做「要不要显示」与文案，不再自己比一遍毫秒，避免两处阈值各写一份。
  const tone = expiryTone(account.expiresAt, now, keepaliveDays);
  if (tone === "warning" || tone === "danger") {
    const expiresAt = account.expiresAt;
    return {
      label: isUsableTimestamp(expiresAt) ? expiryLabel(expiresAt, now) : "到期时间未知",
      hint: KEEPALIVE_OVERDUE_HINT,
      level: tone,
      criterion: "expiry",
    };
  }
  // `expiresAt` 可用 = 有结论（健康就到此为止）。`expiryTone` 对缺失返回 `neutral`，
  // 两种情形都是 `neutral`，所以这里必须按「有没有可用到期时间」分流，不能只看 tone。
  if (isUsableTimestamp(account.expiresAt)) return null;

  // 2）退化：`expiresAt` 不可用时才用旧的闲置判据，且必须是「闲置维度仍在生效」的配置。
  if (config.keepalive_only_when_due) return null;
  // **不再用 `createdAt` 兜底**（R14 线上：信封账号 expiresAt 为空、refreshedAt 又从未被推进，
  // 兜底到创建时间后显示「已 408 小时未续期」，实际那是账号年龄，不是没续期的时长）。
  const lastRenewedAt = account.refreshedAt;
  if (!isUsableTimestamp(lastRenewedAt)) {
    // 没有续期时间时，退一步说「最近一次检查」：信封 / 已吊销账号每次检查都不会改库，
    // `refreshedAt` 永远为空，但审计里每次检查都有一行时间戳（后端 `lastCheckedAt`）。
    // 这比「续期时间未知」有用得多：用户能看出后台还在看这个账号，只是没结论。
    if (isUsableTimestamp(account.lastCheckedAt)) {
      return {
        label: `最近检查：${formatCheckedAgo(now - account.lastCheckedAt)}`,
        hint: KEEPALIVE_LAST_CHECKED_HINT,
        level: "warning",
        criterion: "idle",
      };
    }
    // 连检查时间都没有（从未检查 / 审计被环形裁掉）→ 只说「未知」，不编造小时数。
    return {
      label: "续期时间未知",
      hint: KEEPALIVE_OVERDUE_HINT,
      level: "warning",
      criterion: "idle",
    };
  }
  const idleHours = Math.max(0, Math.floor((now - lastRenewedAt) / HOUR_MS));
  if (idleHours < keepaliveWarningHours(config)) return null;
  return {
    label: `已 ${idleHours} 小时未续期`,
    hint: KEEPALIVE_OVERDUE_HINT,
    level: "warning",
    criterion: "idle",
  };
}

import {
  readPreference,
  usePersistedPreference,
  usePersistedPreferenceState,
  writePreference,
  type PersistedPreferenceOptions,
} from "@/lib/persisted-preference";
import type { CreditResource } from "@/lib/types";

/**
 * 积分进度条「正常可用」状态的配色方案（设置 → 外观里可选）。
 *
 * 语义：
 * - `theme`（**默认**）：正常可用沿用主题数据蓝 `--data-series-blue`，与 0.5.0 线上观感一致；
 * - `traffic`：正常可用用绿（绿 / 橙 / 红三态，PR #30 的观感），适合把「还剩多少」当红绿灯看。
 *
 * 临期橙与已过期红两套完全相同：这两态表达的是**风险**，不该被用户偏好改掉，
 * 否则「临期」可能在两套配色里长得不一样，反而看不出紧迫程度。
 *
 * 两种「正常态」都走数据系列 token：默认蓝用 `--data-series-blue`，traffic 的绿用
 * `--data-series-green`（见 `index.css`）。**组件层不写字面色值**，也不直接引用调色板
 * 色阶类——换主题 / 深色适配只改 token，改一处即全站生效。
 *
 * 类名字符串必须是字面量：Tailwind 只静态扫描源码里的完整类名，运行时拼接（`bg-${x}`）
 * 会被裁掉，生产构建里条子直接没有颜色。所以两套色调写成常量表，不做字符串运算。
 */

/** 用户可选的积分条配色。 */
export type CreditBarPalette = "theme" | "traffic";

/** 三态配色：正常可用 / 即将过期 / 已过期。 */
export interface CreditBarTones {
  normal: string;
  expiringSoon: string;
  expired: string;
}

/** 默认配色：主题蓝（不改动既有观感）。 */
export const DEFAULT_CREDIT_BAR_PALETTE: CreditBarPalette = "theme";

/** 已过期：两套配色共用（风险色不随偏好变化）。 */
const EXPIRED_TONE = "bg-red-600/60 dark:bg-red-400/60";
/** 即将过期：两套配色共用。 */
const EXPIRING_SOON_TONE = "bg-orange-500/80";
/** 正常可用 · 主题蓝。 */
const THEME_NORMAL_TONE = "bg-[var(--data-series-blue)]";
/** 正常可用 · 绿橙红里的绿：同样走数据系列 token（`--data-series-green`，75% 不透明度）。 */
const TRAFFIC_NORMAL_TONE = "bg-[var(--data-series-green)]/75";

/** 两套色调的唯一来源；调用方只读，不要就地改写。 */
const CREDIT_BAR_TONES: Record<CreditBarPalette, CreditBarTones> = {
  theme: {
    normal: THEME_NORMAL_TONE,
    expiringSoon: EXPIRING_SOON_TONE,
    expired: EXPIRED_TONE,
  },
  traffic: {
    normal: TRAFFIC_NORMAL_TONE,
    expiringSoon: EXPIRING_SOON_TONE,
    expired: EXPIRED_TONE,
  },
};

/** 取某个配色的三态类名（纯函数，测试与渲染共用）。 */
export function creditBarTones(palette: CreditBarPalette): CreditBarTones {
  return CREDIT_BAR_TONES[palette];
}

/**
 * localStorage 偏好：键 `workbuddy-shift.credit.palette`，值 `"theme"` / `"traffic"`。
 *
 * `parse` 只认这两个值，其它一律回退 `"theme"`：曾经存过别的方案名或手改坏了，
 * 都该看到默认观感，而不是条子变成透明。
 */
export const CreditBarPalettePreference: PersistedPreferenceOptions<CreditBarPalette> = {
  key: "workbuddy-shift.credit.palette",
  fallback: DEFAULT_CREDIT_BAR_PALETTE,
  parse: (raw) => (raw === "theme" || raw === "traffic" ? raw : null),
  serialize: (value) => value,
  eventName: "workbuddy-shift:credit-palette-changed",
};

/** 读取当前配色（存储不可用 / 损坏时回退默认）。 */
export function getCreditBarPalette(): CreditBarPalette {
  return readPreference(CreditBarPalettePreference);
}

/** 写入配色并通知同页面订阅者（跨标签页走原生 storage 事件）。 */
export function setCreditBarPalette(palette: CreditBarPalette): void {
  writePreference(CreditBarPalettePreference, palette);
}

/** 订阅配色偏好，返回当前值；设置页改动后所有积分条即时同步。 */
export function useCreditBarPalette(): CreditBarPalette {
  return usePersistedPreference(CreditBarPalettePreference);
}

/**
 * 订阅配色偏好并返回 `[当前值, 写入函数]`（设置页的下拉用）。
 *
 * 写入函数先更新订阅者再落盘，存储不可用时本次会话内仍然生效。
 */
export function useCreditBarPaletteState(): [CreditBarPalette, (palette: CreditBarPalette) => void] {
  return usePersistedPreferenceState(CreditBarPalettePreference);
}

/** 当前配色对应的三态类名（组件内取一次，避免每个条形重复读偏好）。 */
export function useCreditBarTones(): CreditBarTones {
  return creditBarTones(useCreditBarPalette());
}

const DAY_MS = 24 * 60 * 60 * 1000;

/**
 * 「紧急到期」窗口的可选天数。
 *
 * 这是**红色**这一档的判定口径，与配色偏好无关：临期橙与过期红两套配色完全相同，
 * 因为这两态表达风险，不该被用户偏好改掉；但「多久算紧急」是用户自己的判断
 * （Q21：写死的 24 小时改为 1 / 3 / 7 天可配），所以单独做成一个持久化偏好。
 *
 * 取值收敛到 1 / 3 / 7 三档而不是任意天数：这三个值对应「明天要用完 / 本周内 /
 * 这段时间不看就得补」三种真实节奏，任意值只会让「多红算红」变成没法解释的数。
 */
export type UrgentWindowDays = 1 | 3 | 7;

/** 设置页下拉的选项顺序：由紧到松。 */
export const URGENT_WINDOW_OPTIONS: readonly UrgentWindowDays[] = [1, 3, 7];

/** 出厂默认 1 天（= 改造前写死的 24 小时，老用户观感不变）。 */
export const DEFAULT_URGENT_WINDOW_DAYS: UrgentWindowDays = 1;

/**
 * 默认窗口对应的毫秒数（既有导出，保持兼容）。
 *
 * 取值仍是 24 小时：改造前它既是默认值又是唯一值，现在只是**默认值**——
 * 真正判定时用 [`urgentWindowMs`] 读偏好，不要直接拿这个常量做比较。
 */
export const URGENT_WINDOW_MS = DAY_MS;

/**
 * 紧急窗口偏好：键 `workbuddy-shift.credit.urgent-window-days`，值 `"1"` / `"3"` / `"7"`。
 *
 * `parse` 只认这三档，其它一律回退默认：曾存过别的值（手改、旧方案名）时，
 * 用户应当看到默认观感，而不是一个「所有包都变红」或「永远不红」的窗口。
 */
export const UrgentWindowPreference: PersistedPreferenceOptions<UrgentWindowDays> = {
  key: "workbuddy-shift.credit.urgent-window-days",
  fallback: DEFAULT_URGENT_WINDOW_DAYS,
  parse: (raw) => (raw === "1" ? 1 : raw === "3" ? 3 : raw === "7" ? 7 : null),
  serialize: (value) => String(value),
  eventName: "workbuddy-shift:credit-urgent-window-changed",
};

/** 读取紧急窗口天数（存储不可用 / 损坏时回退默认）。 */
export function getUrgentWindowDays(): UrgentWindowDays {
  return readPreference(UrgentWindowPreference);
}

/** 写入紧急窗口天数并通知同页面订阅者（跨标签页走原生 storage 事件）。 */
export function setUrgentWindowDays(days: UrgentWindowDays): void {
  writePreference(UrgentWindowPreference, days);
}

/** 订阅紧急窗口偏好并返回 `[当前值, 写入函数]`（设置页的下拉用）。 */
export function useUrgentWindowDaysState(): [UrgentWindowDays, (days: UrgentWindowDays) => void] {
  return usePersistedPreferenceState(UrgentWindowPreference);
}

/** 当前紧急窗口的毫秒数；调用方不传时按偏好取值。 */
export function urgentWindowMs(days: UrgentWindowDays = getUrgentWindowDays()): number {
  return days * DAY_MS;
}

/**
 * 距到期是否已进入紧急窗口（含已到期）。
 *
 * 到期时间缺失或非法 = 长期包，永远不算紧急（否则 `null - now` 会被算成负数命中）。
 *
 * 放在 `lib` 而不是某个页面里：积分明细页与账号卡片的积分条是**同一套三档语义**，
 * 两处各写一份判定必然漂移——账号卡片此前只认 `expired`/`expiringSoon` 两个后端字段，
 * 于是「24 小时内到期」永远不会变红，和明细页对不上（2026-12-01 用户实证）。
 *
 * `windowMs` 默认**在调用时**读偏好（而不是模块加载时算一次常量）：用户在设置页
 * 改完窗口回到账号页，下一次渲染就是新口径，不需要重启。
 */
export function isUrgentExpiry(
  resource: CreditResource,
  now: number,
  windowMs: number = urgentWindowMs(),
): boolean {
  const expireAt = resource.expireAt;
  if (typeof expireAt !== "number" || !Number.isFinite(expireAt)) return false;
  return expireAt - now <= windowMs;
}

/**
 * 三档条形颜色：紧急窗口内到期红 > 临期橙 > 正常色。
 *
 * **已用完的包不参与判定**：它没有「再不用就没了」的紧迫性，调用方应先按
 * `remaining > 0` 过滤；这里不做过滤是为了让纯函数可单独测试。
 */
export function creditBarTone(
  resource: CreditResource,
  tones: CreditBarTones,
  now: number,
  windowMs: number = urgentWindowMs(),
): string {
  if (isUrgentExpiry(resource, now, windowMs)) return tones.expired;
  if (resource.expiringSoon) return tones.expiringSoon;
  return tones.normal;
}

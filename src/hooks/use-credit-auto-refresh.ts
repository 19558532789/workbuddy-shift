import {
  readPreference,
  usePersistedPreference,
  usePersistedPreferenceState,
  writePreference,
  type PersistedPreferenceOptions,
} from "@/lib/persisted-preference";
import { useVisibleInterval } from "@/hooks/use-visible-interval";
import { useAccountsStore } from "@/stores/accounts";

/** 默认刷新间隔（30 分钟）。改造前这是唯一取值，现在是默认值。 */
export const CREDIT_REFRESH_INTERVAL_MS = 30 * 60 * 1000;

const MINUTE_MS = 60 * 1000;

/**
 * 积分自动刷新的间隔档位（Q21）。
 *
 * `"off"` = **不发任何自动请求**：首次进入仍会补拉一次缺失的积分（否则卡片上是空的），
 * 之后只有用户手动刷新才会更新。原先这个值是写死的 30 分钟常量，用户没法关。
 */
export type CreditRefreshInterval = 10 | 30 | 60 | "off";

/** 设置页下拉的选项顺序：由密到松，最后一项是「关闭」。 */
export const CREDIT_REFRESH_INTERVAL_OPTIONS: readonly CreditRefreshInterval[] = [10, 30, 60, "off"];

/** 出厂默认 30 分钟（= 改造前写死的间隔，老用户行为不变）。 */
export const DEFAULT_CREDIT_REFRESH_INTERVAL: CreditRefreshInterval = 30;

/**
 * 刷新间隔偏好：键 `workbuddy-shift.credit.refresh-interval`，值 `"10"` / `"30"` / `"60"` / `"off"`。
 *
 * `parse` 只认这四档：手改坏、存过旧值（例如分钟数带单位）时回退默认，
 * 而不是让窗口变成一个「几乎每渲染一次就刷新」的怪值。
 */
export const CreditRefreshIntervalPreference: PersistedPreferenceOptions<CreditRefreshInterval> = {
  key: "workbuddy-shift.credit.refresh-interval",
  fallback: DEFAULT_CREDIT_REFRESH_INTERVAL,
  parse: (raw) => {
    if (raw === "off") return "off";
    if (raw === "10") return 10;
    if (raw === "30") return 30;
    if (raw === "60") return 60;
    return null;
  },
  serialize: (value) => String(value),
  eventName: "workbuddy-shift:credit-refresh-interval-changed",
};

/** 读取刷新间隔档位（存储不可用 / 损坏时回退默认 30 分钟）。 */
export function getCreditRefreshInterval(): CreditRefreshInterval {
  return readPreference(CreditRefreshIntervalPreference);
}

/** 写入刷新间隔档位并通知同页面订阅者（跨标签页走原生 storage 事件）。 */
export function setCreditRefreshInterval(interval: CreditRefreshInterval): void {
  writePreference(CreditRefreshIntervalPreference, interval);
}

/** 订阅刷新间隔并返回 `[当前值, 写入函数]`（设置页的下拉用）。 */
export function useCreditRefreshIntervalState(): [
  CreditRefreshInterval,
  (interval: CreditRefreshInterval) => void,
] {
  return usePersistedPreferenceState(CreditRefreshIntervalPreference);
}

/** 订阅刷新间隔并只读当前值（账号页的自动刷新用）。 */
export function useCreditRefreshInterval(): CreditRefreshInterval {
  return usePersistedPreference(CreditRefreshIntervalPreference);
}

/**
 * 档位 → 毫秒。`"off"` 返回 0（**不是** 0 毫秒的定时器，调用方必须先判零）。
 *
 * 不传参时按偏好取值；`"off"` 的 0 是「关闭」的显式信号，别让它流进 `setInterval`。
 */
export function creditRefreshIntervalMs(
  interval: CreditRefreshInterval = getCreditRefreshInterval(),
): number {
  return interval === "off" ? 0 : interval * MINUTE_MS;
}

/**
 * 失败退避重试的检查间隔（Q17）。
 *
 * 必须小于退避序列的第一档（30s），否则「网络恢复后 1 分钟内自动恢复」做不到；
 * 检查本身只是比对 `nextRetryAt`，没到点的账号一个请求都不发，所以可以放心做密一点。
 */
export const CREDIT_RETRY_TICK_MS = 15 * 1000;

function currentAccountIds(): string[] {
  return useAccountsStore.getState().accounts.map((account) => account.id);
}

/**
 * 恢复可见 / 挂载时的刷新计划：从未拉取过则 ensureCredits（只补缺失），
 * 距上次刷新已满一个间隔才静默刷新，避免切回页面就重复请求。
 *
 * `intervalMs` 传 `Number.POSITIVE_INFINITY` 表示「不自动刷新（已关闭）」：
 * 此时只有 `lastRefreshAt === 0`（从来没拉过）才会 ensure 一次，界面上不再是空白，
 * 但不会再自动发第二次请求。
 */
export function resolveCreditRefreshAction(
  lastRefreshAt: number,
  now: number,
  intervalMs: number = CREDIT_REFRESH_INTERVAL_MS,
): "ensure" | "refresh" | "none" {
  if (lastRefreshAt === 0) return "ensure";
  return now - lastRefreshAt >= intervalMs ? "refresh" : "none";
}

function refreshOnShow(intervalMs: number) {
  const ids = currentAccountIds();
  if (ids.length === 0) return;
  const last = useAccountsStore.getState().lastCreditRefreshAt;
  const action = resolveCreditRefreshAction(last, Date.now(), intervalMs);
  if (action === "ensure") void useAccountsStore.getState().ensureCredits(ids);
  else if (action === "refresh") void useAccountsStore.getState().refreshCredits(ids, { silent: true });
}

/** 每个间隔的强制刷新：只要求有账号，不做「是否刚刷新过」的二次判断（与原实现一致）。 */
function refreshCreditsOnTick() {
  const ids = currentAccountIds();
  if (ids.length === 0) return;
  void useAccountsStore.getState().refreshCredits(ids, { silent: true });
}

/**
 * 退避重试的一次检查：只重试「已经到点」的失败账号（判定在 store 里，`nextRetryAt` 为准）。
 *
 * 不点亮加载态、不推进 `lastCreditRefreshAt`：这是后台自愈，不是用户眼里的「刷新」。
 */
function retryFailedCredits() {
  void useAccountsStore.getState().retryFailedCredits();
}

/** 定时器上的空动作：选「关闭」时保留可见性回调（首屏补拉），但不做周期刷新。 */
function noop() {}

/**
 * 账号页积分自动刷新：
 *
 * 1. 可见性、间隔与「恢复可见时按需补拉」全部复用 `useVisibleInterval` ——
 *    这里只声明两种动作的差异（进入可见按需 / 间隔强制）；
 * 2. 间隔来自持久化偏好（Q21：10 / 30 / 60 分钟 / 关闭）。选「关闭」时**只保留**
 *    首屏那一次 ensure（否则卡片上是空的），周期刷新与失败自愈都不再发请求；
 * 3. 失败退避重试走**另一条**短周期通道（Q17）：窗口隐藏时不跑，恢复可见时立刻补一次，
 *    于是「断网 → 恢复」不用等一个间隔，也不用用户手动点。选「关闭」时这条通道也停——
 *    「关闭」的语义是「不要自己发请求」，而不是「只关掉其中一路」。
 */
export function useCreditAutoRefresh() {
  const interval = useCreditRefreshInterval();
  const intervalMs = creditRefreshIntervalMs(interval);
  const disabled = intervalMs === 0;
  /**
   * 关闭时给 `resolveCreditRefreshAction` 一个无穷大的间隔：只有 `lastRefreshAt === 0`
   * 才会 ensure，之后一律 `none`。定时器仍按默认间隔挂着但只跑 `noop`，
   * 这样「窗口重新可见」时的首屏补拉逻辑（`onShow`）保持与开启态同一条路径。
   */
  const showIntervalMs = disabled ? Number.POSITIVE_INFINITY : intervalMs;
  useVisibleInterval(refreshCreditsOnTick, disabled ? CREDIT_REFRESH_INTERVAL_MS : intervalMs, true, {
    onShow: () => refreshOnShow(showIntervalMs),
    onTick: disabled ? noop : refreshCreditsOnTick,
  });
  useVisibleInterval(retryFailedCredits, CREDIT_RETRY_TICK_MS, !disabled, {
    onShow: retryFailedCredits,
    onTick: retryFailedCredits,
  });
}

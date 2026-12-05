import { displayName } from "@/lib/account-display";
import type { AccountMeta, KeepaliveNowSummary } from "@/lib/types";

/**
 * 账号页「续期」结果的**纯逻辑**：逐行文案、计数摘要与「确认后才发请求」的状态机。
 *
 * 为什么要有这一层：结果以前塞进 toast，长列表被 `max-h-48` 滚动区藏住、15 秒后自动
 * 消失，用户想核对「第 7 个账号为什么跳过」基本来不及（Q13 现场反馈）。现在结果改为
 * 页面内常驻面板，判定与文案全部搬到这里，组件只渲染，所以能在 node 环境的 Vitest 里
 * 直接单测（本仓库不引 jsdom）。
 *
 * 面板本身在 `./components/keepalive-now-panel.tsx`；本文件**不引 React、不引 toast** ——
 * 结果一旦回到 toast，「常驻可核对」这个修复就白做了。
 */

/** `Badge` 组件可用的变体（与 `src/components/ui/badge.tsx` 的 variant 同名）。 */
export type KeepaliveNowBadge = "success" | "secondary" | "warning" | "danger";

/** core 的跳过原因 → 给用户看的一句话（原因词表见 `refresh/keepalive.rs` 的 `Conclusion`）。 */
const SKIP_LABELS: Record<string, string> = {
  at_rest: "临时解密副本",
  envelope: "加密信封无法自动续期",
  official_client: "该账号由官方客户端接管，建议勿在此处续期",
  active_client: "账号正在官方客户端里使用，本轮不续期",
  live_unreadable: "暂时无法读取官方客户端凭据",
  lock_busy: "凭据锁忙",
  lock_unavailable: "无法取得保活锁",
  missing_refresh_token: "缺少刷新凭据",
  recent_cycle: "上一轮刚跑过",
  not_due: "未到续期时间",
  disabled: "自动续期已关闭",
};

/**
 * 原因 → 一行结论 + 徽标档位。
 *
 * 判定顺序有语义：
 * - `processed` 优先 —— `revoked` 之类的原因只出现在 `skipped` 行；
 * - `revoked` 用 `danger`（账号真的失效了，需要人去重新登录）；
 * - `temp_failed` / `persist_failed` 用 `warning`（凭据可能已经换了但没落库，必须人看）；
 * - 其余跳过用 `secondary`（预期内的不处理，不是错误）。
 */
function describeRow(reason: string | null, outcome: string | null): {
  detail: string;
  badge: KeepaliveNowBadge;
  badgeLabel: string;
} {
  if (outcome !== null) {
    return outcome === "adopted"
      ? {
          detail: "已采用官方客户端刚写入的凭据（未发请求）",
          badge: "success",
          badgeLabel: "已采用",
        }
      : { detail: "已续期", badge: "success", badgeLabel: "已续期" };
  }
  switch (reason) {
    case "revoked":
      return { detail: "需重新登录（续期被上游拒绝）", badge: "danger", badgeLabel: "需重登" };
    case "temp_failed":
      return {
        detail: "暂时未能续期，下轮自动重试",
        badge: "warning",
        badgeLabel: "稍后重试",
      };
    case "persist_failed":
      return {
        detail: "续期成功，但凭据未能写入账号库",
        badge: "warning",
        badgeLabel: "未落库",
      };
    default:
      return {
        detail: `跳过（${SKIP_LABELS[reason ?? ""] ?? "本次无法续期"}）`,
        badge: "secondary",
        badgeLabel: "跳过",
      };
  }
}

/** 面板里的一行结论（渲染数据，不含任何判定逻辑）。 */export interface KeepaliveNowRow {
  /** React key：账号结论里 `account` 是 1 起的序号，缺 `accountId` 时仍然唯一。 */
  key: string;
  /** 账号显示名（备注优先，与卡片同口径）；查不到时退回「账号序号 N」。 */
  label: string;
  /** 该账号这一轮的结论。 */
  detail: string;
  badge: KeepaliveNowBadge;
  /** 徽标上的短标签（比 `detail` 更短，窄屏下也不会被截断成省略号）。 */
  badgeLabel: string;
}

/** 一轮结果的渲染模型：标题 + 一行计数 + 逐账号明细。 */
export interface KeepaliveNowPanelModel {
  /** 面板标题（固定文案，不含档位；作用范围由 `scope` 单独交代）。 */
  title: string;
  /**
   * 本轮**实际作用范围**（Q19）。取值来自结果本身（`summary.variant`），不从界面的
   * 当前档位推断 —— 用户可能在请求期间切了档位，或者这一轮是别处（CLI / 旧页面）触发的。
   */
  scope: string;
  /** `true` = 只续了某个档位；`false` = 全量（含旧后端不回 `variant` 的情况）。 */
  scoped: boolean;
  /** 一行计数摘要：「成功 10 / 跳过 1 / 需重登 1」。 */
  summary: string;
  /** 有没有需要人注意的账号（跳过/失败/需重登）：面板用警示色。 */
  warning: boolean;
  counts: {
    successful: number;
    /** 跳过里已经扣掉「需重登」与「失败」，避免同一条账号被算两次。 */
    skipped: number;
    needsRelogin: number;
    failed: number;
  };
  rows: KeepaliveNowRow[];
}

/**
 * 一轮结果 → 面板模型。
 *
 * `accounts` 传**全量账号库**：`accountId` 要在这里查显示名，而明细里的账号可能不属于
 * 当前档位（Q19 之前的全量轮次就是这样）。查不到时退回「账号序号 N」，绝不出现空行 ——
 * 空白行等于静默忽略这个账号。
 */
export function keepaliveNowPanelModel(
  summary: KeepaliveNowSummary,
  accounts: AccountMeta[],
): KeepaliveNowPanelModel {
  const { successful, failed, needsRelogin } = summary;
  // `skippedTotal` 包含需重登与失败（core 把它们也算进跳过），展示时要扣掉，
  // 否则「跳过 2」会把一个需重登账号重复计数。
  const skipped = Math.max(0, summary.skippedTotal - needsRelogin - failed);
  const names = new Map(accounts.map((account) => [account.id, displayName(account)]));

  const rows: KeepaliveNowRow[] = summary.accounts.map((entry) => {
    const key = entry.accountId ?? `#${entry.account}`;
    const name = names.get(entry.accountId ?? "") ?? `账号序号 ${entry.account}`;
    const reason = entry.status === "skipped" ? entry.reason : null;
    const outcome = entry.status === "processed" ? entry.outcome : null;
    return { key, label: name, ...describeRow(reason, outcome) };
  });

  const parts = [`成功 ${successful}`, `跳过 ${skipped}`, `需重登 ${needsRelogin}`];
  if (failed > 0) parts.push(`失败 ${failed}`);

  const scopeVariant = summary.variant ?? null;
  const scoped = scopeVariant === "cn" || scopeVariant === "ai";

  return {
    title: "续期完成",
    scope: scoped
      ? `${scopeVariant === "ai" ? "国际版" : "国内版"}（只续该档位）`
      : "全部档位（账号库全量）",
    scoped,
    summary: parts.join(" / "),
    warning: skipped > 0 || failed > 0 || needsRelogin > 0,
    counts: { successful, skipped, needsRelogin, failed },
    rows,
  };
}

/** 面板状态：进行中 / 最近一次结果 / 最近一次失败原因。 */
export interface KeepaliveNowState {
  /** 正在跑：按钮禁用并显示进度态。 */
  running: boolean;
  /** 最近一次成功返回的结果；请求失败时**保留**上一次的值。 */
  result: KeepaliveNowSummary | null;
  /** 最近一次整体失败的原因（不是单账号失败）；成功或关闭面板后清空。 */
  error: string | null;
}

/** 面板初始状态（也用于「关闭结果面板」）。 */
export const EMPTY_KEEPALIVE_NOW_STATE: KeepaliveNowState = {
  running: false,
  result: null,
  error: null,
};

/** 真正发请求的函数（生产传 `api.runKeepaliveNow`，单测传桩）。 */
export type KeepaliveNowRunner = () => Promise<KeepaliveNowSummary>;

/** 一次尝试的入参：状态快照 + 是否已确认 + runner + 状态发布函数。 */
export interface KeepaliveNowAttempt {
  state: KeepaliveNowState;
  /** 用户在确认框里点了「开始」才是 `true`；取消 / 没点过一律 `false`。 */
  confirmed: boolean;
  runner: KeepaliveNowRunner;
  /** 状态发布（生产传 `setState`，单测收集调用序列）。 */
  publish: (next: KeepaliveNowState) => void;
}

/**
 * 确认框之后的**唯一**请求入口。
 *
 * - `confirmed === false` → 直接返回，**不调用 runner**，也不 `publish`：未确认不发请求；
 * - 已在进行中 → 直接返回，连点不会发第二个请求；
 * - runner 抛错 → 复位 `running`、写入 `error`，但**保留上一次的 `result`**：
 *   失败这一轮不清空用户已经看到的结论（否则一次网络抖动就把上一次的核对对象抹掉）。
 */
export async function runKeepaliveNowAttempt({
  state,
  confirmed,
  runner,
  publish,
}: KeepaliveNowAttempt): Promise<void> {
  if (!confirmed || state.running) return;
  publish({ ...state, running: true, error: null });
  try {
    const result = await runner();
    publish({ running: false, result, error: null });
  } catch (error) {
    publish({ running: false, result: state.result, error: asErrorText(error) });
  }
}

/**
 * 错误 → 一行可读文本。
 *
 * 与 `api.asError` 同口径，但不 import `@/lib/api`：本文件要能在单测里被直接引入，
 * 而 `@/lib/api` 会连带加载 Tauri 判断与整个 API 表（node 环境下不必要）。
 */
function asErrorText(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return JSON.stringify(error ?? "未知错误");
}

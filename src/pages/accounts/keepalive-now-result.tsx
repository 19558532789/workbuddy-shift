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

/**
 * 「续期」按钮点击后的置灰时长（Q7）。
 *
 * 为什么置灰：抢锁失败时后台轮次本来就在跑，用户再点一次只会得到同一句话；
 * 给 30 秒的静默期，既挡掉连点，也给用户读完「已运行 N 分钟」的时间。到期自动
 * 恢复（不需要刷新页面）。
 */
export const KEEPALIVE_CLICK_COOLDOWN_MS = 30_000;

/**
 * 「已运行」文案（Q7）：只报**已经过去**的时间。
 *
 * **不报剩余时间**：剩余时间要用账号数或上一轮 `elapsedMs` 估，在「账号集中到期 +
 * 单账号 30s 超时」的现场会被系统性低估，猜错的「还剩 2 分钟」比不写更糟。
 *
 * 不足一分钟写「不足 1 分钟」：把 20 秒说成「已运行 1 分钟」也是一种虚报。
 * 时长缺失 / 非法时返回 `null`，由调用方决定退化成哪句话。
 */
export function keepaliveRunningForText(runningForMs?: number | null): string | null {
  if (
    runningForMs === undefined ||
    runningForMs === null ||
    !Number.isFinite(runningForMs) ||
    runningForMs < 0
  ) {
    return null;
  }
  const minutes = Math.floor(runningForMs / 60_000);
  return minutes < 1 ? "已运行不足 1 分钟" : `已运行 ${minutes} 分钟`;
}

/**
 * 抢锁失败（`lock_busy`）的一句话结论（Q7）。
 *
 * 「后台轮次进行中」是**唯一**必须出现的说法：清单明确不得再出现「无法取得保活锁」——
 * 那是把内部实现（一把文件锁）当成了给用户的结论。
 */
export function keepaliveLockBusyText(runningForMs?: number | null): string {
  const running = keepaliveRunningForText(runningForMs);
  return running
    ? `后台轮次进行中，${running}`
    : "后台轮次进行中，请稍后再点一次";
}

/**
 * 置灰剩余秒数（Q7）：`0` = 不置灰。
 *
 * `nowMs` / `untilMs` 有一个非正数时返回 0 —— 组件挂载的第一帧还没有时钟值，
 * 不能因为「now = 0」就把 30 秒算成 30 年。
 */
export function keepaliveCooldownSeconds(untilMs: number, nowMs: number): number {
  if (!Number.isFinite(untilMs) || !Number.isFinite(nowMs) || untilMs <= 0 || nowMs <= 0) {
    return 0;
  }
  return Math.max(0, Math.ceil((untilMs - nowMs) / 1000));
}

/** core 的跳过原因 → 给用户看的一句话（原因词表见 `refresh/keepalive.rs` 的 `Conclusion`）。 */
const SKIP_LABELS: Record<string, string> = {
  at_rest: "临时解密副本",
  envelope: "加密信封无法自动续期",
  official_client: "该账号由官方客户端接管，建议勿在此处续期",
  active_client: "账号正在官方客户端里使用，本轮不续期",
  live_unreadable: "暂时无法读取官方客户端凭据",
  // Q7：`lock_busy` 有两种来源 —— 整轮抢不到轮次锁（走 `reason`，面板不逐账号列）
  // 与单个账号抢不到凭据锁。后者才是这一行；说「凭据锁忙」只是把内部名词丢给用户。
  lock_busy: "后台轮次正在处理该账号",
  // Q7：真实错误（锁文件建不出来）。保留这一档，但给出可排障的方向。
  lock_unavailable: "保活锁文件不可用（检查数据目录是否可写）",
  missing_refresh_token: "缺少刷新凭据",
  recent_cycle: "上一轮刚跑过",
  not_due: "未到续期时间",
  disabled: "自动续期已关闭",
  // Q5：保活**独立**排除名单（`keepalive_excluded_account_ids`）命中的账号。
  // 必须点名「名单」，因为同一批账号在别的入口（账号卡片上的单账号续期）照旧能续 ——
  // 只说「已跳过」会让用户以为这个账号再也不会被保活，从而怀疑是不是掉登录了。
  excluded: "已在保活名单里被排除",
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
    // 两种「没有发请求、只是接上客户端那一代」的结论：`adopted`（既有路径）与
    // `live_adopted`（每轮保活前的零请求 live 对账）。都不得显示成「已续期」，
    // 否则用户会以为本工具又轮换了一次令牌。
    return outcome === "adopted" || outcome === "live_adopted"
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
  /**
   * `true` = 这一轮**根本没开始**（后台轮次持锁 / 锁文件不可用，Q7）。
   *
   * 与「跑完了但有账号被跳过」是两件事：这里没有明细行，面板只报一句结论 + 下一步。
   */
  blocked: boolean;
  /** `blocked` 时的下一步说明（等待 / 排障），否则 `null`。 */
  hint: string | null;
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
  const scopeVariant = summary.variant ?? null;
  const scoped = scopeVariant === "cn" || scopeVariant === "ai";
  const scope = scoped
    ? `${scopeVariant === "ai" ? "国际版" : "国内版"}（只续该档位）`
    : "全部档位（账号库全量）";

  // Q7：整轮没开始。**不逐账号列**「跳过（后台轮次正在处理）」一样的十几行 ——
  // 那不是十几条结论，而是一个原因；列出来只会让用户以为「每个账号都出了问题」。
  if (summary.reason === "lock_busy" || summary.reason === "lock_unavailable") {
    const busy = summary.reason === "lock_busy";
    return {
      title: "续期未开始",
      scope,
      scoped,
      summary: busy
        ? keepaliveLockBusyText(summary.runningForMs)
        : "保活锁文件不可用（本轮没有开始，也没有改写任何凭据）",
      // 不是错误也不是失败：`warning` 保持 false，面板用中性色，避免把「等一会儿」渲染成故障。
      warning: false,
      blocked: true,
      hint: busy
        ? "后台这一轮会把这批账号续完，稍后点刷新看新的到期时间；也可以等 30 秒后再点一次「续期」。"
        : `请检查数据目录是否可写（${summary.lockError ?? "锁文件创建失败"}），处理好后重新点「续期」。`,
      counts: { successful: 0, skipped: 0, needsRelogin: 0, failed: 0 },
      rows: [],
    };
  }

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

  return {
    title: "续期完成",
    scope,
    scoped,
    summary: parts.join(" / "),
    warning: skipped > 0 || failed > 0 || needsRelogin > 0,
    blocked: false,
    hint: null,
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

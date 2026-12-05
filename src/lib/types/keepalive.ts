import type { WbVariant } from "./account";

export type KeepaliveAccountConclusion = {
  account: number;
  accountId: string | null;
} & (
  | { status: "processed"; outcome: "refreshed" | "adopted" }
  | { status: "skipped"; reason: string }
);

export interface KeepaliveNowSummary {
  /**
   * 本轮作用范围（Q19）。
   *
   * - `null` / 缺省 = 全量账号库（旧后端与后台轮次都是这个口径，客户端按全量展示）；
   * - `cn` / `ai` = 只续了该档位。
   *
   * **可选**：0.8.2 及更早的后端不回这个字段，缺省必须按「全量」处理 —— 否则面板会把
   * 一次全量续期标注成某个档位，用户会以为另一档位没续。
   */
  variant?: WbVariant | null;
  /**
   * `false` = 这一轮**根本没有开始**（Q7，与 `reason` 同时下发，方便「先看 ok 再看原因」）。
   *
   * 成功的一轮**不带**这个字段：成功路径的形状是 0.8.x 以来的契约，缺省即「跑过了」。
   */
  ok?: boolean;
  /**
   * 本轮**根本没有开始**的结构化原因（Q7）。成功的一轮、以及 0.8.x 及更早的后端都不带
   * 这个字段 —— 缺省必须按「跑过了」处理。
   *
   * - `lock_busy`：后台轮次正在跑（另一个入口持着 `keepalive.lock`）。此时
   *   `runningSinceMs` / `runningForMs` 给出那一轮的开始时刻与已运行毫秒数；
   * - `lock_unavailable`：锁文件本身不可用（建目录 / 打开文件失败）—— 真实错误，
   *   `lockError` 带底层原因，用于给用户可排障的说明。
   */
  reason?: "lock_busy" | "lock_unavailable";
  /**
   * 后台轮次的开始时刻（毫秒时间戳，仅 `lock_busy` 且拿得到时下发）。
   *
   * 拿不到就省略：**宁可只说「进行中」，也不给一个假数字**。
   */
  runningSinceMs?: number;
  /**
   * 后台轮次已经跑了多久（毫秒，仅 `lock_busy` 且拿得到时下发）。
   *
   * 后端**不估算剩余时间**（账号数与上一轮耗时都不足以推断），前端也不得自己算。
   */
  runningForMs?: number;
  /** `lock_unavailable` 的底层原因（如「拒绝访问 (os error 5)」），只用于排障文案。 */
  lockError?: string;
  checked: number;
  successful: number;
  needsRelogin: number;
  failed: number;
  skippedTotal: number;
  skipped: Record<string, number>;
  elapsedMs: number;
  accounts: KeepaliveAccountConclusion[];
}

/**
 * 一轮后台保活的可观察结果（Q15）。
 *
 * 字段由两个宿主**同源**回传（桌面 `get_keepalive_state` / 网页 `GET /api/keepalive/state`），
 * 形状由 core 的 `KeepaliveCycleSnapshot` 唯一决定。
 */
export interface KeepaliveCycleSnapshot {
  /** 本轮开始的时刻（epoch 毫秒）。 */
  startedAt: number;
  /** 本轮结束的时刻（epoch 毫秒）；`<= 0` = 没有完成时间，不得据此算「多久没跑」。 */
  finishedAt: number;
  /** 本轮实际续期成功的账号数。 */
  processed: number;
  /** 本轮耗时（毫秒）。 */
  elapsedMs: number;
  /**
   * 距「现在」多久（毫秒），**由后端算好**：饱和减 + 未来时间 clamp 到 0。
   *
   * 前端不接受浏览器时钟：网页版可能开在另一台机器上，两边差几分钟就会算出
   * 「已 X 小时未运行」这种假警告。这里只会是 `>= 0` 的有限整数。
   */
  ageMs: number;
}

/**
 * 后台保活状态（只读，Q15）。
 *
 * **只读是契约**：接口不触发轮次、不发网络请求、不写状态文件，设置页可以安全地 60 秒轮询。
 */
export interface KeepaliveStateSnapshot {
  /** 上一轮记录；`null` = 暂无轮次记录（老版本 / 从未跑过 / 状态文件被删），不是错误。 */
  lastCycle: KeepaliveCycleSnapshot | null;
  /** 待重试账号数（上一轮失败、等下一轮再试的条目数）。 */
  retries: number;
  /**
   * 上一轮是否由**本进程**写入。
   *
   * `false` 且 `lastCycle` 很新 = 由另一进程运行（WebUI / Docker 在跑、桌面端没开），
   * **不是**「没在保活」—— 文案必须说清「由另一进程运行」。
   */
  runningInThisProcess: boolean;
  /** 扫描间隔（毫秒）。健康阈值 = 2 × 本值；前端不写死 15 分钟。 */
  scanIntervalMs: number;
}

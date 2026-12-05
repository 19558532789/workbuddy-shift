/**
 * 积分查询失败的分级、中文文案与自动重试节奏（Q17）。
 *
 * # 为什么单开一个模块
 *
 * 这一层是**纯函数**：输入是「后端 / IPC 抛出来的任意值」或一条原始错误串，
 * 输出是「属于哪一档、该说哪句人话、值不值得自动重试」。原来失败串直接上屏
 * （`error sending request for url (https://www.codebuddy.cn/...)`，先英文、后被 `truncate`
 * 截断），用户无法判断「要不要动手」。分级与文案的唯一来源放在这里，卡片与页头共用，
 * 避免两处各写一套词。
 *
 * # 与 `./failure` 的关系
 *
 * 后端早就会在失败对象里带 `failureKind` / `httpStatus`（见 `./failure` 的文件头），
 * 本模块**只消费、不产生**结构化字段：有结构化信息就先按状态码判档，再退回文本特征。
 * 原始串不丢，作为 `detail` 只进 `title` / 诊断，不再直接上屏。
 *
 * # 口径（清单 Q17 已拍板）
 *
 * | 档位 | 触发 | 文案 | 自动重试 |
 * | --- | --- | --- | --- |
 * | `network` | 连接失败 / 超时 / DNS / TLS / 本机服务不可达 | 网络连接失败，正在自动重试 | 是 |
 * | `rate_limited` | 429 | 请求过于频繁，稍后重试 | 是 |
 * | `server` | 5xx、代理/网关返回网页 | 服务暂时不可用，稍后重试 | 是 |
 * | `unauthorized` | 401 / 403 / `login_expired` | 登录状态异常，需要重新登录 | **否** |
 * | `unknown` | 其余 | 暂时无法获取积分 | 是 |
 *
 * `unauthorized` 不自动重试：凭据已经不可用，重试只会一直失败并制造「正在重试」的假象；
 * 用户需要的是「去重新登录」这个动作。
 */

import { asFailure, structuredFailureOf } from "./failure";

/** 积分失败档位。只增不减；新增档位要同步文案表与卡片配色。 */
export type CreditFailureKind = "network" | "rate_limited" | "unauthorized" | "server" | "unknown";

/** 一次失败的分级结果（纯数据，不带时间戳 / 次数，那些由 store 负责）。 */
export interface CreditFailureInfo {
  kind: CreditFailureKind;
  /** 归类后的中文文案，可直接上屏（不含 URL、不含英文技术串）。 */
  message: string;
  /** 原始错误串，只进 `title` 与诊断详情。 */
  detail: string;
  /** 是否值得自动重试。凭据失效为 `false`。 */
  retryable: boolean;
}

/** 档位 → 上屏文案（唯一来源）。 */
const MESSAGE_BY_KIND: Readonly<Record<CreditFailureKind, string>> = {
  network: "网络连接失败，正在自动重试",
  rate_limited: "请求过于频繁，稍后重试",
  unauthorized: "登录状态异常，需要重新登录",
  server: "服务暂时不可用，稍后重试",
  unknown: "暂时无法获取积分",
};

/**
 * 文本特征：按「越确定越靠前」的顺序匹配。
 *
 * 顺序有意义——`请求失败 (503)` 同时含「请求失败」与「503」，状态码优先；
 * 而 `error sending request for url (https://…/v1/usage)` 只命中网络特征。
 */
const UNAUTHORIZED_PATTERNS: readonly string[] = [
  "401",
  "403",
  "unauthorized",
  "forbidden",
  "invalid_grant",
  "登录已失效",
  "登录状态异常",
  "需要重新登录",
  "需重新登录",
  "token 已失效",
  "凭据失效",
];

const RATE_LIMIT_PATTERNS: readonly string[] = [
  "429",
  "rate limit",
  "rate_limit",
  "too many requests",
  "请求过于频繁",
  "限流",
];

const SERVER_PATTERNS: readonly string[] = [
  "500",
  "501",
  "502",
  "503",
  "504",
  "internal server error",
  "bad gateway",
  "service unavailable",
  "gateway timeout",
  "服务暂时不可用",
  "服务端异常",
];

const NETWORK_PATTERNS: readonly string[] = [
  "error sending request",
  "failed to fetch",
  "networkerror",
  "network error",
  "network request failed",
  "load failed",
  "timeout",
  "timed out",
  "etimedout",
  "tcp connect",
  "connect error",
  "connection refused",
  "connection reset",
  "connection closed",
  "econnreset",
  "econnrefused",
  "dns",
  "tls",
  "certificate",
  "socket",
  "无法连接",
  "连接失败",
  "网络连接",
  "网络不稳",
  "超时",
];

/** 带模式串命中判定：统一小写比较，`null` 视为未命中。 */
function hit(text: string, patterns: readonly string[]): boolean {
  return patterns.some((pattern) => text.includes(pattern));
}

/**
 * 从文本里抽 HTTP 状态码。
 *
 * 只接受 4xx / 5xx：URL 里的端口、日期、积分数字都不该被当成状态码，
 * 因此要求状态码跟前缀词（`http` / `status` / `请求失败` / 括号）相邻。
 */
function statusFromText(text: string): number | null {
  const anchored = /(?:\bhttp\b|\bstatus\b|\bcode\b|请求失败|状态码)[^0-9]{0,8}([45][0-9]{2})\b/i.exec(text);
  if (anchored) return Number(anchored[1]);
  const bracketed = /\(([45][0-9]{2})\)/.exec(text);
  return bracketed ? Number(bracketed[1]) : null;
}

/** `failureKind` → 档位。`gateway_html` 归到 `server`：代理/网关那侧不可用，重试有意义。 */
function kindFromFailureKind(failureKind: string | null): CreditFailureKind | null {
  if (failureKind === "login_expired") return "unauthorized";
  if (failureKind === "gateway_html") return "server";
  return null;
}

/** HTTP 状态码 → 档位。 */
function kindFromStatus(status: number | null): CreditFailureKind | null {
  if (status === null) return null;
  if (status === 401 || status === 403) return "unauthorized";
  if (status === 429) return "rate_limited";
  if (status >= 500 && status <= 599) return "server";
  return null;
}

/**
 * 把任意失败输入归一成一档。
 *
 * 入参既可以是抛出来的任意值（`ApiFailure` / `Error` / 字符串 / 未知对象），
 * 也可以是 `CreditExpiry.error` 里那条原始串（桌面端 `Err(String)` 压平后的结果）。
 */
export function classifyCreditFailure(cause: unknown): CreditFailureInfo {
  const failure = structuredFailureOf(cause);
  const detail = failure?.message ?? asFailure(cause).message;
  const lower = detail.toLowerCase();

  const byKind = kindFromFailureKind(failure?.failureKind ?? null);
  const byStatus =
    kindFromStatus(failure?.httpStatus ?? null) ??
    // 业务码只有在真的是 HTTP 状态段时才当状态码用（`12153` 这类业务码不参与）。
    kindFromStatus(
      failure?.code !== null && failure?.code !== undefined && failure.code >= 400 && failure.code <= 599
        ? failure.code
        : null,
    ) ??
    kindFromStatus(statusFromText(detail));

  const kind: CreditFailureKind =
    byKind ??
    byStatus ??
    (hit(lower, UNAUTHORIZED_PATTERNS)
      ? "unauthorized"
      : hit(lower, RATE_LIMIT_PATTERNS)
        ? "rate_limited"
        : hit(lower, SERVER_PATTERNS)
          ? "server"
          : hit(lower, NETWORK_PATTERNS)
            ? "network"
            : "unknown");

  return {
    kind,
    message: MESSAGE_BY_KIND[kind],
    detail,
    retryable: kind !== "unauthorized",
  };
}

/**
 * 退避序列（清单 Q17 已拍板：30s 起，1m → 2m → 5m → 30m 封顶）。
 *
 * 末档是**持续**间隔而不是「再失败就放弃」：一次网络抖动可能持续几分钟，
 * 放弃重试会把用户丢回「只能手动点」的旧体验。
 */
export const CREDIT_RETRY_DELAYS_MS: readonly number[] = [30_000, 60_000, 120_000, 300_000, 1_800_000];

/** 封顶间隔（= 序列末档），单账号最长等这么久。 */
export const CREDIT_RETRY_MAX_DELAY_MS = CREDIT_RETRY_DELAYS_MS[CREDIT_RETRY_DELAYS_MS.length - 1];

/**
 * 第 `attempts` 次连续失败之后要等多久（`attempts` 从 1 开始）。
 *
 * 越界输入（0 / 负数 / 非有限数）按第一次处理，超过序列长度按封顶值，
 * 保证调用方不需要自己夹取。
 */
export function creditRetryDelayMs(attempts: number): number {
  if (!Number.isFinite(attempts) || attempts < 1) return CREDIT_RETRY_DELAYS_MS[0];
  const index = Math.min(Math.floor(attempts) - 1, CREDIT_RETRY_DELAYS_MS.length - 1);
  return CREDIT_RETRY_DELAYS_MS[index];
}

/** 抖动幅度占基准间隔的比例（上限）。多账号同时失败时用它错峰，避免恢复瞬间集中打接口。 */
export const CREDIT_RETRY_JITTER_RATIO = 0.15;

/**
 * 确定性抖动：同一账号同一次失败永远得到同一个偏移量。
 *
 * 用账号 id 做种子而不是 `Math.random()`：既能让不同账号错开，
 * 又不会让同一份状态在每次渲染 / 每次重算时给出不同结果（那是不可测的）。
 */
export function creditRetryJitterMs(seed: string, attempts: number): number {
  let hash = 0;
  for (let index = 0; index < seed.length; index += 1) {
    hash = (hash * 31 + seed.charCodeAt(index)) % 1_000_003;
  }
  const bucket = (hash + Math.max(1, Math.floor(attempts)) * 7_919) % 1_000;
  return Math.round(creditRetryDelayMs(attempts) * CREDIT_RETRY_JITTER_RATIO * (bucket / 1_000));
}

/** 下一次自动重试的最早时刻：`now + 退避间隔 + 抖动`。 */
export function creditRetryAt(now: number, attempts: number, seed: string): number {
  return now + creditRetryDelayMs(attempts) + creditRetryJitterMs(seed, attempts);
}

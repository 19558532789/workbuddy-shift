/**
 * 总览页的状态判定：徽标 / 严重度 / 建议行（R14 T02/T04/T05）。
 *
 * # 为什么要单开一个模块
 *
 * 规格里有 30 种状态（A 到期与续期、B 凭据形态、C 官方客户端、D 积分、E 保活策略、
 * F 身份与边界），同一账号可能同时命中多条。判定 + 优先级 + 文案都在这里，组件只负责摆放：
 * 这样 30 种状态可以逐条用固定输入断言，而不必为了验一句文案去渲染整页。
 *
 * # 优先级（规格 §5，不得调换）
 *
 * `已确认吊销 > 未确认需重登 > 凭据缺失/本机无法解密 > 已过期 > 7 天内到期 >
 *  官方客户端在用 > 保活关闭/排除 > 积分异常 > 正常`
 *
 * 徽标取最高优先级当主徽标，其余降为次级；最多展示 2 个，多出来的进「+N」（`overview-badges`）。
 * 「积分异常」刻意**不占徽标**：它的完整措辞（网络 / 401 / 5xx / 从未成功）是一整句，
 * 挤进徽标会只剩「登录状态异常，需要…」这种被截断的半句话，看起来像一行里多出第三个徽标，
 * 用户仍然不知道该做什么。所以积分失败只出现在两个地方：行内积分位的短标签
 * （`积分异常` / `积分 401`，见 `overview-fields.creditShortLabel`）与建议行的完整句
 * （`creditMessage`）——「在哪坏」在格子里，「为什么 / 怎么办」在建议行。
 *
 * # 与其它模块的口径关系
 *
 * - 到期强度、相对时间复用 `account-info/renewal-status`（与账号卡片同源）；
 * - 积分失败分级复用 `lib/api/credit-failure`（store 已归过一次档，这里只读结论）；
 * - 信封解密的两个开关来自 `CredentialConfig`（`decryptReadOnly` / `platformProbe`）。
 *
 * # 数据缺口（明确标注，不伪造）
 *
 * `refresh-audit.jsonl` 只记 7 个 outcome，没有 `active_client` / `at_rest` /
 * `skipped_live_unreadable`。这三个状态因此读 `AccountMeta.refreshOutcome`（Q8 词表，
 * 只有“立即续期”的响应会带它）；列表接口不带该字段时这些状态自然不出现，而不是靠猜。
 * 「官方客户端在用」另有一条**确实存在**的判据：`AppStatus.current` 命中 —— 官方客户端
 * 正登着这个账号，后台轮次就会按 Q23 跳过它，两者是同一个事实。
 */

import type { CreditFailureKind } from "@/lib/api/credit-failure";

/** 徽标语气（决定底色与文字色；`neutral` 是灰蓝纯提示）。 */
export type OverviewBadgeTone = "danger" | "warning" | "info" | "neutral";

export interface OverviewBadge {
  /** 稳定键（列表 key；同一行不会重复）。 */
  key: string;
  /** 上屏文案（逐字取自规格 §4）。 */
  text: string;
  tone: OverviewBadgeTone;
  /** 悬停补充说明；`null` = 不需要。 */
  title: string | null;
}

/** 行严重度：`normal` 之外一律进「需要处理」组。 */
export type OverviewSeverity =
  | "revoked"
  | "relogin"
  | "credential"
  | "expired"
  | "expiring"
  | "official"
  | "keepalive"
  | "credit"
  | "normal";

/** 严重度序号（越大越严重）：「需处理优先」排序与「是否需要处理」共用一份。 */
export const SEVERITY_RANK: Readonly<Record<OverviewSeverity, number>> = {
  revoked: 8,
  relogin: 7,
  credential: 6,
  expired: 5,
  expiring: 4,
  official: 3,
  keepalive: 2,
  credit: 1,
  normal: 0,
};

/** 建议行的语气：与徽标同色系，但「正反馈」用 info，不抢红色。 */
export type SuggestionTone = "danger" | "warning" | "info" | "muted";

/** 建议行里的可点动作（只跳转，不在本页写任何东西）。 */
export interface SuggestionAction {
  href: string;
  label: string;
}

export interface OverviewSuggestion {
  text: string;
  tone: SuggestionTone;
  action: SuggestionAction | null;
}

/**
 * 判定一行所需的**全部事实**（由 `overview-model` 从 store / 接口快照里归一好）。
 *
 * 这里刻意收窄成布尔与短串：单测不必造完整的 `AccountMeta`，也就不会因为后端加字段而
 * 大面积改用例。
 */
export interface StatusFacts {
  /** 后端标记需要重新登录。 */
  needsRelogin: boolean;
  /** 后端确认是吊销（12153 / invalid_grant 前缀）；`false` = 未确认。 */
  needsReloginConfirmed: boolean;
  /** 凭据形态；`undefined` = 旧后端未下发（按「形态未知」处理，不报错）。 */
  credentialKind: "plain" | "envelope" | "missing" | undefined;
  /** 信封 + 只读解密开（`null` = 配置未读到，按后端默认「开启」处理）。 */
  envelopeReadable: boolean | null;
  /** 信封 + 本机平台探测失败（换机器才有用，别引导去开开关）。 */
  envelopeProbeFailed: boolean;
  /** 本次刷新因「临时解密副本」被跳过（`refreshOutcome === "skipped_at_rest"`）。 */
  atRest: boolean;
  /** 官方客户端凭据读不到（`refreshOutcome === "skipped_live_unreadable"`）。 */
  liveUnreadable: boolean;
  /**
   * 官方客户端正在替它续（`refreshOutcome === "active_client"`，规格 #12）。
   *
   * 与 `officialInUse`（规格 #13）是两个事实：#12 回答「这一轮为什么没发请求」，
   * #13 回答「官方客户端现在登着谁」。凭据复用同一个结论，但必须分开判定——
   * 只靠 `AppStatus.current` 无法发现「另一个档位 / 另一个客户端」正在续的账号。
   */
  activeClient: boolean;
  /** 官方客户端当前登着它（`AppStatus.current` 命中且档位一致，规格 #13）。 */
  officialInUse: boolean;
  /** 登录凭据已过期（`expiresAt <= now`）。 */
  expired: boolean;
  /** 「还剩 3 小时」/「已过期 2 天」；`null` = 到期时间未知。 */
  expiryRemainingText: string | null;
  /** `0 < 剩余 < keepalive_days`（保活关闭时恒为 `false`）。 */
  expiringSoon: boolean;
  /** 设置里的 `keepalive_days`；`null` = 配置未读到。 */
  keepaliveDays: number | null;
  /** 命中保活排除名单；`null` = 配置未读到。 */
  excluded: boolean | null;
  /** 「仅在临期时续期」；`null` = 配置未读到。 */
  onlyWhenDue: boolean | null;
  /** 积分失败档位；`null` = 当前没有失败记录。 */
  creditKind: CreditFailureKind | null;
  /** 连续失败次数（写进建议行，让用户知道系统在动）。 */
  creditAttempts: number;
  /**
   * 积分失败的完整中文结论（「登录状态异常，需要重新登录」这一整句）。
   *
   * 行内积分位只写短标签（`积分异常` / `积分 401`），完整句必须在这里出现在**建议行**上 ——
   * 否则用户只能靠悬停才知道到底哪坏了，触屏与键盘用户根本拿不到。
   */
  creditMessage: string | null;
  /** 「12/05 21:41 再试」/「不再自动重试」；无失败时 `null`。 */
  creditRetryText: string | null;
  /** 从未成功查到过积分（且没有失败记录、不在查询中）。 */
  creditNever: boolean;
}

/** 一行的状态结论。 */
export interface RowStatus {
  severity: OverviewSeverity;
  /** 已按优先级排序的全部徽标（组件截前 2 个，「+N」展开全部）。 */
  badges: OverviewBadge[];
  /** 建议行；`null` = 正常组不占这一行 / 该状态刻意不给建议。 */
  suggestion: OverviewSuggestion | null;
  /** 是否需要处理（进「需要处理」组、被「只看要处理的」筛选命中）。 */
  needsAction: boolean;
}

/** 优先级常量：数值越小越优先（与规格 §5 的 ①–⑧ 一一对应）。 */
const PRIORITY = {
  revoked: 1,
  relogin: 2,
  credential: 3,
  expired: 4,
  expiring: 5,
  official: 6,
  keepalive: 7,
  credit: 8,
} as const;

interface Candidate {
  priority: number;
  badge: OverviewBadge;
}

/** 徽标候选（顺序即同优先级内的展示顺序）。 */
function badgeCandidates(facts: StatusFacts): Candidate[] {
  const candidates: Candidate[] = [];
  const add = (priority: number, badge: OverviewBadge) => candidates.push({ priority, badge });

  // #4 / #5 需重新登录（已确认吊销优先，且**不**把未确认写成已确认）
  if (facts.needsRelogin) {
    if (facts.needsReloginConfirmed) {
      add(PRIORITY.revoked, { key: "relogin", text: "需重新登录", tone: "danger", title: "上游已确认吊销" });
      add(PRIORITY.revoked, { key: "revoked", text: "已确认吊销", tone: "danger", title: "自动重试已停" });
    } else {
      add(PRIORITY.relogin, {
        key: "relogin",
        text: "需重新登录",
        tone: "neutral",
        title: "尚未确认吊销：先手动续一次，仍返回 12153 再重登",
      });
    }
  }

  // B / #6 凭据形态：缺失、本机无法解密、只读解密关、按需解密、临时副本
  if (facts.credentialKind === "missing") {
    add(PRIORITY.credential, {
      key: "credential-missing",
      text: "缺少刷新凭据",
      tone: "danger",
      title: "账号库里没有可用的刷新凭据，自动续期做不到",
    });
  } else if (facts.credentialKind === "envelope") {
    if (facts.envelopeProbeFailed) {
      add(PRIORITY.credential, {
        key: "credential-probe-failed",
        text: "本机无法解密",
        tone: "warning",
        title: "本机客户端解析不可用：换一台能解密的机器，或重新登录",
      });
    } else if (facts.envelopeReadable === false) {
      add(PRIORITY.credential, {
        key: "credential-encrypted",
        text: "凭据已加密",
        tone: "neutral",
        title: "没开只读解密：积分显示「—」不是查不到",
      });
    } else {
      add(PRIORITY.credential, {
        key: "credential-on-demand",
        text: "按需解密",
        tone: "info",
        title: "积分可查；签到 / 旅行需要另开「写解密」",
      });
    }
  }
  if (facts.atRest) {
    add(PRIORITY.credential, {
      key: "credential-at-rest",
      text: "临时解密副本",
      tone: "neutral",
      title: "后台会跳过它：等它变完整，或重新登录",
    });
  }

  // A / #3 已过期
  if (facts.expired) {
    add(PRIORITY.expired, {
      key: "expired",
      text: facts.expiryRemainingText ?? "已过期",
      tone: "danger",
      title: "登录凭据已过期",
    });
  } else if (facts.expiringSoon) {
    // A / #2 临期（只在保活开启时出现：关了保活还催就是自相矛盾）
    add(PRIORITY.expiring, {
      key: "expiring",
      text: `${facts.expiryRemainingText ?? "即将到期"}到期`,
      tone: "warning",
      title: "后台会自动续；想立刻续到账号卡片点「立即续期」",
    });
  }

  // C / #12 / #13 / #14 官方客户端
  // #12：这一轮没发请求，是官方客户端自己在续 → 「官方客户端在用 + 自动续期暂停」
  if (facts.activeClient) {
    add(PRIORITY.official, {
      key: "official-active-client",
      text: "官方客户端在用",
      tone: "info",
      title: "官方会自己续；此时手动续会互相作废",
    });
    add(PRIORITY.official, {
      key: "official-active-paused",
      text: "自动续期暂停",
      tone: "neutral",
      title: "Q23：同一账号两处同时续期会互相作废",
    });
  }
  // #13：官方客户端现在登着的就是它（`AppStatus.current`）；保活开着时上面那条已经说了
  // 「官方客户端在用」，这里只补「当前在用」这一句短标签（保活关闭时它是唯一的官方提示）。
  if (facts.officialInUse) {
    if (facts.keepaliveDays !== null && facts.keepaliveDays > 0 && !facts.activeClient) {
      add(PRIORITY.official, {
        key: "official-in-use",
        text: "官方客户端在用",
        tone: "info",
        title: "官方会自己续；此时手动续会互相作废",
      });
      add(PRIORITY.official, {
        key: "official-paused",
        text: "自动续期暂停",
        tone: "neutral",
        title: "Q23：同一账号两处同时续期会互相作废",
      });
    } else {
      add(PRIORITY.official, { key: "official-current", text: "当前在用", tone: "info", title: null });
    }
  }
  if (facts.liveUnreadable) {
    add(PRIORITY.official, {
      key: "live-unreadable",
      text: "读不到官方凭据",
      tone: "neutral",
      title: "暂时读不到官方客户端的凭据，稍后自动再试",
    });
  }

  // E / #21 / #22 / #23 保活策略
  if (facts.keepaliveDays !== null && facts.keepaliveDays <= 0) {
    add(PRIORITY.keepalive, {
      key: "keepalive-off",
      text: "自动续期已关闭",
      tone: "neutral",
      title: "到期不会自动续；手动「续期」仍可用",
    });
  } else if (facts.excluded === true) {
    add(PRIORITY.keepalive, {
      key: "keepalive-excluded",
      text: "已排除（不参与后台续期）",
      tone: "neutral",
      title: "单账号「立即续期」仍可用",
    });
  } else if (facts.onlyWhenDue === true) {
    add(PRIORITY.keepalive, {
      key: "keepalive-only-due",
      text: "到期才续",
      tone: "neutral",
      title: "仅在剩余有效期不足保活阈值时才续",
    });
  }

  return candidates;
}

/** 严重度：按**事实**判定（不依赖徽标是否存在，积分异常本来就不占徽标）。 */
export function severityOf(facts: StatusFacts): OverviewSeverity {
  if (facts.needsRelogin) return facts.needsReloginConfirmed ? "revoked" : "relogin";
  if (facts.credentialKind === "missing") return "credential";
  // 信封凭据的四种形态（按需解密 / 凭据已加密 / 本机无法解密 / 临时副本）都进「需要处理」：
  // 规格 §4 B 给这四种都写了建议行，而建议行只在「需要处理」组出现。
  if (facts.credentialKind === "envelope") return "credential";
  if (facts.atRest) return "credential";
  if (facts.expired) return "expired";
  if (facts.expiringSoon) return "expiring";
  if (facts.officialInUse || facts.liveUnreadable || facts.activeClient) return "official";
  if (facts.keepaliveDays !== null && facts.keepaliveDays <= 0) return "keepalive";
  if (facts.excluded === true) return "keepalive";
  if (facts.onlyWhenDue === true) return "keepalive";
  if (facts.creditKind !== null || facts.creditNever) return "credit";
  return "normal";
}

/** 建议行：一句说清「下一步做什么」；正常组与「临期」刻意不给建议（见规格 §4）。 */
function suggestionOf(severity: OverviewSeverity, facts: StatusFacts): OverviewSuggestion | null {
  const retry = facts.creditRetryText;
  switch (severity) {
    case "revoked":
      // 规格 §4 #4 的短句（「自动重试已停」）+ §2 的完整句：先给事实，再给动作。
      // 两处都要在，因为「自动重试已停」是这件事的根因，「请在账号卡片里点重新登录」是动作。
      return {
        text: "自动重试已停：已被上游吊销、自动续期已停止。请在账号卡片里点「重新登录」恢复。",
        tone: "danger",
        action: null,
      };
    case "relogin":
      return { text: "先手动续一次；仍返回 12153 再重新登录。", tone: "warning", action: null };
    case "credential": {
      if (facts.credentialKind === "missing") {
        return { text: "自动续期做不到：只能重新登录。", tone: "danger", action: null };
      }
      if (facts.atRest) {
        return { text: "后台会跳过它，等它变完整或重新登录。", tone: "muted", action: null };
      }
      if (facts.envelopeProbeFailed) {
        return { text: "本机无法解密：在本机客户端查看，或重新登录。", tone: "warning", action: null };
      }
      if (facts.envelopeReadable === false) {
        return {
          text: "积分显示「—」不是查不到，是没开解密。到「设置 → 凭据解密」开启只读解密后可查；签到 / 旅行还需要另开「写解密」。",
          tone: "info",
          action: { href: "/settings#settings-credential", label: "去设置" },
        };
      }
      return {
        text: "积分可查；签到 / 旅行需要另开「写解密」。",
        tone: "info",
        action: { href: "/settings#settings-credential", label: "去设置" },
      };
    }
    case "expired":
      return { text: "先在官方客户端确认还能用，再点「重新登录」。", tone: "danger", action: null };
    case "expiring":
      // 规格 #2：不显示建议行 —— 续期是后台自动做的，催用户反而会诱导他手动续。
      return null;
    case "official": {
      if (facts.liveUnreadable) {
        return { text: "稍后自动再试，不用管。", tone: "muted", action: null };
      }
      return { text: "官方会自己续；别在这时手动续（会互相作废）。", tone: "info", action: null };
    }
    case "keepalive": {
      if (facts.keepaliveDays !== null && facts.keepaliveDays <= 0) {
        return {
          text: "到期不会自动续，去设置开启后台保活。",
          tone: "muted",
          action: { href: "/settings#settings-keepalive", label: "去设置" },
        };
      }
      if (facts.excluded === true) {
        return { text: "已排除：不参与后台续期。单账号「立即续期」仍可用。", tone: "muted", action: null };
      }
      return null;
    }
    case "credit": {
      // 完整结论（`creditMessage`）逐字进建议行：行内积分位只有「积分异常 / 积分 401」
      // 这种短标签，不在这里补全用户就只能靠悬停才知道哪坏了。
      const message = facts.creditMessage;
      if (facts.creditKind === "unauthorized") {
        return {
          text: `${message ?? "登录状态异常，需要重新登录"}：不再自动重试，请重新登录。`,
          tone: "danger",
          action: null,
        };
      }
      if (facts.creditKind === "network") {
        return {
          text: `${message ?? "网络连接失败，正在自动重试"}：已失败 ${facts.creditAttempts} 次${retry ? ` · ${retry}` : ""}。`,
          tone: "warning",
          action: null,
        };
      }
      if (facts.creditKind === "server" || facts.creditKind === "rate_limited") {
        return {
          text: `${message ?? "服务暂时不可用，稍后重试"}${retry ? `（${retry}）` : ""}。`,
          tone: "warning",
          action: null,
        };
      }
      if (facts.creditKind !== null) {
        return { text: `${message ?? "暂时无法获取积分"}：稍后自动重试。`, tone: "warning", action: null };
      }
      return { text: "还没有成功查过积分：到账号卡片点「刷新」试一次。", tone: "muted", action: null };
    }
    default:
      return null;
  }
}

/**
 * 一行的状态结论（徽标 / 严重度 / 建议行）。
 *
 * 徽标按优先级稳定排序：同优先级保持 `badgeCandidates` 的书写顺序（主结论在前）。
 */
export function evaluateStatus(facts: StatusFacts): RowStatus {
  const severity = severityOf(facts);
  const badges = badgeCandidates(facts)
    .map((candidate, index) => ({ ...candidate, index }))
    .sort((left, right) => left.priority - right.priority || left.index - right.index)
    .map((candidate) => candidate.badge);
  return {
    severity,
    badges,
    suggestion: suggestionOf(severity, facts),
    needsAction: severity !== "normal",
  };
}

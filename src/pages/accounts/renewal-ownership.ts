/**
 * 账号页「续期主机 / 只读 / 所有权」的纯逻辑。
 *
 * 硬规则（契约第 4 节）：**能不能续期只看后端** `allowed`（设备角色 readonly 时再加一层
 * 全部禁止）。这里不读 `lastUsedAt` / `mtime` / UID / 进程状态去猜所有权，只用后端状态
 * 生成徽标、原因与恢复动作，便于 Vitest 逐状态钉住。
 */

import type {
  CredentialKind,
  RenewalAccountOwnership,
  RenewalOwner,
  RenewalOwnershipSnapshot,
  RenewalRole,
} from "@/lib/types";

/** owner 状态 → 用户可见短标题。 */
export const RENEWAL_OWNER_LABELS: Record<RenewalOwner, string> = {
  shift: "本机负责续期",
  official_client: "官方客户端持有",
  handoff_pending: "交接处理中",
  unknown: "所有权待确认",
  response_unknown: "上次续期结果未知",
  revoked: "已被吊销，需重新登录",
};

/** 徽标语气（映射到 Badge variant）。 */
export type RenewalTone = "success" | "muted" | "warning" | "danger";

export function ownerLabel(owner: RenewalOwner): string {
  return RENEWAL_OWNER_LABELS[owner];
}

export function ownerTone(owner: RenewalOwner): RenewalTone {
  switch (owner) {
    case "shift":
      return "success";
    case "official_client":
      return "warning";
    case "handoff_pending":
      return "warning";
    case "unknown":
      return "warning";
    case "response_unknown":
      return "danger";
    case "revoked":
      return "danger";
  }
}

/**
 * 闸门原因机器码 → 短标题。
 *
 * core 下发的 `reason` 是机器码（空 = 放行）；映射不到的新码**原样显示**，
 * 不允许静默成「未知错误」——升级后新增阻断原因时用户与排障者仍能读到码。
 */
export const GATE_REASON_LABELS: Record<string, string> = {
  readonly_device: "本机是只读副机",
  official_client_owned: "官方客户端持有该账号",
  official_client_active: "官方客户端正在使用该账号",
  handoff_pending: "安全交接进行中",
  owner_unknown: "账号所有权未确认",
  migration_required: "迁移期：需先确认所有权",
  response_unknown: "上次续期结果未知",
  revoked: "凭据已被吊销",
  generation_mismatch: "凭据代次不一致",
  inflight_write_failed: "刷新请求记录写入失败",
  owner_state_unavailable: "所有权状态文件不可读",
};

export function gateReasonLabel(reason: string | null): string | null {
  if (!reason) return null;
  return GATE_REASON_LABELS[reason] ?? reason;
}

/** 快照 → accountId 映射（账号不在表内 = 所有权状态未知）。 */
export function ownershipMap(
  snapshot: RenewalOwnershipSnapshot | null,
): Map<string, RenewalAccountOwnership> {
  const map = new Map<string, RenewalAccountOwnership>();
  for (const account of snapshot?.accounts ?? []) map.set(account.accountId, account);
  return map;
}

/**
 * 单账号「立即续期」是否可点。
 *
 * - 只读设备：全部禁止（即使后端条目 allowed=true 也不会允许——设备角色是硬边界）；
 * - 快照没读到 / 账号不在快照里：按「所有权未知」fail closed（宁可禁用，不猜）；
 * - 其余完全以后端 `allowed` 为准。
 */
export function refreshAllowed(
  role: RenewalRole | null,
  entry: RenewalAccountOwnership | undefined,
): boolean {
  if (role !== "primary") return false;
  return entry?.allowed === true;
}

/** 禁用原因（可点时为 null）；只读设备的文案与后端 gate 的原因分开说。 */
export function refreshBlockedReason(
  role: RenewalRole | null,
  entry: RenewalAccountOwnership | undefined,
): string | null {
  if (role === "readonly") {
    return "本机是只读副机：所有续期入口都不会发出刷新令牌请求。需要续期请到唯一主机操作。";
  }
  if (!entry) {
    return "尚未取得该账号的续期所有权状态，暂不续期；请稍后重试或到设置页确认设备角色。";
  }
  if (entry.allowed) return null;
  return gateReasonLabel(entry.reason) ?? "续期闸门阻止了该账号（原因未提供）";
}

/** 账号卡上的 owner 徽标 / 恢复动作。 */
export interface RenewalCardBadge {
  /** 徽标标题。 */
  label: string;
  tone: RenewalTone;
  /** 为什么被阻止（机器码映射后的短标题）；可点时为空。 */
  reason: string | null;
  /** 后端下发的恢复步骤（中文，原样展示）；可点时为空。 */
  recovery: string | null;
  /** 可点的恢复动作：安全交接（官方端已退出且 live 可验证时）或 OAuth 重新登录。 */
  action: "claim" | "relogin" | null;
  /** 动作按钮文案。 */
  actionLabel: string | null;
}

/** 需要 OAuth 重新登录才能恢复的 owner 状态（吊销 / 结果未知）。 */
export function needsOAuthRelogin(owner: RenewalOwner): boolean {
  return owner === "revoked" || owner === "response_unknown";
}

/**
 * 原因标题与徽标标题重复的机器码：账号卡上方已经用徽标说了「官方客户端持有」，
 * 再把 `official_client_owned` 映射成「官方客户端持有该账号」就是同一句话说两遍。
 */
const REDUNDANT_REASON_CODES = new Set(["official_client_owned", "handoff_pending"]);

/**
 * 账号卡的续期状态徽标。
 *
 * - 主机 + shift + 放行：返回 null（正常账号不挂徽标，避免整页噪音）；
 * - 只读设备：每张卡都说明「本机不会续期」，否则卡片看起来仍像能点；
 * - 其余非 shift owner 一律显示原因 + 恢复动作。
 *
 * `credentialKind` 只用于一件判断：信封账号的「尝试安全交接」**必然失败**（后端要求
 * live 明文可验证），所以不给这个按钮，直接给 OAuth 或「切号恢复」的正确指引。
 */
export function cardRenewalBadge(
  role: RenewalRole | null,
  entry: RenewalAccountOwnership | undefined,
  credentialKind?: CredentialKind,
): RenewalCardBadge | null {
  // 快照还没读到 / 读取失败：不在每张卡上重复报「待确认」（顶部状态条统一说明），
  // 但按钮仍然按 refreshAllowed(null, ..) = false 禁用，保持 fail closed。
  if (role === null) return null;
  if (role === "readonly") {
    return {
      label: "本机只读：不会续期",
      tone: "muted",
      reason: null,
      recovery: entry?.recovery ?? null,
      action: null,
      actionLabel: null,
    };
  }
  if (!entry) {
    return {
      label: "所有权待确认",
      tone: "warning",
      reason: refreshBlockedReason(role, entry),
      recovery: null,
      action: null,
      actionLabel: null,
    };
  }
  if (entry.owner === "shift" && entry.allowed) return null;

  // 客户端正在用这个账号：这是切号之后的正常状态，只是本机不续期。显示成故障、或给
  // 「重新登录」按钮，都会让用户以为掉登录了（实机 2026-12-10 反馈）。
  if (entry.owner === "official_client" && entry.live === true) {
    return {
      label: "官方客户端正在使用",
      tone: "muted",
      reason: null,
      recovery: entry.recovery || "本机不会为它续期；需要切走时直接切号即可。",
      action: null,
      actionLabel: null,
    };
  }

  // 已保存登录态快照：切号即可拿回这一代，不需要 OAuth，也不该再让用户点「安全交接」
  // （那个动作只接受 live 明文，信封账号点了必失败——正是「交接成功却弹失败」的来源）。
  const canSwitchBack = entry.owner === "official_client" && entry.handoffAvailable === true;
  const reasonText = gateReasonLabel(entry.reason);
  const reason =
    entry.reason === null ||
    REDUNDANT_REASON_CODES.has(entry.reason) ||
    (reasonText !== null &&
      (reasonText === ownerLabel(entry.owner) ||
        reasonText.startsWith(ownerLabel(entry.owner))))
      ? null
      : reasonText;

  const badge: RenewalCardBadge = {
    label: canSwitchBack ? "官方客户端持有（可切回）" : ownerLabel(entry.owner),
    tone: ownerTone(entry.owner),
    reason,
    recovery: canSwitchBack
      ? entry.recovery || "已保存客户端登录态快照：切号即可恢复，无需重新授权。"
      : entry.recovery,
    action: null,
    actionLabel: null,
  };
  if (role !== "primary") return badge;
  if (needsOAuthRelogin(entry.owner)) {
    return { ...badge, action: "relogin", actionLabel: "重新登录（OAuth）" };
  }
  if (canSwitchBack) return badge;
  if (entry.owner === "official_client" && credentialKind === "envelope") {
    // 信封账号：安全交接读不到明文，点了只会失败。给可执行的两条路。
    return {
      ...badge,
      reason: null,
      recovery:
        "客户端凭据是加密信封，本机读不到明文，无法执行安全交接；直接切号即可（本机已保存该账号登录态时），否则请重新登录（OAuth）一次。",
      action: "relogin",
      actionLabel: "重新登录（OAuth）",
    };
  }
  if (
    entry.owner === "official_client" ||
    entry.owner === "handoff_pending" ||
    entry.owner === "unknown"
  ) {
    return { ...badge, action: "claim", actionLabel: "尝试安全交接" };
  }
  // shift 但被代次/官方活跃等挡住：不能交接（凭据归 Shift），恢复动作以后端 recovery 为准。
  return { ...badge, action: needsOAuthRelogin(entry.owner) ? "relogin" : null };
}

/** 安全交接的最终判定：以「读回来的后端状态」为准，而不是以 RPC 是否抛错为准。 */
export type HandoffOutcome =
  | { kind: "success" }
  | { kind: "failure"; message: string }
  | { kind: "pending" };

/**
 * 安全交接结果判定（实机 2026-12-10：交接成功却弹「未完成」）。
 *
 * RPC 可能「已写盘、返回途中失败」；因此只要读回来的 owner 是 `shift` 且放行，就必须
 * 判成功并清掉旧错误。反之读回来仍是 `official_client` 时，才把 RPC 的错误展示出来。
 */
export function handoffOutcome(
  entry: RenewalAccountOwnership | undefined,
  failure: string | null,
): HandoffOutcome {
  if (entry?.owner === "shift" && entry.allowed) return { kind: "success" };
  if (failure !== null) return { kind: "failure", message: failure };
  return { kind: "pending" };
}

/** 账号页顶部状态条模型。 */
export interface RenewalBannerModel {
  tone: RenewalTone;
  title: string;
  body: string;
  /** 有值的计数项（0 不显示）。 */
  items: Array<{ label: string; count: number }>;
}

/**
 * 账号页顶部状态条：只读 / 迁移期 / 官方客户端持有 / 结果未知 / 已吊销 / 残留 inflight。
 *
 * 返回 null 表示快照尚未加载（调用方显示加载态）。计数全部来自后端 owner，
 * 不从账号字段推导；`allowed=false` 的账号数用于判断「迁移期是否还在」。
 */
export function renewalBannerModel(
  snapshot: RenewalOwnershipSnapshot | null,
): RenewalBannerModel | null {
  if (!snapshot) return null;
  const counts = new Map<RenewalOwner, number>();
  for (const account of snapshot.accounts) {
    counts.set(account.owner, (counts.get(account.owner) ?? 0) + 1);
  }
  const blocked = snapshot.accounts.filter((account) => !account.allowed).length;
  const items = [
    { label: "官方客户端持有", count: counts.get("official_client") ?? 0 },
    { label: "所有权待确认（迁移期）", count: counts.get("unknown") ?? 0 },
    { label: "交接处理中", count: counts.get("handoff_pending") ?? 0 },
    { label: "上次续期结果未知", count: counts.get("response_unknown") ?? 0 },
    { label: "已被吊销", count: counts.get("revoked") ?? 0 },
  ].filter((item) => item.count > 0);

  if (snapshot.role === "readonly") {
    return {
      tone: "muted",
      title: "本机为只读副机：不会发出任何续期请求",
      body:
        "后台保活、立即续期、401 兜底、签到、积分、旅行、每日活跃、轮换、复核、CLI/WebUI 与启动任务" +
        "在本机都不会发出刷新令牌请求；切号与安全交接等凭据写回动作同样被禁止。普通查询在凭据可用时仍继续。",
      items:
        snapshot.accounts.length > 0
          ? [{ label: "本机只读、不续期的账号", count: snapshot.accounts.length }, ...items]
          : items,
    };
  }

  const relogin = (counts.get("revoked") ?? 0) + (counts.get("response_unknown") ?? 0);
  const danger = relogin > 0 || snapshot.inflightCount > 0;
  return {
    tone: danger ? "danger" : blocked > 0 ? "warning" : "success",
    title:
      blocked === 0 && snapshot.inflightCount === 0
        ? `续期主机已就绪：${snapshot.accounts.length} 个账号都由本机负责续期`
        : blocked > 0
          ? `迁移期：${blocked} 个账号当前不会自动续期`
          : "有 1 次续期请求结果未知（上次进程中断）",
    body:
      blocked === 0 && snapshot.inflightCount === 0
        ? "本机是唯一续期主机。同一时刻请勿让另一台设备也设为负责续期，也不要在官方客户端里同时使用这些账号。"
        : "被阻止的账号不会发出刷新令牌请求（0 次），也没有账号库写入。" +
          "需要 OAuth 重新登录或安全交接后才恢复；逐账号的恢复步骤见下方对应卡片。",
    items:
      snapshot.inflightCount > 0
        ? [{ label: "上次续期结果未知", count: snapshot.inflightCount }, ...items]
        : items,
  };
}

/** 「续期当前档位（手动保活）」按钮的可用性。 */
export interface VariantRenewalGate {
  disabled: boolean;
  reason: string | null;
  /** 本档位里被闸门阻止的账号数。 */
  blockedCount: number;
  total: number;
}

/**
 * 工具栏「续期当前档位」按钮：只读设备直接禁用；快照未加载时 fail closed 禁用；
 * 本档位全部账号被阻止时禁用（避免用户点出一份「全部被跳过」的结果）。
 *
 * 部分账号被阻止时**保持可点**：允许的那部分仍会被后端放行，被阻止的会在结果面板
 * 逐账号标注原因（不在这里替后端决定整批该不该发）。
 */
export function variantRenewalGate(
  role: RenewalRole | null,
  snapshot: RenewalOwnershipSnapshot | null,
  visibleAccountIds: readonly string[],
): VariantRenewalGate {
  const total = visibleAccountIds.length;
  if (role === "readonly") {
    return {
      disabled: true,
      reason: "本机是只读副机：所有续期入口都不会发出刷新令牌请求。需要续期请到唯一主机操作。",
      blockedCount: total,
      total,
    };
  }
  if (!snapshot) {
    return {
      disabled: true,
      reason: "正在读取续期所有权状态；读取完成前不会发续期请求（读取失败请刷新重试）。",
      blockedCount: total,
      total,
    };
  }
  const map = ownershipMap(snapshot);
  const blockedCount = visibleAccountIds.filter(
    (accountId) => !refreshAllowed(role, map.get(accountId)),
  ).length;
  if (total > 0 && blockedCount >= total) {
    return {
      disabled: true,
      reason: `本档位 ${total} 个账号都被续期闸门阻止（原因见各账号卡片），本次没有可续期账号。`,
      blockedCount,
      total,
    };
  }
  return { disabled: false, reason: null, blockedCount, total };
}

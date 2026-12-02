

import { AccountMeta, WbVariant } from "./account";

export interface Session {
  id: string;
  title: string;
  cwd: string;
  updatedAt: number;
  hasHistory: boolean;
  /** WorkBuddy playground（侧栏「任务」）；缺省视为空间会话。 */
  isPlayground?: boolean;
  /**
   * 空间 id（WorkBuddy 5.x `sessions.space_id`）；老库不返回该字段。
   *
   * 分组键：有它按空间合组，没有则回退 `cwd` 最后一段（老库行为不变）。
   */
  spaceId?: string | null;
  /**
   * 空间真名（`spaces.name`）；空间行缺失或已删除时后端给 null，前端回退文件夹名。
   */
  spaceName?: string | null;
  /**
   * JetBrains 插件会话的**项目段**（`<uid>/JetBrains/<projectKey>/history/<bucket>/`）。
   *
   * 只有 JetBrains 会返回（VS Code / CodeBuddy IDE 的那一级恒为账号 uid，后端不返回，
   * 既有载荷逐字不变）：项目 key 是项目路径的 base64url，未打开项目时退化成账号 uid。
   * 同一会话可能同时出现在「无项目」与「项目」两个桶里，靠它区分。
   */
  projectKey?: string;
  /** 项目路径（由 `projectKey` 反解，解码不出来为空串）；仅 JetBrains 返回。 */
  projectPath?: string;
}

/** 临时备份的清理状态：cleaned 已回收；pending 已保留待下次维护重试；legacyRetained 旧操作无生命周期记录。 */
export type SessionBackupCleanupState = "cleaned" | "pending" | "legacyRetained";

/**
 * 临时备份残留（待清理 / 待恢复）：复制、同步、恢复报告共用同一结构。
 * `cleanupPending` 表示已完成但本轮没清理成功（下次切号重试）；`needsRecovery`
 * 表示必须保留材料、需要恢复流程或人工确认。
 */
export interface TemporaryFileInfo {
  operationId: string;
  sessionId?: string;
  title?: string;
  state: "cleanupPending" | "needsRecovery";
  reason: string;
}

/** 本次新建的副本（目标 UUID 由后端预分配）。 */
export interface CopyResult {
  id: string;
  newId: string;
  groupId: string;
  /** 待清理位置（已清理为 null）；仅表示待清理，不是可撤销备份。 */
  backup: string | null;
  /** 成功后立即清理：cleaned 已回收 / pending 待下次维护重试；旧后端可能缺字段。 */
  cleanupState?: SessionBackupCleanupState;
  /** 清理失败原因（`cleanupState` 为 pending 时有值）。 */
  cleanupError?: string;
  /**
   * 源会话正文有坏行、复制时做过容错处理时的人话说明（如「源会话末尾有 1 条不完整记录
   * （第 1000 行），已跳过」）。缺字段表示源正文一次校验通过，副本与原会话逐字同源。
   */
  sourceRepaired?: string;
  /**
   * 目标客户端缺账本表/列，副本不含会话用量。不算失败，只说明原因。
   *
   * R6-08：复制**默认不再搬历史消耗**（历史消耗归来源账号，副本只记录自己的新增），
   * 所以副本的「共消耗」显示 0 或偏少都属于预期；账号级消耗请看「积分统计」。
   */
  auxNote?: string;
  /**
   * 空间归属诊断（同一字段承载两种语义，文案由后端给出，前端只展示）：
   * 1) 目标账号有多个空间绑定同一目录，本次按目录新建了分组（不是串组）；
   * 2) 源会话本来有项目归属，但目标账号里既没能定位、也没能新建项目分组，
   *    副本未归入任何项目（源会话本身没有项目时不发这条说明）。
   * 缺字段表示副本的项目归属没有需要解释的异常。
   */
  spaceNote?: string;
}

/** 目标账号上已有真实有效的副本：复用而不是重复复制。 */
export interface LinkedCopyResult {
  id: string;
  sessionId: string;
  groupId: string;
  /**
   * 这一对是怎么来的（issue #61 的方案 2 安全边界）：
   * - `existing`：关联主表里本来就有（本次什么都没改）；
   * - `claimedNow`：本次才把目标账号里「内容相同但从未关联」的既有会话认领进组。
   *
   * 缺省按 `existing` 处理：旧后端不说，就不能当成「本次新认领」去补归档。
   */
  claim?: "existing" | "claimedNow";
}

/**
 * 一对被补齐归档的会话（issue #61 方案 2）。
 *
 * 归档动作本身由后端走既有的 `statusOnly` 链路完成（写前复核 + 条件更新 + 备份），
 * 前端只负责按计数与原因如实回显。
 */
export interface SessionArchiveItem {
  groupId: string;
  /** 来源账号的会话 id。 */
  sourceSessionId: string;
  /** 目标账号的会话 id（被归档的那一份）。 */
  targetSessionId: string;
}

/** 已归档项：`noop` 表示目标本来就是 `archived`，本次没有重复写入。 */
export interface SessionArchiveDoneItem extends SessionArchiveItem {
  noop?: boolean;
  reason?: string;
}

/** 待同步项：来源侧还没归档，等它归档后再同步即可补齐（不是错误）。 */
export interface SessionArchivePendingItem extends SessionArchiveItem {
  reason: string;
}

/** 跳过项：本次不能补归档，附原因（目标状态不在终态白名单、缺列、行缺失、正文不可验证等）。 */
export interface SessionArchiveSkippedItem extends SessionArchiveItem {
  reason: string;
}

/**
 * 「认领后补齐归档」的回执（`SwitchResult.sessionArchive`）。
 *
 * 只在确认页勾选了那一个选项时出现；字段恒存在，空数组表示没有对应项。
 */
export interface SessionArchiveReport {
  /** 真正进入归档链路的会话对数（不含已跳过的）。 */
  attempted: number;
  archived: SessionArchiveDoneItem[];
  /** 待同步：来源未归档，用户归档后再同步即可补齐。 */
  pending: SessionArchivePendingItem[];
  skipped: SessionArchiveSkippedItem[];
  /** 链路级失败（组标识可能缺失）；与 `sessionSync.errors` 同形。 */
  errors: { groupId?: string; sourceSessionId?: string; targetSessionId?: string; error: string }[];
  needsRecovery?: boolean;
  temporaryFiles?: TemporaryFileInfo[];
}

/**
 * 工作记忆（`MEMORY.md`）跨账号同步结果（issue #209）。
 *
 * 只由复制弹窗里**默认不勾**的「同时复制工作记忆」触发；未勾选时报告里不出现 `memory`
 * 字段（后端连源文件都不读）。同步口径是**只追加不覆盖**：按行去重后把目标缺失的行
 * 追加到末尾，目标已有内容逐字保留。
 */
export interface SessionMemoryReport {
  /** 本次追加到目标账号的行数（`0` 表示无需同步或已是最新）。 */
  appendedLines: number;
  /** 非致命失败原因；缺字段表示正常（工作记忆不影响复制结果）。 */
  skippedReason?: string;
}

/** 切换时的会话复制报告；复制失败时后端只回 `error`（切换本身仍继续）。 */
export interface SessionCopyReport {
  sourceUid?: string;
  targetUid?: string;
  /** 跨档复制时带两侧档位；同档复制不出现这两个字段。 */
  sourceVariant?: WbVariant;
  targetVariant?: WbVariant;
  copied?: CopyResult[];
  alreadyLinked?: LinkedCopyResult[];
  /** 本次迁移成功的会话（只在真的迁移了才出现该字段）。 */
  migrated?: MigratedCopyResult[];
  errors?: { id: string; error: string }[];
  /** 仍有未完成的会话写入时为 true（失败项可重试，不会产生第二个副本）。 */
  needsRecovery?: boolean;
  /**
   * 有会话因「账本（用量 + 中断记录）写入失败」而整次失败时为 true：
   * 前端据此给「仍然复制（不带用量与中断记录）」的显式忽略入口。
   *
   * R6-08 起正常复制路径就不再搬 `session_usage`，这个入口只剩**失败兜底**一种用途
   * （让用户先拿到正文）；旧后端仍可能下发该字段，前端保持兼容。
   */
  canIgnoreAux?: boolean;
  /** 可忽略失败的会话 id（与 `errors` 一一对应，仅供「仍然复制」按钮使用）。 */
  auxFailed?: string[];
  /**
   * 本次请求带了显式忽略：副本不含历史消耗，不会后台补写。
   *
   * R6-08：正常复制的默认行为已经是「不搬历史消耗」（历史消耗归来源账号，
   * 副本只记录自己的新增），副本的「共消耗」显示 0 或偏少都属于预期。
   */
  auxSkipped?: boolean;
  /** 本次请求由恢复重放补完的会话 id（重试「仍然复制」时它们不会出现在 copied 里）。 */
  recovered?: string[];
  /** 临时备份残留（待清理/待恢复）；无异常时为空数组。 */
  temporaryFiles?: TemporaryFileInfo[];
  /** 工作记忆同步结果：只在勾选「同时复制工作记忆」时出现。 */
  memory?: SessionMemoryReport;
  error?: string;
}

/**
 * 会话迁移结果（issue #59）：只出现在**用户显式勾选迁移**的那几条上。
 *
 * `sessionId` 恒等于 `id`（迁移保留原 id，源账号不再显示），与复制项的 `newId` 语义相反。
 */
export interface MigratedCopyResult {
  id: string;
  sessionId: string;
  groupId: string;
  /** 待清理位置（已清理为 null）。 */
  backup?: string | null;
  cleanupState?: string;
  cleanupError?: string;
}

/**
 * 复制 / 迁移预览的单条判定（`reuse` 表示执行后新增副本数为 0）。
 *
 * 三档分类是后端契约，前端只渲染、不自行推断：
 * - `reuse`：目标账号已有这条会话，本次只登记关联；
 * - `expected_new`：首次到该目标账号，执行会新增一份；
 * - `needs_review`：证据不足（改名、正文分歧、成员失效…），执行结果不确定。
 */
export type SessionCopyPlan = "reuse" | "expected_new" | "needs_review";

/** 一条会话的迁移资格（`allowed = false` 时必须展示 `reason`，由后端给原因）。 */
export interface SessionMigrationOffer {
  allowed: boolean;
  reasonCode: string;
  reason: string;
}

/** 预览里的一条：判定分类 + 迁移资格。 */
export interface SessionCopyPreviewItem {
  id: string;
  title: string;
  cwd: string;
  plan: SessionCopyPlan;
  reasonCode: string;
  reason: string;
  migration: SessionMigrationOffer;
}

/** 预览汇总计数（用于底部摘要与提示行）。 */
export interface SessionCopyPreviewSummary {
  reuse: number;
  expectedNew: number;
  needsReview: number;
  /** 可迁移条数（只有 `expected_new` 且证据齐全才算）。 */
  migratable: number;
}

/** 预览载荷（只读）：能力不满足时 `items` 为空，前端不应展示任何判定。 */
export interface SessionCopyPreview {
  supported: boolean;
  sourceUid?: string;
  targetUid?: string;
  sourceVariant?: WbVariant;
  targetVariant?: WbVariant;
  items: SessionCopyPreviewItem[];
  summary: SessionCopyPreviewSummary;
}

/** 切换前对未完成会话写入的恢复结果。 */
export interface SessionRecoveryReport {
  recovered: number;
  abandoned: number;
  needsRecovery: { operationId: string; reason: string; retryable: boolean }[];
  /** 临时备份残留（待清理/待恢复）；无异常时为空数组。 */
  temporaryFiles?: TemporaryFileInfo[];
}

// ---------------------------------------------------------------------------
// 会话同步（关联组）：预览与执行契约，与 core / Tauri / HTTP 三端同形
// ---------------------------------------------------------------------------

/**
 * 同步判定结果（design §3.2 优先级表）：
 * `identical` 两边一致、`fastForward` 有新增可同步、`ahead` 仅目标账号有更新、
 * `diverge` 两边都改过需显式覆盖、`unknown` 无法确认。
 */
export type SessionSyncVerdict = "identical" | "fastForward" | "ahead" | "diverge" | "unknown";

/** 同步写入模式：只有后端 `availableModes` 里给出的模式才允许提交。 */
export type SessionSyncMode = "fastForward" | "overwrite" | "unifyOverwrite" | "statusOnly";

/** 关联组成员（不含正文）：`state` 为 active 时才算该账号的有效成员。 */
export interface SessionLinkMember {
  memberId: string;
  uid: string;
  accountId: string | null;
  sessionId: string;
  state: "active" | "stale" | "superseded";
}

/** 关联组的预览项；`defaultChecked` 与 `availableModes` 是勾选权限的唯一来源。 */
export interface SessionLinkPreviewGroup {
  groupId: string;
  title: string;
  cwd: string;
  verdict: SessionSyncVerdict;
  /** 来源独有记录数（多重集差集，仅用于向用户解释）。 */
  extraA: number;
  /** 目标独有记录数（多重集差集，仅用于向用户解释）。 */
  extraB: number;
  common: number;
  defaultChecked: boolean;
  /**
   * 正文写入模式；为空且没有 `archiveAction` 时才不可勾选
   * （identical / ahead / unknown / 预览凭据不可用，但仅同步归档仍可勾选）。
   */
  availableModes: SessionSyncMode[];
  reason: string;
  /**
   * 仅同步生命周期状态（把目标对齐为已归档），正文零写入。
   * 由后端在生成预览时给出，不随用户勾选变化。
   */
  archiveAction?: "statusOnly";
  /** 记录数（不是消息数）：不可验证时 source/target 为 0、baseline 为 null。 */
  recordCount: { source: number; target: number; baseline: number | null };
  /**
   * 本次预览对正文做过的修复计数（缺省 = 后端未传，按「没有修复」处理）。
   *
   * 与 `recordCount` 配套：条数一样但「其中 1 处是合并来的」必须让用户看得见，否则
   * 合并前后的条数变化会被误读成内容被改。
   */
  contentRepairs?: SessionRepairSummary;
  /** 来源侧内容不可验证时的诊断（路径 + 行号）；缺省表示没有诊断或内容可读。 */
  contentDiagnostic?: SessionContentDiagnostic | null;
  source: SessionLinkMember | null;
  target: SessionLinkMember | null;
  /** 勾选时必须原样回传的预览凭据；缺失即不可勾选。 */
  previewToken?: string;
}

/** 关联会话预览：`supported` 为 false（或 storeStatus 为 unsupported）时不展示同步区块。 */
export interface SessionLinksPreview {
  supported: boolean;
  storeStatus: "ready" | "missing" | "unavailable" | "unsupported";
  storeError?: string;
  sourceUid: string;
  targetUid: string;
  /** 跨档预览时带两侧档位；同档预览不出现这两个字段。 */
  sourceVariant?: WbVariant;
  targetVariant?: WbVariant;
  groups: SessionLinkPreviewGroup[];
}

/** 一条同步选择：与预览凭据绑定，执行时后端会重新校验。 */
export interface SessionSyncSelection {
  groupId: string;
  previewToken: string;
  mode: SessionSyncMode;
}

/** 已同步的关联组（保留目标 sessionId 与标题）。 */
export interface SessionSyncResultItem {
  groupId: string;
  status: "synced";
  verdict: SessionSyncVerdict;
  mode: SessionSyncMode;
  sourceSessionId: string;
  targetSessionId: string;
  recordCount: { source: number; targetBefore: number; target: number };
  updatedAt: number;
  /** 待清理位置（已清理为 null）；旧操作可能仍返回目录路径。 */
  backup: string | null;
  backupManifest: string | null;
  /** 成功后立即清理：cleaned 表示临时备份已回收；pending 表示待下次维护重试。 */
  cleanupState?: SessionBackupCleanupState;
  cleanupError?: string;
  message: string;
}

/** 被跳过的关联组：`reasonCode` 为 previewStale 时说明预览已过期，不得显示为成功。 */
export interface SessionSyncSkippedItem {
  groupId: string;
  status: "skipped";
  reasonCode: string;
  message: string;
  verdict: SessionSyncVerdict | null;
}

/** 同步执行报告；`errors` 里可能是整批被拒（无 groupId）。 */
export interface SessionSyncReport {
  synced: SessionSyncResultItem[];
  skipped: SessionSyncSkippedItem[];
  errors: { groupId?: string; error: string }[];
  /** 仍有未完成/无法安全恢复的会话写入时为 true。 */
  needsRecovery?: boolean;
  /** 临时备份残留（待清理/待恢复）；无异常时为空数组。 */
  temporaryFiles?: TemporaryFileInfo[];
}

// ---------------------------------------------------------------------------
// Client-scoped session group directory
// ---------------------------------------------------------------------------

export type SessionGroupClient = "workbuddy" | "codebuddyIde" | "vscodeExt" | "jetbrains";

export type SessionGroupStatus = "latest" | "behind" | "diverge" | "missing" | "unknown";

export type SessionMemberVersionStatus = SessionGroupStatus | "stale" | "superseded";

export interface SessionGroupSummary {
  key: string;
  client: SessionGroupClient;
  variantScope: WbVariant | null;
  groupId: string;
  groupVariant: WbVariant;
  title: string;
  projectLabel: string;
  latestActivityAt: number;
  /**
   * 卡片摘要：最近一条用户消息（没有用户消息时取助手消息），约 120 字。
   *
   * 只下发 1 条以控制列表载荷；`null` / 缺省 = 正文里没有可读消息（前端不占位）。
   * 老后端没有该字段：按「没有摘要」处理，卡片不渲染摘要行。
   */
  excerpt?: string | null;
  memberCount: number;
  activeMemberCount: number;
  /**
   * 组内 `versionStatus === "behind"` 的成员数（「跨组安全批量同步」的候选副本数）。
   *
   * 老后端没有该字段：消费方按 0 处理（`selectSyncAllCandidates` 已用 `?? 0`），
   * 只影响确认框里的副本数，不影响能否同步。
   */
  behindMemberCount?: number;
  accountNames: string[];
  summaryStatus: SessionGroupStatus;
  summaryText: string;
  safeSourceMemberId: string | null;
  hasSafeSource: boolean;
  /**
   * 代表副本的内容条数（列表卡「N 条内容」）；`null` / 缺省 = 无法确认。
   *
   * 与 `summaryStatus` 互补：状态说「一致 / 待同步」，条数说「一共多少条」，
   * 修复计数再说「其中几处是合并来的」——三者都来自同一份正文。
   */
  recordCount?: number | null;
  /**
   * 组内代表副本的修复计数（列表卡摘要用）；缺省 = 没有修复或后端未传。
   *
   * 列表卡与组详情必须给出同一句「N 条内容（M 处已合并）」，所以计数随摘要一起下发。
   */
  contentRepairs?: SessionRepairSummary;
  /** 组内内容不可验证时的诊断（列表卡直接给出路径与行号）；缺省表示没有。 */
  contentDiagnostic?: SessionContentDiagnostic | null;
}

/**
 * 正文读取失败的可操作诊断（issue #45）。
 *
 * 与 `reason` 里的字符串是互补关系：字符串保持「第 N 行的格式无法识别（…）」的既有骨架，
 * 本结构补上「文件在哪、哪一行、那一行长什么样」，用户因此能自己去修文件。
 */
export interface SessionContentDiagnostic {
  /** 与不可验证状态同一句原因（含列号、字节数、是否末行）。 */
  reason: string;
  /** 正文文件绝对路径（「在文件夹中显示」的目标）。 */
  path: string;
  /** 坏行行号（1-based）。 */
  line: number;
  /** 解析器列号；非解析失败（空行等）时为 1。 */
  column: number;
  /** 该行字节数（不是字符数）。 */
  bytes: number;
  /** 该行前若干字符；控制字符已由后端转义。 */
  excerpt: string;
  /** 是否为最后一个非空行（末行截断与中间行损坏处置不同）。 */
  isLast: boolean;
}

/**
 * 一次读取做过的修复计数：`merged` 是跨行合并处数（无损），`dropped` 是跳过行数（有损）。
 *
 * 两者分开计数，是因为文案与可接受程度完全不同：合并只是排版还原，跳过失了记录。
 */
export interface SessionRepairSummary {
  merged: number;
  dropped: number;
}

/** 一条被显式跳过的坏行（复制报告与操作日志回显）。 */
export interface SessionDroppedLine {
  line: number;
  bytes: number;
  excerpt: string;
}

export interface SessionGroupMemberDetail {
  memberId: string;
  accountId: string | null;
  uid: string;
  sessionId: string;
  accountName: string;
  variant: WbVariant;
  linkState: "active" | "stale" | "superseded";
  versionStatus: SessionMemberVersionStatus;
  title: string;
  projectLabel: string;
  updatedAt: number;
  recordCount: number | null;
  contentPreview?: { speaker: string; text: string }[];
  /**
   * 内容状态。`damaged` 表示「读得出但部分损坏」：正文可读但有多处被合并或跳过，
   * 条数仍可确认；`unavailable` 才是「无法确认」。
   */
  contentState: "ready" | "damaged" | "missing" | "unavailable";
  reason: string;
  canBeSource: boolean;
  /**
   * 本次读取的修复计数；缺省（老后端）按「没有修复」处理。
   *
   * 三处视图（列表 / 详情 / 同步预览）必须用同一份计数与同一套文案，否则会出现
   * 「列表说有损坏、详情说无法确认」这类自相矛盾的提示。
   */
  contentRepairs?: SessionRepairSummary;
  /** 内容不可验证时的诊断（路径 + 行号 + 脱敏摘要）；缺省表示后端没有给出。 */
  contentDiagnostic?: SessionContentDiagnostic | null;
}

export interface SessionGroupList {
  client: SessionGroupClient;
  variantScope: WbVariant | null;
  storeStatus: "missing" | "ready" | "unavailable";
  storeError?: string;
  /**
   * 被列表隐藏的失效组数量（组内所有成员的会话行都已失效）。
   *
   * 老后端没有该字段：缺省按 0 处理。列表为空时仍要靠它触达「清理失效关联组」。
   */
  deadGroupCount?: number;
  /**
   * 清理会被拒绝的原因（`null` = 可以清理）。
   *
   * 后端用**同一次判定**产出：只要非空，「清理失效关联组」点下去必然整次失败（例如某个
   * 账号的会话索引读不全）。前端据此禁用入口并展示原因，而不是让用户白点一次。
   * 老后端没有该字段：缺省按「没有阻塞」处理。
   */
  pruneBlocked?: string | null;
  groups: SessionGroupSummary[];
}

/**
 * 清理失效关联组的回报。
 *
 * `dryRun: true` 表示「将要删除」（不写盘），`false` 表示已经写盘；
 * `removedGroups` / `removedMembers` 只统计受影响的关联关系，不涉及任何会话内容。
 */
export interface SessionGroupPruneReport {
  dryRun: boolean;
  removedGroups: number;
  removedMembers: number;
  groupIds: string[];
}

/** 「修复同步记录」的结果：只摘失效基线，不动会话内容。 */
export interface SessionLinkRepairReport {
  fixedPairs: number;
  remainingGroups: number;
}

export interface SessionGroupDetail extends SessionGroupSummary {
  members: SessionGroupMemberDetail[];
  addTargets: AccountMeta[];
  divergence?: {
    commonMemberIds: string[];
    branches: string[][];
  };
}

export interface SessionGroupPairPreview {
  client: SessionGroupClient;
  variantScope: WbVariant | null;
  groupId: string;
  sourceMemberId: string;
  targetMemberId: string;
  verdict: SessionSyncVerdict;
  availableModes: SessionSyncMode[];
  previewToken: string | null;
  reason: string;
  recordCount: { source: number; target: number; baseline: number | null } | null;
  extraTargetCount: number;
}

/** One read-only plan for making every active copy match a chosen group member. */
export interface SessionGroupUnifyPlan {
  client: SessionGroupClient;
  groupId: string;
  sourceMemberId: string;
  sourceName: string;
  targets: {
    memberId: string;
    accountName: string;
    preview: SessionGroupPairPreview | null;
    error: string | null;
  }[];
}

/** A client-reported current login, matched by stable UID or saved account ID. */
export interface SessionGroupCurrentAccount {
  variant?: WbVariant;
  uid?: string | null;
  accountId?: string | null;
  running?: boolean;
}

/**
 * 「跨组安全批量同步」的跳过项（`skipped` / `skippedGroups` 共用一套判定口径）。
 *
 * 跨组汇总后每条都带 `groupId`；`targetMemberId` 只在「单个副本复核后不再快进」时出现
 * （整组跳过用 `reasonCode` 说明原因，没有目标成员）。
 */
export interface SessionGroupAllSafeSkippedItem {
  groupId: string;
  targetMemberId?: string;
  status?: "skipped";
  verdict?: SessionSyncVerdict | null;
  /** `detailFailed` / `noSafeSource` / `noBehind`（整组）/ `previewFailed` / `recheckNotFastForward`（单目标）。 */
  reasonCode: string;
  message: string;
}

/**
 * 跨组安全批量同步报告（issue #231）。
 *
 * `groups` 为本次涉及的组与目标数，`skippedGroups` 为整组跳过的原因；`synced` / `skipped` /
 * `errors` 是跨组汇总，条目内一律带 `groupId` 便于回溯。编辑器生命周期由后端统一收口：
 * 全程只关 / 开一次宿主，`restartedEditor` 表示本次确实由工具关闭并重开成功。
 */
export interface SessionGroupAllSafeReport {
  client: SessionGroupClient;
  variantScope: WbVariant | null;
  groups: { groupId: string; title: string; targetCount: number }[];
  skippedGroups: { groupId: string; title: string; reasonCode: string; message: string }[];
  synced: SessionSyncResultItem[];
  skipped: SessionGroupAllSafeSkippedItem[];
  errors: { groupId?: string; error: string }[];
  needsRecovery: boolean;
  temporaryFiles: TemporaryFileInfo[];
  restartedEditor?: boolean;
  /** 写入已完成但宿主未能自动重新打开（无 `errors` 数组时用它兜底）。 */
  editorError?: string;
}

export interface SessionGroupActionReport {
  client: SessionGroupClient;
  groupId: string;
  sourceMemberId?: string;
  targetMemberId?: string;
  synced: SessionSyncResultItem[];
  skipped: SessionSyncSkippedItem[];
  errors: { groupId?: string; error: string }[];
  needsRecovery?: boolean;
  temporaryFiles?: TemporaryFileInfo[];
  restartedVariants?: WbVariant[];
  /** 插件侧：本次由 workbuddy-shift 关闭并成功重开了 VS Code。 */
  restartedEditor?: boolean;
  /** 插件侧：写入已完成但 VS Code 未能自动重新打开（无 `errors` 数组的入口用它兜底）。 */
  editorError?: string;
}

/** 一条未完成的会话写入（设置页「未完成的写入」）。 */
export interface PendingSessionWrite {
  operationId: string;
  /** `sync`（同步）或 `copy`（复制）。 */
  kind: string;
  targetSessionId: string;
  /** 目标会话标题；会话行已不存在时为 `null`。 */
  title: string | null;
  variant: WbVariant;
  updatedAt: number;
  lastError: string | null;
  /** 是否可「结束这次写入」：复制的中断记录牵涉新建的会话行，不提供。 */
  discardable: boolean;
}

/** 「结束这次写入」的结果。 */
export interface DiscardedSessionWrite {
  operationId: string;
  /** 是否保留了备份（`true` 时维护入口会继续把这条备份列为待确认）。 */
  backupKept: boolean;
  /** 结束后的状态说明，可直接展示。 */
  note: string;
}

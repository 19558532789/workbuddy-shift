/**
 * 存储管理（T3）的返回结构。
 *
 * 与 `wb_shift_core::modules::storage` 的 JSON 逐字段对齐；分类 / 会话 / 回收站
 * 都带真实字节数与文件数，页面只做展示与排序，不自行估算。
 */

import type { WbVariant } from "./account";

export type StorageCategoryGroup = "tool" | "client";

export interface StorageRoot {
  id: string;
  label: string;
  path: string;
  exists: boolean;
  bytes?: number;
  files?: number;
}

export interface StorageCategory {
  id: string;
  group: StorageCategoryGroup;
  label: string;
  path: string;
  bytes: number;
  files: number;
  /** 可删除单元数（目录 / 文件个数）。 */
  units: number;
  deletable: boolean;
  note: string;
  protected: string | null;
}

/** 扫描各阶段耗时（毫秒），用于诊断与「改前 / 改后」对照。 */
export interface StorageTimings {
  totalMs: number;
  catalogMs: number;
  sessionsMs: number;
  trashMs: number;
  /** 客户端进程探测耗时（Windows 上数百毫秒，与扫描无关）。 */
  probeMs?: number;
}

export interface StorageScan {
  generatedAt: number;
  variant: string;
  cached: boolean;
  roots: StorageRoot[];
  totals: { bytes: number; files: number };
  categories: StorageCategory[];
  sessions: {
    counts: {
      live: number;
      softDeleted: number;
      orphan: number;
      redundant: number;
      present: number;
      partial: number;
      bodyMissing: number;
      /**
       * `rowStatus === "softDeleted"` 的资产包体积之和（只累加存在的子项）。
       *
       * 「软删除条数」≠「可释放空间」：实测 109 条软删除里 108 条只剩数据库行，
       * 页面提示必须按体积说话，不按条数吓人。
       */
      softDeletedBytes: number;
      /** `softDeleted && files > 0` 的条数，即「有残留、可清理」的会话数。 */
      softDeletedWithFiles: number;
    };
    bytes: number;
    files: number;
  };
  trash: { entries: number; bytes: number; files: number };
  clientRunning: boolean;
  /** 受保护大目录还在后台计量：`totals` / 客户端卡是**部分和**，必须标注。 */
  protectedPending?: boolean;
  /** 后台补算是否正在运行（诊断用）。 */
  protectedFilling?: boolean;
  timings?: StorageTimings;
  warnings: string[];
}

export type StorageEntryKind =
  | "body"
  | "sidecar"
  | "artifact-index"
  | "file-history"
  | "changes-index"
  | "changes-detail";

export interface StorageSessionEntry {
  kind: StorageEntryKind;
  label: string;
  path: string;
  bytes: number;
  files: number;
  exists: boolean;
  /**
   * 子项最后修改时间（毫秒）。
   *
   * 必填：契约 5.1 的 `paths[].mtimeMs` 直接取它做指纹比对（后端严格比对
   * `given == 磁盘 mtime`），缺失即等于「每条路径都会被判 fingerprint-mismatch」。
   * 不存在的子项也给值（扫描时的观测值或 0），避免「有没有这个字段」再被当作缺省语义。
   */
  mtimeMs: number;
}

/** 行指纹（5.3 契约）：删除行前后端据此复核 `updated_at` / `deleted_at`，防止误删已变更的行。 */
export interface StorageRowGuard {
  updatedAt: number;
  deletedAt: number;
}

export interface StorageSession {
  id: string;
  uid: string;
  title: string;
  cwd: string;
  updatedAt: number;
  variant: string;
  /** `live` / `softDeleted` / `none`。 */
  rowStatus: "live" | "softDeleted" | "none";
  /** `present` / `partial` / `bodyMissing` / `orphan`。 */
  presence: "present" | "partial" | "bodyMissing" | "orphan";
  redundant: boolean;
  groupId: string | null;
  liveCopies: number;
  bytes: number;
  files: number;
  entries: StorageSessionEntry[];
  /** 行指纹（5.3）：后端尚未回传时缺省，前端构建 `sessionPaths` target 时回退到 `{ updatedAt, deletedAt: 0 }`。 */
  rowGuard?: StorageRowGuard;
}

export interface StorageSessionsPayload {
  variant: string;
  /** 复用服务端快照（同一 TTL 内会话树只走一遍）。 */
  cached?: boolean;
  clientRunning: boolean;
  /**
   * 「一键清理冗余副本」实际会删掉的条数（Σ(每组每账号存活数-1)，每组留最新一条）。
   *
   * 由服务端算，与 `redundantAll` 的取舍同源：按钮上的数字必须等于点下去真正删掉的条数，
   * 前端不自己数（自己数会和「软删成员算不算」的口径打架）。
   */
  redundantCleanable: number;
  sessions: StorageSession[];
}

/** 按已知路径 + 指纹清理的子项条目（5.1 契约）。 */
export interface StorageSessionPathTarget {
  kind: StorageEntryKind;
  path: string;
  bytes: number;
  files: number;
  mtimeMs: number;
}

/** 清理目标：分类 / 会话子项 / 冗余副本（单组或一键全部）/ 按路径指纹清理整条会话。 */
export type StorageCleanTarget =
  | { kind: "category"; id: string }
  | { kind: "session"; id: string; entries?: StorageEntryKind[]; deleteRow?: boolean }
  | { kind: "redundant"; groupId: string; keepSessionId?: string }
  /** 一键清理：所有「同组同账号多份」的副本，每组每账号保留最新一条（跨账号副本不删）。 */
  | { kind: "redundantAll" }
  /**
   * R7-05 批量清理：整条会话按路径 + 指纹一次提交；`deleteRow` 决定是否同时删数据库行，
   * `rowGuard` 是行指纹，`paths` 只列实际存在的子项。
   */
  | {
      kind: "sessionPaths";
      id: string;
      variant?: WbVariant;
      deleteRow: boolean;
      rowGuard?: StorageRowGuard;
      paths: StorageSessionPathTarget[];
    };

export interface StorageCleanPlanItem {
  path: string;
  category: string;
  sessionId: string | null;
  bytes: number;
  files: number;
  exists: boolean;
}

export interface StorageCleanPlan {
  dryRun: true;
  items: StorageCleanPlanItem[];
  rows: { sessionId: string; title: string; variant: string; rowStatus: string }[];
  labels: string[];
  bytes: number;
  files: number;
  warnings: string[];
  /** 面向用户的一句话说明（一键清理冗余副本讲清「删几条、保留哪条」）。 */
  note?: string | null;
}

/**
 * 被跳过的项（5.2 契约）：**两种形状**，按 `reason` / 判别字段分支，不要假设 `path` 一定存在。
 *
 * - 路径级：`{ path, reason }` —— 形状校验或指纹（bytes/files/mtime）不符；
 * - 行级：`{ sessionId, reason }` —— `row-guard-mismatch` / `row-not-found` /
 *   `row-unavailable`（最后一种带 `detail`，常见于国际版库没有 `sessions` 表）。
 */
export type StorageCleanSkipped =
  | { path: string; reason: string }
  | { sessionId: string; reason: string; detail?: string };

export interface StorageCleanResult {
  dryRun: false;
  trashId: string;
  moved: number;
  deletedRows: number;
  bytes: number;
  files: number;
  failures: { path?: string; sessionId?: string; error: string }[];
  warnings: string[];
  labels: string[];
  /** 与计划里同一条说明：删了几条重复副本、按什么规则保留。 */
  note?: string | null;
  manifest: string;
  /** 5.2 契约：真正删掉数据库行的会话 id，前端据此精确摘行。 */
  sessionIds: string[];
  /** 5.2 契约：文件被移走的会话 id，前端据此更新子项存在性。 */
  movedSessionIds: string[];
  /** 5.2 契约：形状 / 指纹校验未过的项（路径级与行级两种形状，见 `StorageCleanSkipped`）。 */
  skipped: StorageCleanSkipped[];
  /** 5.2 契约：备份去重命中时复用的既有备份路径；未命中为 `null`。 */
  reusedBackup: string | null;
}

export interface StorageTrashItem {
  rootId: string;
  originalPath: string;
  bytes: number;
  files: number;
  mtime: number;
  category: string;
  sessionId: string | null;
  kind: string;
  result: string;
  state: "restorable" | "conflict" | "missing";
}

export interface StorageTrashEntry {
  id: string;
  createdAt: number;
  bytes: number;
  files: number;
  rows: number;
  dbBackups: string[];
  items: StorageTrashItem[];
}

export interface StorageTrashPayload {
  entries: StorageTrashEntry[];
  problems: string[];
  bytes: number;
  files: number;
  cached?: boolean;
  timings?: StorageTimings;
}

export interface StorageRestoreResult {
  id: string;
  restoredFiles: number;
  restoredRows: number;
  failures: { path?: string; row?: unknown; error: string }[];
  purged: boolean;
}

export interface StorageRevalidateItem {
  target: string;
  exists: boolean;
  presence?: string;
  rowStatus?: string;
  bytes: number;
  files: number;
  deletable?: boolean;
  entries?: { kind: string; exists: boolean; bytes: number }[];
}

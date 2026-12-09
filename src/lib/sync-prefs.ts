import {
  booleanPreference,
  readPreference,
  usePersistedPreference,
  writePreference,
} from "@/lib/persisted-preference";

/**
 * 切换账号时默认勾选归档同步的偏好设置（Issue #165）。
 *
 * 语义：
 * - 开启后，切换账号时会预先勾选可仅同步归档状态的关联会话，保留正文。
 *   用户仍可随时取消勾选，确认切换后才执行；正文快进和覆盖沿用原有规则。
 * - 默认值：关闭（防误操作）。
 *
 * 持久化在 localStorage，键名 `workbuddy-shift.sync.default-archive`，值 `"1"` 为开，其余（`"0"`、缺省或异常）均视为关闭。
 */
const DEFAULT_ARCHIVE_SYNC_PREFERENCE = booleanPreference(
  "workbuddy-shift.sync.default-archive",
  "workbuddy-shift:sync-prefs-changed",
  false,
);

export function isDefaultArchiveSyncEnabled(): boolean {
  return readPreference(DEFAULT_ARCHIVE_SYNC_PREFERENCE);
}

export function setDefaultArchiveSyncEnabled(enabled: boolean): void {
  writePreference(DEFAULT_ARCHIVE_SYNC_PREFERENCE, enabled);
}

export function useDefaultArchiveSyncEnabled(): boolean {
  return usePersistedPreference(DEFAULT_ARCHIVE_SYNC_PREFERENCE);
}

/**
 * 切号弹窗「关联会话」上次勾选的组记忆（ISS-11-C）。
 *
 * 语义：
 * - 按「目标账号 + 档位」分组记录最近一次勾选的 `groupId` 列表；下次打开同一目标账号时默认恢复。
 * - 只存 `groupId`，**不存** `previewToken`：每次预览都会重新发凭据，旧 token 不可复用；
 *   恢复勾选后仍由当前预览的凭据组装提交（见 `buildSelections`）。
 * - 上次勾过、本次预览已不存在的组自动剔除；剔除数量由调用方在摘要里说明。
 *
 * 持久化在 localStorage，键名 `workbuddy-shift.sync.remembered.<accountId>.<variant>`，
 * 值为 JSON 字符串数组；损坏 / 不可读时按「没有记忆」处理，不抛错。
 */
const REMEMBERED_KEY_PREFIX = "workbuddy-shift.sync.remembered.";

/** 记忆键：目标账号 + 档位（同一账号跨档位互不污染）。 */
export function rememberedSyncKey(accountId: string, variant: string | undefined): string {
  return `${REMEMBERED_KEY_PREFIX}${accountId}:${variant ?? "all"}`;
}

/** 读取上次勾选的组 id；存储缺失 / 损坏 / 不可读时返回空数组。 */
export function readRememberedSyncGroupIds(accountId: string, variant: string | undefined): string[] {
  if (typeof window === "undefined") return [];
  let raw: string | null;
  try {
    raw = globalThis.localStorage.getItem(rememberedSyncKey(accountId, variant));
  } catch {
    return [];
  }
  if (raw === null) return [];
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter((item): item is string => typeof item === "string");
  } catch {
    return [];
  }
}

/** 写入本次勾选的组 id（去重、保序）；写入失败静默降级：本次会话内状态仍生效，下次不恢复。 */
export function writeRememberedSyncGroupIds(
  accountId: string,
  variant: string | undefined,
  groupIds: readonly string[],
): void {
  if (typeof window === "undefined") return;
  const unique = [...new Set(groupIds)];
  try {
    globalThis.localStorage.setItem(rememberedSyncKey(accountId, variant), JSON.stringify(unique));
  } catch {
    /* 隐私模式 / 存储受限：不影响本次会话内勾选 */
  }
}

/**
 * 用当前预览的组 id 过滤记忆：保留仍存在的组（按记忆原序），算出被剔除的数量。
 *
 * 纯函数，便于单测；`saved` 为上次记忆，`current` 为本次预览的 `groupId` 全集。
 */
export function restoreRememberedGroupIds(
  saved: readonly string[],
  current: readonly string[],
): { kept: string[]; dropped: number } {
  const currentSet = new Set(current);
  const kept = saved.filter((id) => currentSet.has(id));
  return { kept, dropped: saved.length - kept.length };
}

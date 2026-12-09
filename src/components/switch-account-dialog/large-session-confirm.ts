/**
 * 大文件预检确认（ISS-04）：纯逻辑与展示文案，不碰 DOM、不发请求。
 *
 * 后端预检把 ≥1GiB 的会话回 `needsConfirm` 桶；前端在确认框里展示五要素（大小 / 预计耗时 /
 * 预计内存峰值 / 需要磁盘 / 中断后果），用户确认后随重试请求带 `confirmLargeSessions: true`
 * 重新进入复制 / 同步路径。取消则不发任何请求。
 *
 * 文案里不出现环境变量名（后端预检阈值来自配置，前端不暴露开关标识）。
 */

import type { NeedsConfirmItem } from "@/lib/types";

/** >2GiB 额外警示阈值（与后端 `PREFLIGHT_WARN_BYTES` 同档：2 × 1024³）。 */
export const LARGE_WARN_BYTES = 2 * 1024 * 1024 * 1024;

/** 五要素里一行「标签 + 展示值」。 */
export interface LargeSessionRow {
  label: string;
  value: string;
}

/** 从复制 / 同步 / 组同步回执里取出待确认项；缺字段或空数组一律回空数组。 */
export function needsConfirmOf(
  report: { needsConfirm?: NeedsConfirmItem[] } | null | undefined,
): NeedsConfirmItem[] {
  return Array.isArray(report?.needsConfirm) ? report.needsConfirm : [];
}

/** 字节数 → 人类可读文案（前端只做展示，判定阈值始终以后端为准）。 */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(value >= 100 || Number.isInteger(value) ? 0 : 1)} ${units[unit]}`;
}

/** 是否超过 2GiB：超过才在五要素之外附「分钟级耗时、中断残留临时文件」警示。 */
export function isOverTwoGibibytes(item: NeedsConfirmItem): boolean {
  return item.sizeBytes > LARGE_WARN_BYTES;
}

/** 五要素展示行（顺序固定：大小 → 预计耗时 → 预计内存峰值 → 需要磁盘 → 中断后果）。 */
export function describeLargeSession(item: NeedsConfirmItem): LargeSessionRow[] {
  return [
    { label: "会话大小", value: formatBytes(item.sizeBytes) },
    { label: "预计耗时", value: item.estTime || "未知" },
    { label: "预计内存峰值", value: formatBytes(item.estMemPeakBytes) },
    { label: "需要磁盘空间", value: formatBytes(item.diskNeededBytes) },
    { label: "中断后果", value: item.interruptRisk || "未知" },
  ];
}

/**
 * >2GiB 额外警示文案：分钟级耗时；中断会在数据目录留下 `*.tmp-<uuid>` 临时文件，
 * 下次写入前需由恢复流程清理。是否超过阈值由 `isOverTwoGibibytes` 判定。
 */
export function overTwoGibWarning(): string {
  return "体积超过 2GiB：本次可能需要分钟级耗时；若中途中断，会在数据目录留下 " +
    "`*.tmp-<uuid>` 临时文件，需等下次写入的恢复流程清理。";
}

/**
 * 后端预检自带的额外警示（如「临时文件」「分钟级」）；逐条去重展示。
 * 前端不新增判定，只回显后端给出的条目。
 */
export function backendWarnings(item: { warnings?: string[] | undefined }): string[] {
  return Array.isArray(item.warnings)
    ? item.warnings.map((warning) => warning.trim()).filter((warning) => warning !== "")
    : [];
}

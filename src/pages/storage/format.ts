/** 存储管理页的展示格式化：字节、时间与状态文案。 */

import type { StorageSession } from "@/lib/types";

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = value >= 100 || unit === 0 ? 0 : value >= 10 ? 1 : 2;
  return `${value.toFixed(digits)} ${units[unit]}`;
}

export function formatCount(files: number): string {
  return `${files.toLocaleString("zh-CN")} 个文件`;
}

/**
 * 写入结果提示里的体积（toast 里用）。
 *
 * 与 `formatBytes` 的差别是**小数位按单位固定**：toast 里要的是「刚才删了多少」的一眼量级
 * （`12 KB` / `3.4 MB`），不是列表里的精确对比值。两个函数都存在是因为用途不同，
 * 不要合并成带 `precision` 参数的万能函数。
 */
export function formatCleanSize(bytes: number): string {
  if (bytes >= 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024 / 1024).toFixed(2)} GB`;
  if (bytes >= 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  if (bytes >= 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${bytes} B`;
}

export function formatTime(ms: number | null | undefined): string {
  if (!ms) return "—";
  const date = new Date(ms);
  if (Number.isNaN(date.getTime())) return "—";
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(
    date.getHours(),
  )}:${pad(date.getMinutes())}`;
}

export const PRESENCE_LABELS: Record<string, string> = {
  present: "完整",
  partial: "部分缺失",
  bodyMissing: "正文缺失",
  orphan: "孤儿残留",
};

/**
 * 会话行状态文案（R9-06）。
 *
 * 同一句「软删除」对两种完全不同的处境说不清，状态列必须分开写：
 * - 客户端已删除 + 还有文件 →「有残留」，可清（真的占盘）；
 * - 客户端已删除 + 只剩数据库行 →「仅数据库行」，清理没有意义；
 * - 没有数据库行 → 不是「已删除」，而是客户端本来就没有这条会话（纯孤儿残留文件）。
 */
export function rowStatusLabel(status: StorageSession["rowStatus"], files: number): string {
  if (status === "live") return "存活";
  if (status === "none") return "客户端已无此会话 · 仅残留文件";
  // `files` 用资产包合计（不是单个子项），与提示条的 `softDeletedWithFiles` 同口径。
  return files > 0 ? "客户端已删除 · 有残留" : "客户端已删除 · 仅数据库行";
}

/** 状态文案的悬停解释：说明这一条为什么会是现在这个样子。 */
export function rowStatusHint(status: StorageSession["rowStatus"], files: number): string {
  if (status === "live") return "WorkBuddy 数据库里还有这条会话（未删除）";
  if (status === "none") return "任何档位的数据库都没有这条会话，只有残留文件；清理后不会消失于客户端列表";
  return files > 0
    ? "WorkBuddy 里已删除，但盘上还留着正文或索引；清理只删文件，不改变客户端的删除状态"
    : "WorkBuddy 里已删除，盘上也没有留下文件；没有可释放空间";
}

/**
 * 行副标签（R7-07）：把「仅剩数据库行 · 0 B」与「正文缺失」分开标注。
 *
 * 现状两者都落到「正文缺失」文案，0 B 软删行看不出区别。这里只给纯数据库行 / 纯残留
 * 文件两类补充标签；正文缺失仍由状态列的 presence 徽标表达，不重复写。
 */
export function rowSubLabel(session: Pick<StorageSession, "rowStatus" | "files">): string | null {
  if (session.rowStatus === "softDeleted" && session.files === 0) return "仅数据库行 · 0 B";
  if (session.rowStatus === "none") return "仅残留文件";
  return null;
}

/**
 * 资产完整度的语义底色：完整 → success，部分缺失 → warning，
 * 正文缺失 → danger（比「部分缺失」更严重：会话主体已不可用），孤儿残留 → 中性。
 */
export const PRESENCE_TONES: Record<string, string> = {
  present: "border-success-border bg-success-soft text-success",
  partial: "border-warning-border bg-warning-soft text-warning",
  bodyMissing: "border-danger-border bg-danger-soft text-danger",
  orphan: "border-slate-400/40 bg-slate-400/10 text-slate-600",
};

/**
 * 总览页「最近一次手动 / 后台续期」（R14 T01）。
 *
 * 数据源是 `refresh-audit.jsonl` 的只读聚合，**不是**账号库字段：账号库只记「最后一次
 * 成功续期是什么时候」，分不出是手动点的还是后台跑的。两条记录都可能为 `null`：
 *
 * - 审计文件缺失 / 损坏 / 为空 → 整个数组为空（前端显示「无记录」，不得写成「从未」）；
 * - 审计文件被 500 行环形裁剪 → 该账号仍在数组里，两个字段为 `null`。
 */

/** 受控枚举原样透传；前端按前缀分组（成功 / 失败 / 跳过）再显示中文。 */
export type RefreshActivityOutcome =
  | "refreshed"
  | "revoked"
  | "temporary"
  | "persist_failed"
  | "skipped_lock"
  | "skipped_envelope"
  | "gateway_rejected"
  | (string & {});

export interface RefreshActivityEntry {
  /** 审计行写入时刻（epoch 毫秒）。 */
  at: number;
  outcome: RefreshActivityOutcome;
  /** 给用户看的原因；`refreshed` 为 `null`。 */
  reason: string | null;
}

export interface RefreshActivityAccount {
  accountId: string;
  lastManual: RefreshActivityEntry | null;
  lastAuto: RefreshActivityEntry | null;
}

export interface RefreshActivitySnapshot {
  accounts: RefreshActivityAccount[];
}

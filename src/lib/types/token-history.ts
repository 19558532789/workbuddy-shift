/**
 * 「已删除会话的统计」（R9-01）在宿主侧的回包类型。
 *
 * 形状由 core 的 `token_stats::history_settings` 唯一提供，两个宿主（Tauri command /
 * axum handler）都只是转发，因此前端只需要一份定义。
 *
 * 单独成文件而不是塞进 `stats.ts`：Token 统计的**扫描口径**（来源、聚合、覆盖区间）与
 * **保留策略**（本机历史库开关、清空）改动理由不同，混在一个文件里会让任一侧的 diff
 * 都碰到另一侧的上下文；`stats.ts` 已接近 500 行的手写源码上限。
 */

/**
 * 历史库概况：只有计数与文件体积，**不含任何会话内容**。
 *
 * - `sessions`：库里的会话总数（含仍存活与已删除）；
 * - `deletedSessions`：其中被标记删除的（= 清空按钮能删掉的条数）；
 * - `bytes`：`token_history.db` 文件大小（不含 `-wal` / `-shm`）。
 */
export interface TokenHistoryStatus {
  sessions: number;
  deletedSessions: number;
  bytes: number;
}

/**
 * 「已删除会话的统计」设置项，与 core `token_history_settings::settings()` 逐字段同形。
 *
 * - `keepDeleted`：是否保留已删除会话的统计（出厂 `true`；关闭后不再新增删除标记，
 *   已有历史也不参与合并，但仍留在本机直到手动清空）；
 * - `defaults`：出厂默认值，与其它配置同构，供设置页判断「是否已偏离默认」；
 * - `status`：历史库概况。
 */
export interface TokenHistoryConfig {
  keepDeleted: boolean;
  defaults?: { keepDeleted?: boolean };
  status?: TokenHistoryStatus;
}

/** 清空已删除历史的回包：最新设置项 + `removed`（本次删掉的会话条数）。 */
export interface TokenHistoryClearResult extends TokenHistoryConfig {
  removed: number;
}

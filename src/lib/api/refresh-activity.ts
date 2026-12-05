/**
 * 总览页「最近一次手动 / 后台续期」（R14 T01）。
 *
 * 只读：桌面端走 `invoke("get_refresh_activity")`，WebUI 走 `GET /api/refresh-activity`。
 * 两个宿主回同一个 core 结构，前端不在这里做字段补全。
 */

import { call } from "./core";
import type { RefreshActivitySnapshot } from "../types";

/**
 * 每个账号最近一次手动（`trigger=manual`）与后台（`trigger=keepalive`）续期。
 *
 * 审计文件缺失 / 损坏 / 为空时回 `{ accounts: [] }`：调用方必须把「查不到」显示成
 * 「无记录」，不能显示成「从未续期」。
 */
export function getRefreshActivity(): Promise<RefreshActivitySnapshot> {
  return call("get_refresh_activity");
}

/**
 * 总览页的偏好持久化（R14 T02）。
 *
 * 只持久化**排序方式**（规格 §6：「选择持久化到既有偏好存储」）。筛选与组折叠刻意不持久化：
 *
 * - 筛选是一次性的浏览意图（下次打开多半还是想看全部）；
 * - 组折叠状态见规格 §6「折叠状态不持久化」——存下来会让用户下次打开看不到正常账号，
 *   以为账号丢了。
 *
 * 存储走 `lib/persisted-preference`（与积分明细页 / 分页大小同一套实现）：损坏值回退缺省、
 * 隐私模式下静默降级，不需要这里另写 try/catch。
 */

import type { PersistedPreferenceOptions } from "@/lib/persisted-preference";
import {
  DEFAULT_OVERVIEW_SORT,
  OVERVIEW_SORT_KEYS,
  type OverviewSortKey,
} from "./overview-sort";

/** 排序偏好：键名带产品前缀，与其它页面的偏好键不冲突。 */
export const OverviewSortPreference: PersistedPreferenceOptions<OverviewSortKey> = {
  key: "workbuddy-shift.overview-sort",
  fallback: DEFAULT_OVERVIEW_SORT,
  parse: (raw) => (OVERVIEW_SORT_KEYS as readonly string[]).includes(raw) ? (raw as OverviewSortKey) : null,
  serialize: (value) => value,
  eventName: "workbuddy-shift:overview-sort-changed",
};

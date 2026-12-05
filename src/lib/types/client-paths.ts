/**
 * 客户端安装位置（issue #74 / T12）的前端契约。
 *
 * 与 core 的 `process::client_paths_overview()` 逐字对应；字段名是**稳定契约**，
 * 后端加字段必须同时改这里（`src/lib/types/` 是唯一落点，页面只 import 它）。
 *
 * 三条口径先写清楚，避免调用方各猜一套：
 * 1. `manualState` 只有三种值：`unset`（没设过）/ `ok`（指向存在的程序）/
 *    `stale`（设过但已失效——**已静默回退自动检测**，只在设置页标黄）；
 * 2. `resolvedPath` 是**现在打开客户端会用的路径**：手动值可用时就是它，失效时是自动探测的结果；
 * 3. `resolvedSource` 说明这个路径是哪一档来的（`manual` 手动 / `process` 进程 /
 *    `cache` 缓存 / `registry` 注册表 / `shortcut` 快捷方式 / `scan` 目录扫描 /
 *    `auto` 客户端模块自解析）。
 */

/** 四类可指定安装位置的客户端（落盘键名，同时是接口里的 slot 取值）。 */
export type ClientPathSlot = "workbuddyCn" | "workbuddyAi" | "codebuddyIde" | "codebuddyIdeCn";

/** 手动值的状态。 */
export type ClientPathManualState = "unset" | "ok" | "stale";

/** 解析结果的来源档位（设置页「来源：快捷方式」这类标签用）。 */
export type ClientPathSource =
  | "manual"
  | "process"
  | "cache"
  | "registry"
  | "shortcut"
  | "scan"
  | "auto";

/** 设置页「客户端路径」卡里的一行。 */
export interface ClientPathSlotView {
  slot: ClientPathSlot;
  /** 面向用户的名称（后端给，前端不另写一份，避免两处叫法不同）。 */
  label: string;
  /** 该档位认可的 exe 文件名（选择文件时做过滤，也用于「文件名不像」的提示）。 */
  expectedNames: string[];
  /** 用户手动指定的路径；没设过为 `null`。 */
  manualPath: string | null;
  manualState: ClientPathManualState;
  /** `stale` 时的黄条文案（后端是唯一来源）。 */
  manualMessage: string | null;
  /** 当前实际使用的路径；自动探测也找不到时为 `null`。 */
  resolvedPath: string | null;
  resolvedSource: ClientPathSource | null;
}

/** `GET /api/client-paths` 的响应。 */
export interface ClientPathsOverview {
  slots: ClientPathSlotView[];
}

/**
 * `POST /api/client-paths` 的响应。
 *
 * `saved: false` 只出现在 `needsConfirm: true` 时：文件名不像该客户端的程序，
 * 后端**没有写盘**，前端二次确认后带 `force: true` 重发。
 */
export interface SaveClientPathResult {
  saved: boolean;
  slot: ClientPathSlot;
  /** 校验结论（`ok` / `nameMismatch`）。 */
  verdict?: string;
  /** 已写盘的路径（`saved: true` 时有）。 */
  path?: string;
  /** 文件名不匹配时的确认文案（含「仍要使用吗？」）。 */
  message?: string;
  needsConfirm?: boolean;
}

/** `POST /api/client-paths/reset` 的响应。 */
export interface ResetClientPathResult {
  saved: boolean;
  slot: ClientPathSlot;
  reset?: boolean;
}

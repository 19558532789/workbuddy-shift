/**
 * 客户端安装位置（issue #74 / T12）：读取 / 手动指定 / 恢复自动检测。
 *
 * 三条都走双通道（桌面 invoke、WebUI fetch），命令名与 HTTP 路由由
 * `scripts/check-command-routes.mjs` 校验（命令名 = `ROUTES` 的 key）。
 */
import type {
  ClientPathSlot,
  ClientPathsOverview,
  ResetClientPathResult,
  SaveClientPathResult,
} from "../types";
import { call } from "./core";

/** 四类客户端的手动路径、手动状态与当前实际解析结果。 */
export function getClientPaths(): Promise<ClientPathsOverview> {
  return call("get_client_paths");
}

/**
 * 保存一个手动路径。
 *
 * `force = false` 时，文件名不像该客户端程序的路径**不会写盘**，返回
 * `{ saved: false, needsConfirm: true, message }`：调用方须弹二次确认，确认后带 `force = true` 重发。
 * 硬错误（相对路径 / 不存在 / 是目录）会 reject，`asError` 取出的是可直接展示的中文说明。
 */
export function saveClientPath(
  slot: ClientPathSlot,
  path: string,
  force = false,
): Promise<SaveClientPathResult> {
  return call("save_client_path", { slot, path, force });
}

/** 恢复自动检测：清掉该客户端的手动路径，立即回到探测链。 */
export function resetClientPath(slot: ClientPathSlot): Promise<ResetClientPathResult> {
  return call("reset_client_path", { slot });
}

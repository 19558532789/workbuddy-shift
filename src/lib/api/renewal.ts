/**
 * 续期主机 / 只读副机与账号所有权（CONTRACT-V2-FROZEN 第 4 节）。
 *
 * 三个宿主同源：桌面端 `invoke` 调 Tauri command，WebUI 按 `ROUTES` 走同源 HTTP
 * （`GET/POST /api/renewal-policy`、`GET /api/renewal-ownership`、
 * `POST /api/renewal-ownership/claim`）。四个命令名、路径、DTO 在三处逐字一致，
 * 由 `scripts/check-command-routes.mjs` 与 `scripts/check-api-contract.mjs` 门禁。
 */

import { call } from "./core";
import type {
  RenewalHandoffResult,
  RenewalOwnershipSnapshot,
  RenewalPolicy,
  RenewalRole,
} from "../types";

/**
 * 读取本机设备角色（主机 / 只读副机）与出厂默认值。
 *
 * 只读：文件缺失时后端回 `role: "primary"` + `roleSource` 说明来源，前端不得自行兜底。
 */
export function getRenewalPolicy(): Promise<RenewalPolicy> {
  return call("get_renewal_policy");
}

/**
 * 保存本机设备角色并回读。
 *
 * 只提交 `role` 一个白名单键（契约 1.1：保存只接受 role）；回包就是保存后的回读值，
 * 界面必须采用它，不能用本地选中的值冒充已生效值。
 */
export function saveRenewalPolicy(role: RenewalRole): Promise<RenewalPolicy> {
  return call("save_renewal_policy", { role });
}

/**
 * 读取所有账号的凭据所有权与代次快照（只读）。
 *
 * `accounts[].allowed` 是后端闸门结论：按钮是否禁用、给什么恢复步骤都从这里取，
 * 再叠加设备角色（readonly 时全部禁止），不允许前端按账号字段另行推断。
 */
export function getRenewalOwnership(): Promise<RenewalOwnershipSnapshot> {
  return call("get_renewal_ownership");
}

/**
 * 对本机已退出官方客户端、且 live 明文可验证的账号执行一次「安全交接」。
 *
 * 只允许续期主机；envelope / 无法验证时代由后端拒绝并给出 OAuth 步骤。回包细节不作为
 * 展示依据：调用方在成功或失败后都重读 `getRenewalOwnership()`，以后端状态为准。
 */
export function claimRenewalHandoff(accountId: string): Promise<RenewalHandoffResult> {
  return call("claim_renewal_handoff", { accountId });
}

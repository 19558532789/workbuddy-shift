import type { CredentialConfig, CredentialSaveOptions } from "../types/credential";
import { call } from "./core";

/**
 * 读取 R6-06 的凭据设置（只读 / 写解密开关 + 平台探测结论 + 出厂默认值）。
 *
 * 回包里没有任何令牌或路径：解密能力**不经**这两个命令暴露，见后端模块注释。
 */
export function getCredentialConfig(): Promise<CredentialConfig> {
  return call("get_credential_config");
}

/**
 * 保存凭据设置，可选顺带探测一次本机客户端解密能力。
 *
 * 只提交开关位：后端会忽略提交里的 `platformProbe`（探测结论只能由闸门写），
 * 只读关闭时也会把写开关一并归一成关闭 —— 因此调用方应当用回读值刷新界面，
 * 不要拿自己提交的对象当权威状态。
 *
 * `options.probeNow = true` 是 R9-05 的「立即检测」：命令名与路径都不变，只是让这一次
 * 保存多做一次探测；回读值里带 `platformProbe` / `platformProbeVersion`，调用方据此
 * 展示结论。探测失败**不影响**保存结果（开关已经落盘）。
 *
 * `options.variant` 决定探测哪个客户端。缺省时不带该参数（保持改造前的请求体形状，
 * 后端按国内版处理），只有调用方明确知道当前档位时才传。
 */
export function saveCredentialConfig(
  config: CredentialConfig,
  options: CredentialSaveOptions = {},
): Promise<CredentialConfig> {
  const args: Record<string, unknown> = { config };
  // 只在实际需要时才多带字段：缺省请求体与改造前逐字一致，老脚本/老调用方行为不变。
  if (options.probeNow === true) args.probeNow = true;
  if (options.variant) args.variant = options.variant;
  return call("save_credential_config", args);
}

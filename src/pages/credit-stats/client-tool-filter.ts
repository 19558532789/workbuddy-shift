import { toolViewVisible, type ToolId } from "@/lib/supported-tools";

import type { ClientViewOption, CreditClientKey } from "./data";

/**
 * 积分页「客户端」筛选键 → 设置页「支持工具」开关。
 *
 * 「全部 / 未知」不属于任何客户端，永远保留：未知是明细里 `client` 缺失的行，
 * 跟开关无关，去掉会让「全部」与各客户端条目之和对不上。
 *
 * WorkBuddy 不在表里（见 `WORKBUDDY_TOOLS`）：官方明细与账本里的 `client` 只有
 * `WorkBuddy` 一个值，分不出国内版 / 国际版（档位由账号决定，另有「档位」筛选），
 * 所以两档都**显式关闭**才隐藏这一项，任一档开着就保留。
 */
const CLIENT_TOOL: Partial<Record<CreditClientKey, ToolId>> = {
  vscode: "vscodeExt",
  jetbrains: "jetbrains",
  ide: "codebuddyIde",
  cli: "codebuddyCli",
};

/** WorkBuddy 一个筛选项对应两个开关（国内版 / 国际版）。 */
const WORKBUDDY_TOOLS: ToolId[] = ["workbuddy", "workbuddyAi"];

/**
 * 某个客户端筛选项是否保留。
 *
 * 判定口径与关联会话 / Token 统计一致：只有用户**显式关闭**才移除——`defaultEnabled:false`
 * 的 JetBrains 只是入口默认不出现，它的积分明细照常可筛。
 */
export function clientFilterVisible(
  disables: Partial<Record<ToolId, boolean>> | undefined,
  key: CreditClientKey,
): boolean {
  if (key === "workbuddy") return WORKBUDDY_TOOLS.some((tool) => toolViewVisible(disables, tool));
  const tool = CLIENT_TOOL[key];
  return tool === undefined || toolViewVisible(disables, tool);
}

/** 按开关过滤客户端筛选项；顺序与入参一致（`data.ts` 已定好固定顺序）。 */
export function filterClientOptionsByTools(
  options: ClientViewOption[],
  disables: Partial<Record<ToolId, boolean>> | undefined,
): ClientViewOption[] {
  return options.filter((option) => clientFilterVisible(disables, option.key));
}

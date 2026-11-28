import { toolViewVisible, type ToolId } from "@/lib/supported-tools";

import type { SourceKey } from "./data";

/**
 * Token 统计的来源标签与「支持工具」开关的映射。
 *
 * 这里只放**纯数据 + 纯函数**（图标留在 `index.tsx`）：标签文案与开关映射要被单测直接
 * 断言，放在页面组件文件里会把 Radix / store 一整套拽进 node 环境的测试。
 *
 * 过滤口径只有一条——用户在设置页**显式关闭**（localStorage 写了 `"0"`）的客户端，
 * 它的来源标签不再列出。判定不能换成 `isToolEnabled`：JetBrains 默认关闭只是入口灰度，
 * 它的历史 Token 数据仍要能看，否则默认安装下这一栏会凭空消失。
 *
 * WorkBuddy 国内版 / 国际版是两个独立开关（`workbuddy` / `workbuddyAi`），与两个来源
 * 一一对应：关掉国内版只隐藏国内版来源，国际版的 Token 数据照旧。
 */
export const SOURCE_TOOL: Record<SourceKey, ToolId> = {
  workbuddy: "workbuddy",
  "workbuddy-ai": "workbuddyAi",
  "codebuddy-cli": "codebuddyCli",
  "vscode-ext": "vscodeExt",
  jetbrains: "jetbrains",
  "codebuddy-ide": "codebuddyIde",
};

/** 一个来源标签：key 与 `TokenStatsSource["source"]` 同域，label 是页面文案。 */
export type SourceTab = { key: SourceKey; label: string };

/** 来源标签顺序与文案（渲染顺序即此顺序）。 */
export const SOURCE_TABS: SourceTab[] = [
  { key: "workbuddy", label: "WorkBuddy" },
  { key: "workbuddy-ai", label: "WorkBuddy 国际版" },
  { key: "codebuddy-cli", label: "CodeBuddy CLI" },
  { key: "vscode-ext", label: "VS Code 插件" },
  { key: "jetbrains", label: "JetBrains 插件" },
  { key: "codebuddy-ide", label: "CodeBuddy IDE" },
];

/**
 * 允许展示的来源：显式关闭的客户端整条去掉；全部关闭时返回空数组，
 * 由页面渲染「未启用任何客户端」的空态（不硬留一个标签，否则会切到一个没有入口的视图）。
 */
export function visibleSources(
  disables: Partial<Record<ToolId, boolean>> | undefined,
): SourceTab[] {
  return SOURCE_TABS.filter((item) => toolViewVisible(disables, SOURCE_TOOL[item.key]));
}

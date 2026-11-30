import { useEffect, useState } from "react";

import {
  parseStoredBoolean,
  subscribePreferenceChanges,
  writePreference,
  type PersistedPreferenceOptions,
} from "@/lib/persisted-preference";

/**
 * 「支持工具」开关：控制各客户端在界面上的一切呈现。
 *
 * 语义（与设置页文案一致）：
 * - 关闭某工具 = **入口、轮询、数据视图一并隐藏**：账号卡片按钮与页顶状态徽标不渲染，
 *   相关状态轮询也跳过，关联会话的客户端标签 / Token 统计的来源标签 / 积分统计的
 *   客户端筛选项同样不再列出。**不影响账号库与其它工具**，重新打开即恢复。
 * - 只有**用户显式关闭**（localStorage 里写了 `"0"`）才会隐藏数据视图；
 *   `defaultEnabled: false`（JetBrains 的灰度策略）只是入口默认不出现，历史数据照常展示。
 * - WorkBuddy 按档位拆成两个独立开关：`workbuddy`（国内版）与 `workbuddyAi`
 *   （国际版）；关掉一档不影响另一档的账号卡与页顶徽标。数据视图只要任一档开启就保留
 *   （国内版 / 国际版共用一列会话、一个积分客户端键，官方明细的 `client` 不分档位）。
 * - 默认值：现有的各个端默认开启；JetBrains 端默认关闭（作者要求的灰度策略）。
 *
 * 持久化在 localStorage（与 `workbuddy-shift.compact` / `workbuddy-shift.theme` 同风格），
 * 键名 `workbuddy-shift.tools.<id>`，值 `"1"` / `"0"`；键缺失或值不是 `"0"`/`"1"`
 * （损坏）视为无有效记录，按 `defaultEnabled` 兜底。
 */
export type ToolId = "workbuddy" | "workbuddyAi" | "codebuddyIde" | "codebuddyCli" | "vscodeExt" | "jetbrains";

export interface ToolDef {
  id: ToolId;
  /** 设置页开关标题。 */
  label: string;
  /** 设置页说明文案。 */
  description: string;
  /** 未显式配置时的默认状态。 */
  defaultEnabled: boolean;
}

export const SUPPORTED_TOOLS: ToolDef[] = [
  {
    id: "workbuddy",
    label: "WorkBuddy 国内版",
    description: "WorkBuddy 桌面客户端（国内版档位）账号切换与会话复制",
    defaultEnabled: true,
  },
  {
    id: "workbuddyAi",
    label: "WorkBuddy 国际版",
    description: "WorkBuddy 桌面客户端（国际版档位）账号切换与会话复制",
    defaultEnabled: true,
  },
  {
    id: "codebuddyIde",
    label: "CodeBuddy IDE",
    description: "CodeBuddy IDE 桌面客户端（国内版 / 国际版）账号切换",
    defaultEnabled: true,
  },
  {
    id: "codebuddyCli",
    label: "CodeBuddy CLI",
    description: "CodeBuddy CLI 默认账号与自动轮换",
    defaultEnabled: true,
  },
  {
    id: "vscodeExt",
    label: "VS Code CodeBuddy 插件",
    description: "VS Code 内 CodeBuddy 插件账号切换与会话复制",
    defaultEnabled: true,
  },
  {
    id: "jetbrains",
    label: "JetBrains IDE 插件（IDE 全家桶 / Android Studio）",
    description:
      "IntelliJ IDEA / PyCharm / GoLand / WebStorm / CLion 等 JetBrains 系 IDE 与 Android Studio 内 CodeBuddy 插件账号切换",
    defaultEnabled: false,
  },
];

/** 同页面内的变更通知（storage 事件只在其它标签页触发）。 */
const TOOLS_CHANGED_EVENT = "workbuddy-shift:tools-changed";

/** 存储键名：设置页开关与迁移判定共用这一份，避免拼串散落。 */
function toolStorageKey(id: ToolId): string {
  return `workbuddy-shift.tools.${id}`;
}

/** 读取原始存储值；存储不可用（隐私模式等）时返回 `null`，与「键缺失」同处理。 */
function readStoredRaw(id: ToolId): string | null {
  if (typeof window === "undefined") return null;
  try {
    return localStorage.getItem(toolStorageKey(id));
  } catch {
    return null;
  }
}

/** 某个工具开关解析后的完整状态：入口是否可见 + 是否被用户显式关闭。 */
export interface ToolState {
  enabled: boolean;
  explicitDisabled: boolean;
}

/**
 * 开关统一解析出口：入口判定与数据视图判定共用这一份结果，避免两套口径分叉。
 *
 * - 原始值 `"1"` → 开启；`"0"` → 显式关闭；
 * - 键缺失 / 值损坏（空串、`"true"`、大小写、带空格等）/ 存储不可用 → 视为无有效记录；
 * - `workbuddyAi` 无有效记录时继承旧的单一 `workbuddy` 开关（拆分前那个开关控制的是
 *   整个 WorkBuddy 工具）；其余工具回退到 `defaultEnabled`，且不算显式关闭。
 */
export function resolveToolState(id: ToolId): ToolState {
  const raw = readStoredRaw(id);
  if (raw === "1") return { enabled: true, explicitDisabled: false };
  if (raw === "0") return { enabled: false, explicitDisabled: true };
  if (id === "workbuddyAi") return resolveToolState("workbuddy");
  const def = SUPPORTED_TOOLS.find((tool) => tool.id === id);
  return { enabled: def?.defaultEnabled ?? true, explicitDisabled: false };
}

/**
 * 构造某个工具开关的持久化选项（写路径用；读取已统一走 `resolveToolState`）。
 *
 * 键缺失 / 非 `"0"`/`"1"` 的损坏值都视为无有效记录，回退默认值，不把损坏值当成关闭。
 */
function buildToolPreference(id: ToolId, fallback: boolean): PersistedPreferenceOptions<boolean> {
  return {
    key: toolStorageKey(id),
    fallback,
    parse: parseStoredBoolean,
    serialize: (enabled: boolean) => (enabled ? "1" : "0"),
    eventName: TOOLS_CHANGED_EVENT,
  };
}

/**
 * 旧版 WorkBuddy 开关（拆分前的唯一开关）当前取值。
 *
 * 迁移口径：`workbuddyAi` 键缺失时回退到这个值——以前把 WorkBuddy 关掉的用户升级后，
 * 国际版入口不应重新出现；`workbuddy` 键同样缺失时（全新安装 / 从未动过开关）仍按
 * `defaultEnabled` 默认开启。
 */
function legacyWorkbuddyEnabled(): boolean {
  return resolveToolState("workbuddy").enabled;
}

/**
 * 把「拆分前的单一 WorkBuddy 开关」固化成两个独立开关。
 *
 * 只做一次：`workbuddyAi` 键缺失时，用当前解析出的值（即旧 `workbuddy` 的已存值）
 * 补写这个键。补写之后两个开关彻底独立——否则用户关掉国内版会改写 `workbuddy` 键，
 * 而国际版仍走回退路径，等于被一起关掉。
 *
 * 迁移发生在用户第一次动 WorkBuddy 任一开关时，而不是读路径上：读保持无副作用。
 */
function migrateWorkbuddySplit(): void {
  if (typeof window === "undefined") return;
  try {
    if (localStorage.getItem(toolStorageKey("workbuddyAi")) !== null) return;
  } catch {
    // 存储不可用（隐私模式等）：无从判断是否已迁移，跳过即可，回退路径仍能工作。
    return;
  }
  const resolved = legacyWorkbuddyEnabled();
  writePreference(buildToolPreference("workbuddyAi", resolved), resolved);
}

function toolPreference(id: ToolId): PersistedPreferenceOptions<boolean> {
  const def = SUPPORTED_TOOLS.find((tool) => tool.id === id);
  return buildToolPreference(id, def?.defaultEnabled ?? true);
}

/**
 * 工具入口是否可见：缺省 / 缺失键视为开启，与 `SUPPORTED_TOOLS` 的默认值一致。
 *
 * 与 `isToolEnabled` 的区别：输入是调用方已订阅的 `enabledTools` 快照，不读 localStorage。
 * 账号卡片的头部与操作区共用这一判定，避免各写一份「!== false」。
 */
export function toolEntryEnabled(
  enabledTools: Partial<Record<ToolId, boolean>> | undefined,
  id: ToolId,
): boolean {
  return enabledTools?.[id] !== false;
}

export function isToolEnabled(id: ToolId): boolean {
  return resolveToolState(id).enabled;
}

/**
 * WorkBuddy 入口开关：国内版与国际版是两个独立开关（`workbuddy` / `workbuddyAi`）。
 *
 * 账号卡片、页顶状态徽标必须按**账号档位**取对应的那个，否则关掉国际版会把国内版入口
 * 一起关掉（或反过来）。关联会话页是例外：它按客户端分组、不按档位，那里任一开关打开
 * 就显示 WorkBuddy 标签（见 `pages/sessions/constants.ts`）。
 */
export function workbuddyEntryEnabled(
  enabledTools: Partial<Record<ToolId, boolean>> | undefined,
  variant: "cn" | "ai" | undefined,
): boolean {
  return toolEntryEnabled(enabledTools, variant === "ai" ? "workbuddyAi" : "workbuddy");
}

export function setToolEnabled(id: ToolId, enabled: boolean): void {
  // 先固化旧开关的迁移结果，再写入本次改动：顺序不能反——回退源就是 `workbuddy` 键，
  // 先写会让国际版读到刚被改过的新值。
  if (id === "workbuddy" || id === "workbuddyAi") migrateWorkbuddySplit();
  writePreference(toolPreference(id), enabled);
}

/**
 * 用户是否**显式关闭**了某个工具。数据视图（关联会话 / Token 统计 / 积分统计）
 * 的过滤只认这一条判定；与入口判定 `isToolEnabled` 同出 `resolveToolState`，
 * 保证「入口隐藏 ⇔ 视图隐藏」。
 *
 * - `defaultEnabled: false`（JetBrains 的灰度策略）**不算关闭**：入口默认不出现，
 *   但它的历史数据仍要能看——否则用户装过 JetBrains 插件却默认看不到任何统计；
 * - 键缺失、值既不是 `"1"` 也不是 `"0"`（损坏）、存储不可用（隐私模式）一律不算关闭；
 * - `workbuddyAi` 无有效记录时继承 `workbuddy` 的显式关闭状态。
 */
export function isToolExplicitlyDisabled(id: ToolId): boolean {
  return resolveToolState(id).explicitDisabled;
}

/** 显式关闭的快照：`true` = 用户在设置页把它关掉了（只有这种情况才隐藏数据视图）。 */
export type ExplicitToolDisables = Record<ToolId, boolean>;

function readExplicitDisables(): ExplicitToolDisables {
  return SUPPORTED_TOOLS.reduce(
    (acc, tool) => {
      acc[tool.id] = isToolExplicitlyDisabled(tool.id);
      return acc;
    },
    {} as ExplicitToolDisables,
  );
}

/**
 * 订阅「显式关闭」快照；设置页改动后（同页事件 + 其它标签页 storage 事件）立即同步。
 *
 * 与 `useSupportedTools` 分开而不是复用：入口快照回答「开关是否开着」，视图快照回答
 * 「是否被显式关闭」——`defaultEnabled: false` 的 JetBrains 两项结论不同，混在一起
 * 会把它的历史数据误删。
 */
export function useExplicitToolDisables(): ExplicitToolDisables {
  const [state, setState] = useState<ExplicitToolDisables>(readExplicitDisables);
  useEffect(() => {
    const sync = () => setState(readExplicitDisables());
    return subscribePreferenceChanges(TOOLS_CHANGED_EVENT, sync);
  }, []);
  return state;
}

/** 某工具的数据视图是否保留：只有「显式关闭」才隐藏，快照缺失时视为保留。 */
export function toolViewVisible(
  disables: Partial<Record<ToolId, boolean>> | undefined,
  id: ToolId,
): boolean {
  return disables?.[id] !== true;
}

/**
 * WorkBuddy 聚合条目是否保留（关联会话标签 / 积分筛选项共用一个 WorkBuddy 条目）。
 *
 * 与 `resolveToolState` 同一口径：国际版快照缺失时继承国内版——旧用户遗留的 `workbuddy=0`
 * 不能被国际版的「未显式操作」抵消。两档都显式关闭才移除；任一档未被显式关闭即保留。
 */
export function workbuddyViewVisible(
  disables: Partial<Record<ToolId, boolean>> | undefined,
): boolean {
  const cnDisabled = disables?.workbuddy === true;
  const aiDisabled = disables?.workbuddyAi ?? cnDisabled;
  return !cnDisabled || !aiDisabled;
}

function readAll(): Record<ToolId, boolean> {
  return SUPPORTED_TOOLS.reduce(
    (acc, tool) => {
      acc[tool.id] = isToolEnabled(tool.id);
      return acc;
    },
    {} as Record<ToolId, boolean>,
  );
}

/** 订阅「支持工具」开关；设置页改动后（同一标签页）其余页面立即同步。 */
export function useSupportedTools(): Record<ToolId, boolean> {
  const [state, setState] = useState<Record<ToolId, boolean>>(readAll);
  useEffect(() => {
    const sync = () => setState(readAll());
    return subscribePreferenceChanges(TOOLS_CHANGED_EVENT, sync);
  }, []);
  return state;
}

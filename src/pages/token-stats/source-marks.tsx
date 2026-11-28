import type { ReactNode } from "react";

import {
  CodeBuddyCnIdeMark,
  CodeBuddyMark,
  JetbrainsMark,
  VscodeExtMark,
  WorkBuddyAiMark,
  WorkBuddyMark,
} from "@/components/product-marks";

import type { SourceKey } from "./data";

/**
 * 来源标签的图标：与 `sources.ts` 的 `SOURCE_TABS` 按 key 对齐。
 *
 * 单独一个文件（而不是放在页面里）是因为图标是 JSX，没法跟着纯逻辑进 `sources.ts`
 * ——那个文件要被 node 环境的单测直接导入。页面只按 key 取图标，标签文案统一由
 * `SOURCE_TABS` 提供，避免两处各写一份文案后漂移。
 */
export const SOURCE_MARKS: Record<SourceKey, ReactNode> = {
  workbuddy: <WorkBuddyMark size={16} />,
  "workbuddy-ai": <WorkBuddyAiMark size={16} />,
  "codebuddy-cli": <CodeBuddyMark size={16} />,
  "vscode-ext": <VscodeExtMark size={16} />,
  jetbrains: <JetbrainsMark size={16} />,
  "codebuddy-ide": <CodeBuddyCnIdeMark size={16} />,
};

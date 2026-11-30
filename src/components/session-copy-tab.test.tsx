import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { sessionActionLabels } from "@/lib/switch-account-summary";

import { SessionCopyTab } from "./session-copy-tab";

/**
 * 会话动作「用词落地」的最后一段：`title` 这一跳。
 *
 * 分工说明（重要）：
 * - 用词本身（VS Code「复制」/ IDE「迁移」）由 `sessionActionLabels` 决定，用例在
 *   `src/lib/switch-account-summary.test.ts`；
 * - 这份文件覆盖**标题真的渲染出来**（prop → markup）。此前开关标题是硬编码
 *   「复制会话到目标账号」，IDE 侧无论如何都显示「复制」；
 * - 弹窗本体（`client-switch-account-dialog.tsx`）无法在这里渲染：Radix `DialogContent`
 *   走 Portal，`renderToStaticMarkup` 下产出空串（实测 0 字节），因此「弹窗把
 *   `copyPanelTitle` 传给 `title`」这一跳靠单一调用点 + 评审保证，不谎称被用例覆盖。
 */
describe("SessionCopyTab", () => {
  const baseProps = {
    loading: false,
    hint: "提示",
    hasCopyable: true,
    enabled: false,
    onEnabledChange: () => {},
    groups: [],
    selected: new Set<string>(),
    onToggleSession: () => {},
    onToggleGroup: () => {},
    collapsed: new Set<string>(),
    onToggleCollapsed: () => {},
  };

  function render(title: string): string {
    return renderToStaticMarkup(createElement(SessionCopyTab, { ...baseProps, title }));
  }

  it("标题按传入值渲染（IDE 侧「迁移会话到目标账号」）", () => {
    const html = render(sessionActionLabels("codebuddy-ide").copyPanelTitle);
    expect(html).toContain("迁移会话到目标账号");
    expect(html).not.toContain("复制会话到目标账号");
    // 开关的无障碍名跟着标题走，读屏用户听到的也是「迁移」。
    expect(html).toContain('aria-label="迁移会话到目标账号"');
  });

  it("VS Code 侧仍是「复制会话到目标账号」", () => {
    const html = render(sessionActionLabels("vscode").copyPanelTitle);
    expect(html).toContain("复制会话到目标账号");
    expect(html).not.toContain("迁移");
  });

  it("不可处理时禁用开关并渲染告警态提示", () => {
    const html = renderToStaticMarkup(
      createElement(SessionCopyTab, {
        ...baseProps,
        title: "迁移会话到目标账号",
        hasCopyable: false,
        hint: "当前账号暂无可迁移的会话（无含正文的历史）",
      }),
    );
    expect(html).toContain("当前账号暂无可迁移的会话");
    expect(html).toContain("data-disabled");
  });
});

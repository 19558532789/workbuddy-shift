import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { LinkGroupCounts } from "@/components/session-link-shared";

import { SwitchSyncSummary } from "./switch-sync-summary";

/**
 * 切号弹窗顶部摘要单测（ISS-11-A）。
 *
 * 摘要文案随预览计数变化：落后 / 分歧数直接来自后端 verdict 分档；剔除说明只在有失效记忆项时出现。
 */

const counts: LinkGroupCounts = { behind: 3, diverge: 2, ahead: 0, identical: 1, unknown: 1 };

describe("SwitchSyncSummary", () => {
  it("按预览计数渲染落后 / 分歧摘要", () => {
    const html = renderToStaticMarkup(<SwitchSyncSummary counts={counts} droppedRemembered={1} />);

    expect(html).toContain("本账号有 3 个关联会话落后、2 个存在分歧");
    expect(html).toContain("已剔除 1 个不再存在的会话");
  });

  it("没有失效记忆项时不显示剔除说明", () => {
    const html = renderToStaticMarkup(<SwitchSyncSummary counts={counts} droppedRemembered={0} />);

    expect(html).toContain("本账号有 3 个关联会话落后、2 个存在分歧");
    expect(html).not.toContain("已剔除");
  });
});

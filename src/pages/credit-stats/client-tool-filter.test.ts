import { describe, expect, it } from "vitest";

import type { ClientViewOption } from "./data";
import { clientFilterVisible, filterClientOptionsByTools } from "./client-tool-filter";

/** 造一个筛选项：只关心 key，标签与条数对断言无意义。 */
function option(key: ClientViewOption["key"], count = 1): ClientViewOption {
  return { key, label: key, count };
}

/**
 * 积分页「客户端」筛选的开关过滤（P-03b）。
 *
 * 与另外两个页面不同的一点：WorkBuddy 在明细里只有一个 `client` 值，分不出国内版 /
 * 国际版，所以该筛选项映射到**两个**开关——任一档开着就保留，只有两档都显式关闭才移除。
 * 写错会直接把一个还有数据的筛选项删掉（国际版开着、国内版关着时就会发生）。
 */
describe("clientFilterVisible", () => {
  it("没有任何显式关闭：所有客户端都保留（含默认关闭的 JetBrains）", () => {
    for (const key of ["workbuddy", "vscode", "jetbrains", "ide", "cli", "unknown"] as const) {
      expect(clientFilterVisible({}, key)).toBe(true);
    }
    expect(clientFilterVisible({ jetbrains: false }, "jetbrains")).toBe(true);
  });

  it("「全部 / 未知」永远保留（不受任何开关影响）", () => {
    const allDisabled = {
      workbuddy: true,
      workbuddyAi: true,
      vscodeExt: true,
      codebuddyIde: true,
      codebuddyCli: true,
      jetbrains: true,
    } as const;
    expect(clientFilterVisible(allDisabled, "all")).toBe(true);
    expect(clientFilterVisible(allDisabled, "unknown")).toBe(true);
  });

  it("WorkBuddy：任一档开着就保留（国际版单独关闭 / 国内版关闭但国际版开着）", () => {
    expect(clientFilterVisible({ workbuddyAi: true }, "workbuddy")).toBe(true);
    expect(clientFilterVisible({ workbuddy: true, workbuddyAi: false }, "workbuddy")).toBe(true);
  });

  it("旧用户只剩 CN=0（国际版继承国内版）→ WorkBuddy 筛选项移除", () => {
    expect(clientFilterVisible({ workbuddy: true }, "workbuddy")).toBe(false);
  });

  it("WorkBuddy：两档都显式关闭才移除", () => {
    expect(clientFilterVisible({ workbuddy: true, workbuddyAi: true }, "workbuddy")).toBe(false);
  });

  it("其余客户端按各自开关（显式关闭才移除）", () => {
    expect(clientFilterVisible({ vscodeExt: true }, "vscode")).toBe(false);
    expect(clientFilterVisible({ jetbrains: true }, "jetbrains")).toBe(false);
    expect(clientFilterVisible({ codebuddyIde: true }, "ide")).toBe(false);
    expect(clientFilterVisible({ codebuddyCli: true }, "cli")).toBe(false);
    // 关掉一个不影响相邻项。
    expect(clientFilterVisible({ vscodeExt: true }, "jetbrains")).toBe(true);
  });

  it("filterClientOptionsByTools 保持原有顺序，只删掉显式关闭的项", () => {
    const options = [
      option("workbuddy", 8),
      option("vscode", 3),
      option("jetbrains", 4),
      option("unknown", 2),
    ];
    expect(filterClientOptionsByTools(options, {}).map((item) => item.key)).toEqual([
      "workbuddy",
      "vscode",
      "jetbrains",
      "unknown",
    ]);
    expect(filterClientOptionsByTools(options, { vscodeExt: true }).map((item) => item.key)).toEqual([
      "workbuddy",
      "jetbrains",
      "unknown",
    ]);
    // 两档都关时 WorkBuddy 也被移除，而未归属行继续保留（否则「全部」对不上账）。
    expect(
      filterClientOptionsByTools(options, { workbuddy: true, workbuddyAi: true }).map((item) => item.key),
    ).toEqual(["vscode", "jetbrains", "unknown"]);
    expect(filterClientOptionsByTools(options, undefined)).toHaveLength(4);
  });
});

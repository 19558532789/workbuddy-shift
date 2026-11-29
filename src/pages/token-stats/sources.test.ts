import { describe, expect, it } from "vitest";

import { SOURCE_TABS, SOURCE_TOOL, visibleSources } from "./sources";

/**
 * Token 统计的来源标签过滤（P-03b）。
 *
 * 口径与关联会话页一致：只有用户**显式关闭**（快照里 `true`）的客户端才整条去掉；
 * JetBrains 默认关闭只是入口灰度，它的来源标签必须留着（否则默认安装下这一栏凭空消失）。
 */
describe("visibleSources（按显式关闭过滤）", () => {
  it("没有任何显式关闭：六个来源都在，顺序固定", () => {
    expect(visibleSources({})).toEqual(SOURCE_TABS);
    expect(visibleSources(undefined).map((item) => item.key)).toEqual([
      "workbuddy",
      "workbuddy-ai",
      "codebuddy-cli",
      "vscode-ext",
      "jetbrains",
      "codebuddy-ide",
    ]);
  });

  it("JetBrains 默认关闭但未被显式关闭 → 来源保留", () => {
    expect(visibleSources({ jetbrains: false }).map((item) => item.key)).toContain("jetbrains");
  });

  it("显式关闭一个客户端只去掉它自己那一条", () => {
    expect(visibleSources({ vscodeExt: true }).map((item) => item.key)).toEqual([
      "workbuddy",
      "workbuddy-ai",
      "codebuddy-cli",
      "jetbrains",
      "codebuddy-ide",
    ]);
  });

  it("国际版单独关闭 → 国内版来源保留，国际版来源消失", () => {
    expect(visibleSources({ workbuddyAi: true }).map((item) => item.key)).toContain("workbuddy");
    expect(visibleSources({ workbuddyAi: true }).map((item) => item.key)).not.toContain("workbuddy-ai");
  });

  it("国内版关闭、国际版仍开启 → 国内版来源消失，国际版来源保留", () => {
    expect(visibleSources({ workbuddy: true, workbuddyAi: false }).map((item) => item.key)).not.toContain("workbuddy");
    expect(visibleSources({ workbuddy: true, workbuddyAi: false }).map((item) => item.key)).toContain("workbuddy-ai");
  });

  it("旧用户只剩 CN=0（国际版继承国内版）→ 两个 WorkBuddy 来源都消失", () => {
    const keys = visibleSources({ workbuddy: true, workbuddyAi: true }).map((item) => item.key);
    expect(keys).not.toContain("workbuddy");
    expect(keys).not.toContain("workbuddy-ai");
  });

  it("全关：返回空数组（页面据此渲染空态，而不是留一个没有数据的标签）", () => {
    expect(
      visibleSources({
        workbuddy: true,
        workbuddyAi: true,
        codebuddyCli: true,
        vscodeExt: true,
        jetbrains: true,
        codebuddyIde: true,
      }),
    ).toEqual([]);
  });

  it("映射表覆盖全部来源（新增来源必须登记开关，否则永远不受开关约束）", () => {
    expect(Object.keys(SOURCE_TOOL).sort()).toEqual(SOURCE_TABS.map((item) => item.key).sort());
    expect(SOURCE_TOOL["workbuddy-ai"]).toBe("workbuddyAi");
    expect(SOURCE_TOOL["codebuddy-ide"]).toBe("codebuddyIde");
  });
});

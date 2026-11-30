import { describe, expect, it } from "vitest";

import { sessionActionLabels, switchAccountSummary } from "./switch-account-summary";

/**
 * 切号弹窗底部摘要：三个弹窗共用同一份文案规则，这里锁定「复制 / 同步 / 覆盖」
 * 与「未选择说明」的组合行为，避免抽取重构时文案漂移。
 */

describe("switchAccountSummary", () => {
  it("同时勾选复制与同步", () => {
    expect(switchAccountSummary({ copyCount: 2, syncCount: 3, overwriteCount: 0 })).toEqual({
      main: "将复制 2 个、同步 3 个关联会话",
      sub: null,
    });
  });

  it("只勾选复制或只勾选同步", () => {
    expect(switchAccountSummary({ copyCount: 2, syncCount: 0, overwriteCount: 0 })).toEqual({
      main: "将复制 2 个会话",
      sub: "未选择同步会话",
    });
    expect(switchAccountSummary({ copyCount: 0, syncCount: 3, overwriteCount: 0 })).toEqual({
      main: "将同步 3 个关联会话",
      sub: "未选择复制会话",
    });
  });

  it("都没勾选时给出「仅切换账号」与未选择说明", () => {
    expect(switchAccountSummary({ copyCount: 0, syncCount: 0, overwriteCount: 0 })).toEqual({
      main: "本次仅切换账号",
      sub: "未选择复制或同步会话",
    });
  });

  it("覆盖项的次摘要优先于未选择说明", () => {
    expect(switchAccountSummary({ copyCount: 1, syncCount: 2, overwriteCount: 1 })).toEqual({
      main: "将复制 1 个、同步 2 个关联会话",
      sub: "其中 1 个会替换目标账号的完整内容",
    });
  });

  it("copyVerb 换成「迁移」：主摘要与未选择说明一起改，其余分支不变", () => {
    // CodeBuddy IDE 的会话是迁移（改归属）：说成「复制」会让用户以为源账号还留着。
    expect(
      switchAccountSummary({ copyCount: 2, syncCount: 0, overwriteCount: 0, copyVerb: "迁移" }),
    ).toEqual({ main: "将迁移 2 个会话", sub: "未选择同步会话" });
    expect(
      switchAccountSummary({ copyCount: 0, syncCount: 0, overwriteCount: 0, copyVerb: "迁移" }),
    ).toEqual({ main: "本次仅切换账号", sub: "未选择迁移或同步会话" });
    // 同步分支与覆盖分支不带动作词，不受影响。
    expect(
      switchAccountSummary({ copyCount: 0, syncCount: 3, overwriteCount: 0, copyVerb: "迁移" }).main,
    ).toBe("将同步 3 个关联会话");
  });

  it("idleHint 只替换「未选择复制或同步会话」一句，不影响其它分支", () => {
    const hint = "未选择复制或同步会话，确认后将重启 IDE";
    expect(switchAccountSummary({ copyCount: 0, syncCount: 0, overwriteCount: 0, idleHint: hint })).toEqual({
      main: "本次仅切换账号",
      sub: hint,
    });
    expect(switchAccountSummary({ copyCount: 1, syncCount: 0, overwriteCount: 0, idleHint: hint }).sub).toBe(
      "未选择同步会话",
    );
    expect(switchAccountSummary({ copyCount: 0, syncCount: 1, overwriteCount: 1, idleHint: hint }).sub).toBe(
      "其中 1 个会替换目标账号的完整内容",
    );
  });
});

describe("sessionActionLabels", () => {
  /**
   * 会话动作的用词只有一个来源：VS Code 插件真复制，CodeBuddy IDE 是迁移（改归属，
   * 源账号立刻看不到）。弹窗里三处文案（摘要动词 / tab 标题 / 开关标题）都从这里取值。
   *
   * 反例：把这三个三元改回「恒复制」（IDE 界面退回「复制会话」）时，此前 954 条前端测试
   * 全绿——因为弹窗渲染不出来（Radix Portal 在 `renderToStaticMarkup` 下是空串）。
   */
  it("VS Code 插件：三处都是「复制」", () => {
    expect(sessionActionLabels("vscode")).toEqual({
      copyVerb: "复制",
      copyTitle: "复制会话",
      copyPanelTitle: "复制会话到目标账号",
    });
  });

  it("CodeBuddy IDE：三处都是「迁移」，且不再出现「复制给 / 复制会话」", () => {
    const labels = sessionActionLabels("codebuddy-ide");
    expect(labels).toEqual({
      copyVerb: "迁移",
      copyTitle: "迁移会话到目标账号",
      copyPanelTitle: "迁移会话到目标账号",
    });
    // 逐字段钉死：任一处退回「复制」都会红。
    expect(labels.copyVerb).not.toContain("复制");
    expect(labels.copyTitle).not.toContain("复制");
    expect(labels.copyPanelTitle).not.toContain("复制");
  });

  it("两个客户端的用词必须不同（同一个词在两侧含义相反）", () => {
    expect(sessionActionLabels("vscode").copyVerb).not.toBe(
      sessionActionLabels("codebuddy-ide").copyVerb,
    );
  });
});

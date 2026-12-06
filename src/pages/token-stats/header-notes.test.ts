import { describe, expect, it } from "vitest";

import { formatDate } from "@/lib/format";
import type { TokenStatsSource, TokenStatsTotals } from "@/lib/types";

import { staleLogDays } from "./data";
import { STALE_HINT_DAYS, sourceNotes, type SourceNoteInput } from "./header-notes";
import { mergeTokenSources } from "./merge-sources";

/**
 * 读页面源码：用 Vite 的 `?raw` 导入（本仓 `src/vite-env.d.ts` 已引 `vite/client` 类型），
 * 避免依赖 `node:fs` 的 `@types`（本仓没装 `@types/node`，直接 import 会挂 typecheck）。
 * 写法与 `src/pages/credit-stats/index.guard.test.ts` 一致。
 */
const PAGE_SOURCE = (
  import.meta.glob("./index.tsx", { query: "?raw", import: "default", eager: true }) as Record<
    string,
    string
  >
)["./index.tsx"];

const ideUpgrade = new Date(2026, 10, 26, 23, 22).getTime();
const threeDaysAgo = new Date(2026, 10, 25, 8, 0).getTime();

function input(overrides: Partial<SourceNoteInput> = {}): SourceNoteInput {
  return {
    active: "codebuddy-ide",
    merged: true,
    upgradeAt: ideUpgrade,
    coverageEndAt: ideUpgrade,
    staleDays: null,
    ...overrides,
  };
}

describe("sourceNotes 断更提示", () => {
  it("IDE 来源出现「客户端升级」文案", () => {
    const notes = sourceNotes(input({ staleDays: 3, coverageEndAt: threeDaysAgo }));
    expect(notes.staleNote).toContain("客户端升级后可能不再写本机日志");
    expect(notes.staleNote).toContain("3 天前");
    // IDE 来源不该落到中性文案上：两句话的归因完全不同。
    expect(notes.staleNote).not.toContain("该来源最近");
  });

  it("非 IDE 来源不出现「客户端升级」文案，改用中性表述", () => {
    const notes = sourceNotes(
      input({ active: "workbuddy", merged: false, staleDays: 3, coverageEndAt: threeDaysAgo }),
    );
    expect(notes.staleNote).toBe(
      `该来源最近 3 天没有新日志（最后一条是 ${formatDate(threeDaysAgo)}），` +
        "本页只显示已有的本机日志；这段时间没有使用该来源时属于正常现象。",
    );
    expect(notes.staleNote).not.toContain("客户端升级");
    expect(notes.staleNote).not.toContain("CodeBuddy CLI");
  });

  it("所有非 IDE 来源都不出现「客户端升级」文案", () => {
    const others: SourceNoteInput["active"][] = [
      "workbuddy",
      "workbuddy-ai",
      "codebuddy-cli",
      "vscode-ext",
      "jetbrains",
    ];
    for (const active of others) {
      const notes = sourceNotes(input({ active, merged: false, staleDays: 5 }));
      expect(notes.staleNote).toContain("该来源最近 5 天没有新日志");
      expect(notes.staleNote).not.toContain("客户端升级");
    }
  });

  it("未达阈值或无覆盖信息时不提示", () => {
    expect(sourceNotes(input({ staleDays: null })).staleNote).toBeNull();
    expect(sourceNotes(input({ staleDays: STALE_HINT_DAYS - 1 })).staleNote).toBeNull();
    expect(sourceNotes(input({ staleDays: STALE_HINT_DAYS })).staleNote).not.toBeNull();
  });
});

describe("sourceNotes 合并说明", () => {
  it("合并过的 IDE 来源写明重叠与「未归属」的 CLI 用量", () => {
    const notes = sourceNotes(input());
    expect(notes.mergeNote).toContain("旧索引历史与 CLI 共用日志（含终端 CLI）合并显示");
    // 结论「会重叠」已在页头摘要行，浮层只解释机制：同一批日志被两个视图各算一次。
    expect(notes.mergeNote).toContain("两处数字因此必然重叠");
    expect(notes.mergeNote).toContain("不是重复计费");
    expect(notes.mergeNote).toContain("终端 CLI 的历史用量也计入本标签");
    // R10-02a：CLI 已有账号归因，只剩「读不到账号库」的用量落「未归属」。
    expect(notes.unassignedNote).toBe(
      "「未归属」包含 CLI 共用日志里读不到会话归属的用量（CodeBuddy 账号库被占用或版本较旧），" +
        "切到具体账号时数字会相应减少。",
    );
    expect(notes.unassignedNote).not.toContain("不记录账号");
  });

  it("升级时点从数据里取，不硬编码日期", () => {
    const anotherDay = new Date(2026, 0, 5, 9, 0).getTime();
    const early = sourceNotes(input({ upgradeAt: ideUpgrade })).mergeNote;
    const late = sourceNotes(input({ upgradeAt: anotherDay })).mergeNote;
    expect(early).toContain(formatDate(ideUpgrade));
    expect(late).toContain(formatDate(anotherDay));
    // 日期跟着数据走：换一个覆盖终点，文案必须跟着变。
    expect(early).not.toBe(late);
    // 曾经写死过「11/26 以前来自旧索引，之后来自共用日志」这类固定表述，不允许再出现。
    expect(early).not.toContain("以前来自旧索引");
    expect(early).not.toContain("之后来自共用日志");
  });

  it("没有旧索引覆盖信息时不写升级时点", () => {
    expect(sourceNotes(input({ upgradeAt: null })).mergeNote).not.toContain("旧索引最后一条日志");
    expect(sourceNotes(input({ upgradeAt: undefined })).mergeNote).toContain("合并显示");
  });

  /**
   * 页头摘要行里的「重叠」结论是**明面契约**，浮层只讲机制（见 `header-notes.ts` 文件头）。
   *
   * 这条用源码级断言而不是渲染断言：页头要在整页里才渲染得出来（依赖 store / effect），
   * 而 `mergeNote` 的单测只覆盖浮层那一半——把摘要里这句话删掉，1620+ 个用例没有一个会红，
   * 用户却会立刻把正常重叠当成重复计费。字符串断言在这里足够稳定（要么在、要么不在）。
   */
  it("页头摘要行保留「与 CLI 标签页数字重叠」这个结论（浮层只讲机制）", () => {
    expect(PAGE_SOURCE).toContain("与「CodeBuddy CLI」标签页数字重叠");
    // 带引号的那一条锁的是**真实字符串字面量**（`coverageSummary` 里 `merged` 的分支），
    // 不是上面注释里的转述——注释写再多也不该让这条测试变绿。
    expect(PAGE_SOURCE).toContain('" · 与「CodeBuddy CLI」标签页数字重叠"');
  });

  it("非 IDE 来源与未合并的 IDE 来源都没有合并说明", () => {
    const workbuddy = sourceNotes(input({ active: "workbuddy", merged: false }));
    expect(workbuddy.mergeNote).toBeNull();
    expect(workbuddy.unassignedNote).toBeNull();
    const unmergedIde = sourceNotes(input({ merged: false }));
    expect(unmergedIde.mergeNote).toBeNull();
    expect(unmergedIde.unassignedNote).toBeNull();
  });
});

/**
 * R9-01：历史行提示。
 *
 * 这条文案的存在意义是「解释数字为什么比磁盘上的日志多」——只在真的合并了历史会话时
 * 出现。没有删除过会话的用户不该看到任何关于「历史库」的提醒。
 */
describe("sourceNotes 已删除会话的历史提示", () => {
  it("有历史行时写明条数，并说明来源不是当前日志", () => {
    const notes = sourceNotes(input({ active: "workbuddy", merged: false, historicalSessions: 3 }));
    expect(notes.historyNote).toBe(
      "含 3 个已删除会话的历史数据（数字来自本机历史库，不是当前磁盘上的日志）。",
    );
  });

  it("没有历史行（缺省 / 0 / null）时不提示", () => {
    expect(sourceNotes(input()).historyNote).toBeNull();
    expect(sourceNotes(input({ historicalSessions: 0 })).historyNote).toBeNull();
    expect(sourceNotes(input({ historicalSessions: null })).historyNote).toBeNull();
  });

  it("与来源无关：IDE 之外的来源也要提示（各来源各自写自己的历史库行）", () => {
    const cli = sourceNotes(input({ active: "codebuddy-cli", merged: false, historicalSessions: 1 }));
    expect(cli.historyNote).toContain("含 1 个已删除会话的历史数据");
    // 历史提示独立于断更提示：两者可以同时出现，互不覆盖。
    const both = sourceNotes(input({ active: "workbuddy", merged: false, staleDays: 5, historicalSessions: 2 }));
    expect(both.staleNote).not.toBeNull();
    expect(both.historyNote).not.toBeNull();
  });
});

/**
 * `index.tsx` 的接线契约：IDE 标签页先并集、再按并集后的覆盖终点判断更。
 * 单独测文案或并集都测不到「合并后提示消失」这件事，回归时最容易漏。
 */
describe("合并后不再断档", () => {
  const now = new Date(2026, 10, 28, 21, 0).getTime();
  /** 旧索引最后一条 = 升级时点（11/26 23:20）；共用日志最后一条 = 11/28 20:40。 */
  const oldIndexEnd = new Date(2026, 10, 26, 23, 20).getTime();
  const sharedLogEnd = new Date(2026, 10, 28, 20, 40).getTime();

  function emptySource(
    key: TokenStatsSource["source"],
    coverageStartAt: number,
    coverageEndAt: number,
  ): TokenStatsSource {
    const summary: TokenStatsTotals = {
      total: 0,
      input: 0,
      output: 0,
      cacheRead: 0,
      cacheWrite: 0,
      uncachedInput: 0,
      records: 0,
      cacheHitRate: null,
    };
    return {
      source: key,
      summary,
      models: [],
      projects: [],
      sessions: [],
      daily: [],
      hours: [],
      filesScanned: 0,
      parseErrors: 0,
      coverageStartAt,
      coverageEndAt,
    };
  }

  it("覆盖终点取并集的较晚一侧，断更提示消失，升级时点仍取旧索引终点", () => {
    const mergedSource = mergeTokenSources(
      emptySource("codebuddy-ide", oldIndexEnd - 86_400_000, oldIndexEnd),
      emptySource("codebuddy-cli", sharedLogEnd - 86_400_000, sharedLogEnd),
    );
    expect(mergedSource.coverageEndAt).toBe(sharedLogEnd);
    const staleDays = staleLogDays(mergedSource.coverageEndAt, now);
    expect(staleDays).toBeNull();

    const notes = sourceNotes({
      active: "codebuddy-ide",
      merged: true,
      upgradeAt: oldIndexEnd,
      coverageEndAt: mergedSource.coverageEndAt,
      staleDays,
    });
    expect(notes.staleNote).toBeNull();
    // 日期不跟着并集漂移：升级时点必须还是旧索引的最后一条。
    expect(notes.mergeNote).toContain(formatDate(oldIndexEnd));
    expect(notes.mergeNote).not.toContain(formatDate(sharedLogEnd));
  });
});

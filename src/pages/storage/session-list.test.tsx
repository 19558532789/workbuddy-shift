import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { detectPlatform, formatPath } from "@/lib/format";
import type { StorageSession } from "@/lib/types";

import { SessionList } from "./session-list";

/**
 * 会话资产列表的结构断言（R7-05 / R7-07）。
 *
 * 与 `tool-status.test.tsx` 同一范式：`renderToStaticMarkup` + 结构断言，不引入 jsdom。
 * 交互（Shift 范围选、右键菜单、批量 targets）由 `selection.test.ts` / `clean-targets.test.ts`
 * 的纯函数用例覆盖；这里只锁「渲染出来的文案与列结构」。
 */
function makeSession(id: string, overrides: Partial<StorageSession> = {}): StorageSession {
  return {
    id,
    uid: "u-1",
    title: `标题 ${id}`,
    cwd: "D:/proj",
    updatedAt: 1_700_000_000_000,
    variant: "cn",
    rowStatus: "live",
    presence: "present",
    redundant: false,
    groupId: null,
    liveCopies: 1,
    bytes: 2048,
    files: 2,
    entries: [],
    ...overrides,
  };
}

function render(sessions: StorageSession[], overrides: Record<string, unknown> = {}): string {
  return renderToStaticMarkup(
    createElement(SessionList, {
      sessions,
      redundantCleanable: 0,
      clientRunning: false,
      busy: false,
      filter: "all",
      onFilterChange: () => {},
      presenceOverrides: {},
      onClean: () => {},
      onCleanRedundant: () => {},
      onReveal: () => {},
      onBatchClean: () => {},
      onCleanSoftDeleted: () => {},
      softDeletedCount: 108,
      variantLabel: "国内版",
      initialExpandedId: "s1",
      ...overrides,
    }),
  );
}

describe("SessionList 行渲染（R7-07 副标签）", () => {
  it("「(无标题)」0 B 软删行标「仅数据库行 · 0 B」，与「正文缺失」区分开", () => {
    const markup = render([
      makeSession("row-only", {
        title: "",
        rowStatus: "softDeleted",
        presence: "bodyMissing",
        bytes: 0,
        files: 0,
      }),
      makeSession("body-missing", {
        title: "正文没了",
        rowStatus: "softDeleted",
        presence: "bodyMissing",
        bytes: 4096,
        files: 1,
      }),
    ]);
    // 占位标题 + 副标签：两条都缺正文，但只有 0 B 行会被标成「仅数据库行 · 0 B」。
    expect(markup).toContain("（无标题）");
    expect(markup).toContain("仅数据库行 · 0 B");
    // 状态列仍按 files 区分：有文件的是「有残留」，0 文件的是「仅数据库行」。
    expect(markup).toContain("客户端已删除 · 有残留");
    expect(markup).toContain("客户端已删除 · 仅数据库行");
    // 正文缺失由 presence 徽标表达，副标签不重复写。
    expect(markup).toContain("正文缺失");
    // 副标签只出现一次（在 0 B 行），不会给「正文缺失」的行也加一条。
    expect((markup.match(/仅数据库行 · 0 B/g) ?? []).length).toBe(1);
  });

  it("孤儿行标「仅残留文件」，不冒充「正文缺失」", () => {
    const markup = render([
      makeSession("orphan", {
        rowStatus: "none",
        presence: "orphan",
        title: "只剩文件",
        files: 1,
        bytes: 8192,
      }),
    ]);
    expect(markup).toContain("仅残留文件");
    expect(markup).toContain("客户端已无此会话 · 仅残留文件");
  });
});

describe("SessionList 容器查询三态（Q4 2026-12-08）", () => {
  it("宽容器六列：表头与行共用同一组 grid 变量，状态/目录/体积/操作各自独立", () => {
    const markup = render([makeSession("s1", { cwd: "D:/very/long/project/path/with/many/segments" })]);
    // 表头与行都挂同一个 grid 类与同一组容器变量（只有这一处来源）。
    expect((markup.match(/class="wb-storage-grid/g) ?? []).length).toBeGreaterThanOrEqual(2);
    expect(markup).toContain("--wb-storage-wide-columns");
    expect(markup).toContain("--wb-storage-compact-columns");
    // 六列模板的关键片段（由 WIDE_GRID 常量注入，不在 JSX 里另写）。
    expect(markup).toContain("2.5rem minmax(16rem, 1.4fr)");
    expect(markup).toContain("6.5rem minmax(9rem, 1fr)");
    expect(markup).toContain("5.5rem 10rem");
    // 宽容器独立列标签。
    expect(markup).toContain(">状态<");
    expect(markup).toContain(">工作目录<");
    expect(markup).toContain(">体积<");
    expect(markup).toContain("删除会话");
  });

  it("窄容器紧凑行：第二行合并时间/目录/体积/文件数，右侧只有两个图标按钮", () => {
    // 用本机原生路径：跨系统路径会被判定 foreign，按钮按设计置灰且换成另一条 aria-label。
    const cwd =
      detectPlatform() === "win"
        ? "D:/very/long/project/path/with/many/segments"
        : "/very/long/project/path/with/many/segments";
    const markup = render([
      makeSession("s1", { cwd, bytes: 2048, files: 2 }),
    ], { initialExpandedId: null });
    // 第二行的合并信息（时间 · 目录 · 体积 · 文件数）在 compact-only 区里。
    expect(markup).toContain("wb-compact-only");
    expect(markup).toContain("2 个文件");
    expect(markup).toContain("2.00 KB");
    // 图标按钮有可读标题，且不重复出现宽容器文字按钮的文案。
    // 目录展示跟着运行平台走：Windows 用反斜杠，CI 的 Linux 用原样正斜杠。
    expect(markup).toContain(`aria-label="在文件管理器中打开：${formatPath(cwd)}"`);
    expect(markup).toContain("aria-label=\"删除数据库行 + 全部资产 + 关联成员\"");
    expect(markup).toContain("wb-compact-only-flex");
    // 会话 id 不在 summary 里重复出现，只留在展开明细。
    expect(markup).not.toContain(">s1<");
  });

  it("展开明细是行容器的直接子项：宽度 100%，从行左边缘到右边缘", () => {
    const markup = render([
      makeSession("s1", {
        entries: [
          { kind: "body", label: "正文", path: "D:/proj/session.jsonl", exists: true, bytes: 10, files: 1, mtimeMs: 1 },
        ],
      }),
    ]);
    // 明细块：w-full + 会话 id + 逐文件勾选都在同一块里。
    expect(markup).toContain('class="w-full border-t border-border/60 bg-muted/20 px-3 py-2"');
    expect(markup).toContain("会话 id");
    expect(markup).toContain("删除选中子项（0）");
    // summary grid 结束后紧接着明细块（没有被塞进「会话信息」单元格）。
    expect(markup).toMatch(/<\/div><\/div><div class="w-full border-t border-border\/60 bg-muted\/20/);
  });

  it("长资产路径用 details/summary 省略显示，并有键盘可展开的完整路径", () => {
    const longPath = `D:/proj/${"a".repeat(120)}/session.jsonl`;
    const markup = render([
      makeSession("s1", {
        entries: [
          { kind: "body", label: "正文", path: longPath, exists: true, bytes: 10, files: 1, mtimeMs: 1 },
        ],
      }),
    ]);
    expect(markup).toContain("<details");
    expect(markup).toContain("展开完整路径");
    expect((markup.match(new RegExp(longPath.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "g")) ?? []).length).toBeGreaterThanOrEqual(2);
    expect(markup).toContain("在文件夹中显示");
  });

  it("缺失文件仍显示路径入口，但不出现「在文件夹中显示」按钮", () => {
    const markup = render([
      makeSession("s1", {
        entries: [
          { kind: "body", label: "正文", path: "D:/proj/missing.jsonl", exists: false, bytes: 0, files: 0, mtimeMs: 0 },
        ],
      }),
    ]);
    expect(markup).toContain("缺失");
    expect(markup).toContain("展开完整路径");
    expect(markup).not.toContain("在文件夹中显示");
  });
});

describe("SessionList 选择与截断（R7-05）", () => {
  it("首列有行选择勾选框，表头有全选（三态）与说明", () => {
    const markup = render([makeSession("s1"), makeSession("s2")]);
    expect(markup).toContain('aria-label="全选当前筛选结果"');
    expect(markup).toContain("全选当前筛选的全部 2 条");
    expect(markup).toContain('aria-label="选择 标题 s1"');
    expect(markup).toContain("共 2 条");
  });

  it("超过 200 条时只渲染前 200 条，但统计仍是全部（全选作用域不受截断限制）", () => {
    // id 补零到三位：排序的最终 tiebreak 是字符串比较，补零后「字典序 = 序号」。
    const many = Array.from({ length: 250 }, (_, index) =>
      makeSession(`s${String(index).padStart(3, "0")}`),
    );
    const markup = render(many);
    expect(markup).toContain("共 250 条");
    expect(markup).toContain("显示前 200 条");
    expect(markup).toContain("标题 s000");
    expect(markup).toContain("标题 s199");
    // 第 201 条之后不渲染（排序同值时按 id 升序，所以被截掉的是 s200+）。
    expect(markup).not.toContain("标题 s249");
  });

  it("未选中时不渲染吸底动作栏", () => {
    const markup = render([makeSession("s1")]);
    expect(markup).not.toContain("已选</");
    expect(markup).not.toContain("删除会话（含数据库行）");
  });

  it("客户端运行中时给出「清理会被拒绝」的提示条", () => {
    const markup = render([makeSession("s1")], { clientRunning: true });
    expect(markup).toContain("会话清理会被拒绝");
  });
});

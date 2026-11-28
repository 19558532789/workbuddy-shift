import { describe, expect, it } from "vitest";

import type { OpenClientKind } from "@/lib/types";

import { beginOpening, EMPTY_OPENING_KINDS, endOpening } from "./opening-kinds";

/**
 * R9-10：页头三个图标的「正在打开」集合。
 *
 * 任务书要求「busy 时只禁用当前图标，不整块灰」——所以这里断言的是两件事：
 * 1. 两个图标并发点击**各自生效**（不会因为另一个在忙而静默丢弃）；
 * 2. 同一个图标连点只生效一次（第二次返回 `null`，调用方直接返回、不重复发请求）。
 */

describe("beginOpening / endOpening", () => {
  it("两个图标并发点击各自生效：第二个不会被第一个挡住", () => {
    const first = beginOpening(EMPTY_OPENING_KINDS, "workbuddy");
    expect(first).not.toBeNull();

    const second = beginOpening(first as ReadonlySet<OpenClientKind>, "codebuddy-cli");
    expect(second).not.toBeNull();
    expect(Array.from(second as ReadonlySet<OpenClientKind>).sort()).toEqual([
      "codebuddy-cli",
      "workbuddy",
    ]);
  });

  it("同一个图标连点只生效一次（第二次返回 null）", () => {
    const first = beginOpening(EMPTY_OPENING_KINDS, "workbuddy");
    expect(first).not.toBeNull();
    expect(beginOpening(first as ReadonlySet<OpenClientKind>, "workbuddy")).toBeNull();
  });

  it("结束一个图标不动另一个：仍在打开的那个保持禁用", () => {
    const both = new Set<OpenClientKind>(["workbuddy", "codebuddy-ide"]);
    const afterEnd = endOpening(both, "workbuddy");
    expect(afterEnd.has("workbuddy")).toBe(false);
    expect(afterEnd.has("codebuddy-ide")).toBe(true);
  });

  it("结束未在集合里的图标返回原引用（不触发多余渲染）", () => {
    const current = new Set<OpenClientKind>(["codebuddy-cli"]);
    expect(endOpening(current, "workbuddy")).toBe(current);
  });

  it("beginOpening 不改原集合（状态是不可变的）", () => {
    const current = new Set<OpenClientKind>();
    const next = beginOpening(current, "codebuddy-ide");
    expect(current.size).toBe(0);
    expect(next?.size).toBe(1);
  });
});

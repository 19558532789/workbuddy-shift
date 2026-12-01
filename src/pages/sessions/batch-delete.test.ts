import { describe, expect, it, vi } from "vitest";

import { runBatchDelete, type BatchDeleteDeps } from "./batch-delete";

/**
 * 手写夹具：默认「后端把请求的 id 全删了」，并记录调用顺序——
 * 断言「先摘列表、再清选中、最后只刷新一次」比只数次数更能抓住回归。
 */
function harness(overrides: Partial<BatchDeleteDeps> = {}) {
  const order: string[] = [];
  const request = vi.fn(async (groupIds: string[]) => {
    order.push(`request:${groupIds.join(",")}`);
    return { deleted: groupIds, notFound: [] as string[], removed: groupIds.length };
  });
  const removeGroups = vi.fn((groupIds: readonly string[]) => {
    order.push(`remove:${groupIds.join(",")}`);
  });
  const clearSelection = vi.fn(() => {
    order.push("clear");
  });
  const reloadGroups = vi.fn(() => {
    order.push("reload");
  });
  const deps: BatchDeleteDeps = {
    request,
    removeGroups,
    clearSelection,
    reloadGroups,
    ...overrides,
  };
  return { deps, order, request, removeGroups, clearSelection, reloadGroups };
}

describe("批量删除关联组", () => {
  it("选中的 N 个组只发一次请求（不是每组一次）", async () => {
    const h = harness();
    const outcome = await runBatchDelete(["g-1", "g-2", "g-3"], h.deps);

    expect(outcome.status).toBe("deleted");
    expect(h.request).toHaveBeenCalledTimes(1);
    expect(h.request).toHaveBeenCalledWith(["g-1", "g-2", "g-3"]);
  });

  it("成功后先乐观移除、再清空选中，列表只刷新一次", async () => {
    const h = harness();
    await runBatchDelete(["g-1", "g-2"], h.deps);

    expect(h.removeGroups).toHaveBeenCalledTimes(1);
    expect(h.removeGroups).toHaveBeenCalledWith(["g-1", "g-2"]);
    expect(h.clearSelection).toHaveBeenCalledTimes(1);
    expect(h.reloadGroups).toHaveBeenCalledTimes(1);
    // 顺序有意义：先摘列表再刷新（否则刷新期间用户还会看到已被删掉的组）。
    expect(h.order).toEqual(["request:g-1,g-2", "remove:g-1,g-2", "clear", "reload"]);
  });

  it("只移除后端确认删掉的 id：notFound 不进列表移除", async () => {
    const h = harness({
      request: vi.fn(async () => ({ deleted: ["g-1"], notFound: ["missing"], removed: 1 })),
    });
    const outcome = await runBatchDelete(["g-1", "missing"], h.deps);

    expect(outcome).toEqual({
      status: "deleted",
      report: { deleted: ["g-1"], notFound: ["missing"], removed: 1 },
    });
    expect(h.removeGroups).toHaveBeenCalledWith(["g-1"]);
  });

  it("失败时不动列表、不清选中、不刷新（确认框留着可直接重试）", async () => {
    const failure = new Error("会话关联组暂不可用");
    const h = harness({ request: vi.fn(() => Promise.reject(failure)) });

    const outcome = await runBatchDelete(["g-1", "g-2"], h.deps);

    expect(outcome).toEqual({ status: "failed", error: failure });
    expect(h.removeGroups).not.toHaveBeenCalled();
    expect(h.clearSelection).not.toHaveBeenCalled();
    expect(h.reloadGroups).not.toHaveBeenCalled();
  });

  it("没选任何组时一个请求都不发", async () => {
    const h = harness();
    const outcome = await runBatchDelete([], h.deps);

    expect(outcome).toEqual({ status: "skipped" });
    expect(h.request).not.toHaveBeenCalled();
    expect(h.reloadGroups).not.toHaveBeenCalled();
  });

  it("刷新失败不影响「已删除」的结论（只影响列表外计数）", async () => {
    const h = harness({ reloadGroups: vi.fn(() => Promise.reject(new Error("网络中断"))) });
    const outcome = await runBatchDelete(["g-1"], h.deps);

    expect(outcome.status).toBe("deleted");
    expect(h.removeGroups).toHaveBeenCalledWith(["g-1"]);
  });
});

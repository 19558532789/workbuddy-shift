/**
 * 「批量删除关联组」的纯逻辑（issue #54：50 多个组只能一个个删）。
 *
 * 页面与 hook 都依赖 DOM / store，无法直接单测；这里把「发一次请求 → 乐观移除 → 清空选中 →
 * 只刷新一次」的顺序与失败语义抽成可注入依赖的函数，用 Vitest 锁住三件事：
 *
 * 1. 整批**只发一次**请求（不是每组一次）；
 * 2. 成功后先把后端确认删掉的组从本地列表摘掉，并且**只**刷新一次列表；
 * 3. 失败时不动列表、不清选中（确认框留着可直接重试；后端失败不写盘）。
 */

/** 后端回报：`deleted` 才真正被移除，`notFound` 是未知 / 已不属于当前客户端的 id。 */
export interface BatchDeleteReport {
  deleted: string[];
  notFound: string[];
  /** 被删除组内的成员总数（「共解除 N 个账号的关联」）。 */
  removed: number;
}

/** 一次批量删除请求：整批 id 一次提交（后端一次存储锁、一次写盘）。 */
export type BatchDeleteRequest = (groupIds: string[]) => Promise<BatchDeleteReport>;

export type BatchDeleteOutcome =
  /** 没选任何组：一个请求都不发（也不弹确认框）。 */
  | { status: "skipped" }
  | { status: "deleted"; report: BatchDeleteReport }
  | { status: "failed"; error: unknown };

export interface BatchDeleteDeps {
  request: BatchDeleteRequest;
  /** 乐观更新：把后端确认删掉的 id 从本地列表里摘掉。 */
  removeGroups: (groupIds: readonly string[]) => void;
  /** 清空选中态：成功后必须清，否则下一次「删除所选」会指向已经不存在的组。 */
  clearSelection: () => void;
  /** 唯一的**一次**列表刷新（用于补齐 `deadGroupCount` / `pruneBlocked` 这类列表外计数）。 */
  reloadGroups: () => Promise<void> | void;
}

/**
 * 执行一次批量删除。
 *
 * 刷新**不 await**，也不向外抛：被删的组已经落盘，乐观更新已经让列表正确，而大库上整表
 * 重拉要几十秒——那正是 issue #54 抱怨的「删完又整表重拉」。刷新失败只影响列表外计数，
 * 列表控制器自己会把错误写进 `loadError`。
 */
export async function runBatchDelete(
  groupIds: readonly string[],
  deps: BatchDeleteDeps,
): Promise<BatchDeleteOutcome> {
  if (groupIds.length === 0) return { status: "skipped" };
  try {
    const report = await deps.request([...groupIds]);
    // 只摘掉后端确认删掉的 id：`notFound` 本来就不在列表里，硬删会掩盖后端与界面的不一致。
    deps.removeGroups(report.deleted);
    deps.clearSelection();
    try {
      const reload = deps.reloadGroups();
      if (reload instanceof Promise) void reload.catch(() => {});
    } catch {
      // 同步抛出的刷新失败同样不影响「已删除」的结论。
    }
    return { status: "deleted", report };
  } catch (error) {
    // 失败不动列表、不清选中：确认框留着可直接重试（后端失败不写盘）。
    return { status: "failed", error };
  }
}

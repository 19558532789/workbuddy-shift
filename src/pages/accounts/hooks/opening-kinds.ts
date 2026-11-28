import type { OpenClientKind } from "@/lib/types";

/**
 * R9-10：页头状态图标的「正在打开」集合（纯逻辑，无 React / store 依赖）。
 *
 * 任务书要求「busy 时只禁用当前图标」——所以这里记的是**集合**而不是单个 kind：
 * 一个图标在打开时，另外两个仍然可点、各自可以并发发起自己的打开请求。
 */

/** 正在打开 / 聚焦的图标集合（只读）。 */
export type OpeningKinds = ReadonlySet<OpenClientKind>;

/** 空集合（渲染用的稳定引用）。 */
export const EMPTY_OPENING_KINDS: OpeningKinds = new Set<OpenClientKind>();

/**
 * 开始打开某个图标：已在打开中返回 `null`（调用方直接返回，同一图标只发一次请求）。
 *
 * 抽成纯函数便于在无 DOM 的 Vitest 里断言：「两个图标并发点击各自生效、同一个图标连点只生效一次」。
 */
export function beginOpening(current: OpeningKinds, kind: OpenClientKind): OpeningKinds | null {
  if (current.has(kind)) return null;
  const next = new Set(current);
  next.add(kind);
  return next;
}

/** 结束某个图标的打开态（其它图标的状态保持不动）。 */
export function endOpening(current: OpeningKinds, kind: OpenClientKind): OpeningKinds {
  if (!current.has(kind)) return current;
  const next = new Set(current);
  next.delete(kind);
  return next;
}

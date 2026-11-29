/**
 * 批量清理目标的构建（R7-05 / R7-07）。
 *
 * 契约见清单 5.1：新增 `sessionPaths` target，按已知路径 + 行指纹提交，执行期后端不再
 * 全量扫描。本模块只负责**形状**：路径只列实际存在的子项，指纹缺省时回退到
 * `{ updatedAt, deletedAt: 0 }`；后端校验不通过的项由响应 `skipped` 回报，前端不预判成败。
 *
 * 两种已拍板的批量语义必须分开（清单 R7-05 改法 3）：
 * - `deleteRow`：「删除会话（含数据库行）」—— 行 + 资产 + 关联成员；
 * - `filesOnly`：「只清残留文件」—— 只移文件，数据库行保留。
 */

import { normalizeVariant } from "@/lib/variant";
import type { StorageCleanSkipped, StorageCleanTarget, StorageSession } from "@/lib/types";

/** 两种已拍板的批量语义：删会话（含数据库行）/ 只清残留文件。 */
export type SessionCleanMode = "deleteRow" | "filesOnly";

type SessionPathsTarget = Extract<StorageCleanTarget, { kind: "sessionPaths" }>;

/** 单条会话的 `sessionPaths` target：行指纹 + 存在的子项路径。 */
export function sessionPathsTarget(
  session: StorageSession,
  mode: SessionCleanMode,
): SessionPathsTarget {
  return {
    kind: "sessionPaths",
    id: session.id,
    variant: normalizeVariant(session.variant),
    deleteRow: mode === "deleteRow",
    rowGuard: session.rowGuard ?? { updatedAt: session.updatedAt, deletedAt: 0 },
    paths: session.entries
      .filter((entry) => entry.exists)
      .map((entry) => ({
        kind: entry.kind,
        path: entry.path,
        bytes: entry.bytes,
        files: entry.files,
        // 指纹必须来自扫描结果本身：后端严格比对 mtime，填常量会让每一条路径都被跳过。
        mtimeMs: entry.mtimeMs,
      })),
  };
}

/**
 * 该会话在这个语义下是否有可提交的目标。
 *
 * 「删会话」对任何行都成立：没有数据库行的孤儿行提交过去就是「删掉它的残留文件」，
 * 删行部分自然为空，比静默跳过更符合用户预期。
 * 「只清残留文件」对 `files === 0` 的行无意义 —— 它们只剩数据库行。
 */
export function hasCleanableTarget(session: StorageSession, mode: SessionCleanMode): boolean {
  if (mode === "deleteRow") return true;
  return session.files > 0;
}

/**
 * 批量目标：同一档位内合并成一次请求，每条会话一个 target（清单 R7-05 改法 5）。
 *
 * 「只清残留文件」会跳过 `files === 0` 的会话：它们只剩数据库行，提交过去只会让服务端
 * 返回一批空路径。跳过而不是报错，是因为用户很可能全选了整页。
 */
export function batchSessionPathsTargets(
  sessions: readonly StorageSession[],
  selected: ReadonlySet<string>,
  mode: SessionCleanMode,
): StorageCleanTarget[] {
  return sessions
    .filter((session) => selected.has(session.id) && hasCleanableTarget(session, mode))
    .map((session) => sessionPathsTarget(session, mode));
}

/**
 * R7-07「清理全部已删除行」：只选当前档位 `softDeleted` 行，一律 `deleteRow: true`。
 * 与 `residualTargets`（只清 `files > 0` 的残留文件）互补：这条入口处理只剩数据库行的
 * 0 B 行。孤儿（`none`）与存活行不纳入。
 */
export function softDeletedRowTargets(sessions: readonly StorageSession[]): StorageCleanTarget[] {
  return sessions
    .filter((session) => session.rowStatus === "softDeleted")
    .map((session) => sessionPathsTarget(session, "deleteRow"));
}

/** 按钮禁用原因：`files === 0` 的会话没有可清的残留文件。 */
export function filesOnlyDisabledReason(session: StorageSession): string | null {
  return session.files === 0 ? "该会话仅剩数据库行，没有可清理的残留文件" : null;
}

/** 批量「只清残留文件」按钮的禁用原因：选中的全部是 0 B 行。 */
export function filesOnlyBatchDisabledReason(filesOnlyCount: number): string | null {
  return filesOnlyCount === 0
    ? "选中的会话都只剩数据库行（0 B），没有可清理的残留文件；如需删行请用「删除会话（含数据库行）」"
    : null;
}

/**
 * 把响应里的 `skipped[]` 翻成一句人话（5.2 契约：路径级与行级两种形状）。
 *
 * 为什么必须说出来：指纹不符意味着「列表看到的内容」与「磁盘现状」已经不一致
 * （多半是客户端在跑、改写了文件）。静默跳过会让用户以为清干净了，实际没动。
 * 空数组返回 `null`，调用方据此决定要不要弹提示。
 */
export function summarizeSkipped(skipped: readonly StorageCleanSkipped[]): string | null {
  if (skipped.length === 0) return null;
  let pathLevel = 0;
  let rowLevel = 0;
  for (const item of skipped) {
    if ("path" in item) pathLevel += 1;
    else rowLevel += 1;
  }
  const parts: string[] = [];
  if (pathLevel > 0) parts.push(`${pathLevel} 个文件已变化（指纹不符，未清理）`);
  if (rowLevel > 0) parts.push(`${rowLevel} 条数据库行未删除（已被客户端改动或本就不存在）`);
  return parts.join("；");
}

import { formatDate } from "@/lib/format";

import type { SourceKey } from "./data";

/**
 * 页头说明文案的唯一产地（纯函数，便于单测）。
 *
 * 三处口径都曾被写错，所以集中在这里：
 * 1. 「CodeBuddy IDE」标签页是**旧索引历史 ∪ CLI 共用日志**的并集（见 `merge-sources.ts`），
 *    它与「CodeBuddy CLI」标签页的数字**必然重叠**。结论（会重叠）留在页头摘要行，
 *    浮层只解释**机制**——同一批 CLI 日志被两个视图各算一次，不是重复计费；
 *    两边写成同一句话等于把结论重复一遍，用户反而找不到「为什么会重叠」。
 *    升级时点只能从数据里取（`rawSource.coverageEndAt` = 旧索引最后一条日志），
 *    写死某个日期一定会过期。
 * 2. 「客户端升级后不再写日志」只是 **IDE 来源**的实测结论（2026-11-27 升级后停写
 *    `history/<id>/index.json`）。其它来源两天没用就被告知「客户端升级了」是误报，
 *    必须退回中性文案。
 * 3. 合并后仍可能有 CLI 用量落在 `uid = ""` 桶：R10-02a 起 CLI 会话按
 *    `~/.codebuddy/codebuddy.db` 的 `conversations.user_id` 归因，但库读不到（客户端
 *    正在写入 / WAL 未回放 / 版本较旧）时后端 fail-open 成空表，这段就只能记「未归属」。
 *    切到具体账号时数字会骤降，需要在合并说明里点名「未归属」，否则会被当成筛选 bug。
 */

/** 「最后一条日志距今几天」达到这个值才提示（见 `staleLogDays`）。 */
export const STALE_HINT_DAYS = 2;

export interface SourceNoteInput {
  /** 当前来源标签页。 */
  active: SourceKey;
  /** 是否真的发生了「旧索引 ∪ CLI 日志」合并（CLI 来源缺失时为 `false`）。 */
  merged: boolean;
  /** 未合并的 IDE 来源覆盖终点 = 旧索引最后一条日志，即升级时点；缺失则不写日期。 */
  upgradeAt: number | null | undefined;
  /** 展示用来源（可能已合并）的覆盖终点，用于断更提示里的「最后一条是 …」。 */
  coverageEndAt: number | null | undefined;
  /** 最后一条日志距今几天；`null` = 无从判断（无覆盖信息 / 时钟偏差）。 */
  staleDays: number | null;
  /** R9-01：本来源合并进来的已删除会话条数；缺省 / 0 = 没有历史行，不写提示。 */
  historicalSessions?: number | null;
}

export interface SourceNotes {
  /** 合并口径说明（含升级时点）。只有合并过的 IDE 标签页有。 */
  mergeNote: string | null;
  /** 「未归属」里含 CLI 用量的补充说明。只有合并过的 IDE 标签页有。 */
  unassignedNote: string | null;
  /** 断更提示。IDE 用「客户端升级」文案，其它来源用中性文案。 */
  staleNote: string | null;
  /**
   * R9-01：`含 N 个已删除会话的历史数据`。
   *
   * 只在真的合并了历史行（`N > 0`）时出现：没有删除过会话的用户不该被提醒去看一份
   * 不存在的「历史」。数字与 `sessions` 里带 `historical` 标记的行数同源
   * （core 在合并后写入 `historicalSessions`）。
   */
  historyNote: string | null;
}

/**
 * 合并口径的**机制**说明（结论「会重叠」已经在页头摘要行，这里不再重复那句结论）。
 *
 * 同一批 CLI 日志既进本标签、也进「CodeBuddy CLI」标签页，所以两处数字必然重叠；
 * 不写清「同一笔用量被两个视图各算一次」，用户会把它当成重复计费去找客服。
 */
const MERGE_NOTE =
  "本标签把旧索引历史与 CLI 共用日志（含终端 CLI）合并显示：同一批 CLI 日志既进本标签、" +
  "也进「CodeBuddy CLI」标签页，两处数字因此必然重叠——那是同一笔用量被两个视图各算一次，" +
  "不是重复计费；终端 CLI 的历史用量也计入本标签。";

const UNASSIGNED_NOTE =
  "「未归属」包含 CLI 共用日志里读不到会话归属的用量（CodeBuddy 账号库被占用或版本较旧），" +
  "切到具体账号时数字会相应减少。";

/** IDE 来源专属：客户端升级后可能停写本机日志（实测结论，见文件头第 2 条）。 */
function ideStaleNote(days: number, lastAt: number | null | undefined): string {
  return (
    `最近一次日志是 ${formatDate(lastAt)}（${days} 天前）。客户端升级后可能不再写本机日志，` +
    "本页只能显示历史数据；近期消耗可切到「CodeBuddy CLI」来源，或看积分页的官方用量。"
  );
}

/** 其它来源：只说「最近 N 天没有新日志」，不猜测原因。 */
function neutralStaleNote(days: number, lastAt: number | null | undefined): string {
  return (
    `该来源最近 ${days} 天没有新日志（最后一条是 ${formatDate(lastAt)}），本页只显示已有的本机日志；` +
    "这段时间没有使用该来源时属于正常现象。"
  );
}

/**
 * 生成页头四条说明。
 *
 * 合并说明与「未归属」说明只在 `active === "codebuddy-ide"` 且确实合并过时返回；
 * 断更提示在 `staleDays` 达到 `STALE_HINT_DAYS` 时返回，文案随来源分档；
 * 历史行提示（R9-01）在 `historicalSessions > 0` 时返回，与来源无关。
 */
export function sourceNotes(input: SourceNoteInput): SourceNotes {
  const isIde = input.active === "codebuddy-ide";
  const merged = isIde && input.merged;
  const upgradeAt = input.upgradeAt;
  const historical = input.historicalSessions ?? 0;
  return {
    mergeNote: merged
      ? typeof upgradeAt === "number" && upgradeAt > 0
        ? `${MERGE_NOTE}旧索引最后一条日志是 ${formatDate(upgradeAt)}，此后由共用日志接续。`
        : MERGE_NOTE
      : null,
    unassignedNote: merged ? UNASSIGNED_NOTE : null,
    staleNote:
      input.staleDays !== null && input.staleDays >= STALE_HINT_DAYS
        ? isIde
          ? ideStaleNote(input.staleDays, input.coverageEndAt)
          : neutralStaleNote(input.staleDays, input.coverageEndAt)
        : null,
    historyNote:
      historical > 0
        ? `含 ${historical} 个已删除会话的历史数据（数字来自本机历史库，不是当前磁盘上的日志）。`
        : null,
  };
}

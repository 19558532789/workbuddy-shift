import type { SessionGroupDetail, SessionGroupUnifyPlan } from "@/lib/types";

/**
 * 「以此为准」到底改了谁、没改谁（issue #75 / T09）。
 *
 * 分歧组的统一是**有方向的覆盖**：选一个副本为准，把它的内容写到其它可写入的副本上。
 * 于是「没有那份独有记录的账号」不会被覆盖——它们只是判不出先后 / 暂时不可写，本次不动。
 * 用户点下确认之前必须知道这两件事：
 *
 * 1. 本次会同步几份（= 真正会写入的目标数，而不是「组里还有几个账号」）；
 * 2. 哪一份不会被覆盖、它有多少条独有记录（否则用户以为「统一了」就全都一样了）。
 *
 * 完成后同理：如果组里仍有独立分支，必须再补一句「它没被修改」，否则界面上一半账号一致、
 * 一半仍不一致，用户无法判断是操作没做完还是本来就不该动。
 *
 * 放在纯函数里是为了让文案可单测：这几句话是**唯一的**「这次改了什么」的说明，
 * 一旦拼错（少写一份、把共同旧版说成独有分支），用户就会按错误的预期点确认。
 */

/** 一个「本次不会被覆盖」的分支：账号名 + 它比共同旧版多几条记录。 */
export interface KeptBranch {
  memberId: string;
  accountName: string;
  extraLines: number;
}

/** 差异条数的展示文案：`共同 12 条 · 本份多 3 条`（条数未知时不编数字）。 */
export function divergenceCountsText(commonLines: number | null | undefined, extraLines: number): string {
  if (commonLines == null) return `本份多 ${extraLines} 条`;
  return `共同 ${commonLines} 条 · 本份多 ${extraLines} 条`;
}

/**
 * 组详情里「每条分支比共同旧版多几条」的查表（下标与 `branches` 一一对应）。
 *
 * 成员 → 多出条数：共同旧版成员是 0 条（它们就是共同旧版本身），分支成员取该分支的
 * `branchExtraLines`。缺字段（老后端）一律当 0：宁可少显示，也不编一个数字出来。
 */
export function extraLinesOfMember(
  detail: SessionGroupDetail,
  memberId: string,
): number {
  const divergence = detail.divergence;
  if (!divergence) return 0;
  const branchIndex = divergence.branches.findIndex((branch) => branch.includes(memberId));
  if (branchIndex < 0) return 0;
  return divergence.branchExtraLines?.[branchIndex] ?? 0;
}

/** 该成员是不是共同旧版本身（共同旧版成员没有「独有记录」）。 */
export function isCommonMember(detail: SessionGroupDetail, memberId: string): boolean {
  return detail.divergence?.commonMemberIds.includes(memberId) ?? false;
}

/**
 * 本次统一**真正会写入**的目标成员 id。
 *
 * 判据：有预览、没有预览错误、内容不是「已经一致」、并且有可用的正文写入模式。
 * 与 `useSessionActions.confirmUnify` 里挑模式的那段逐条对应——那边挑不到模式的目标根本不会
 * 被调用，所以这里也算「不写」。**「确认框说会同步 N 份」必须用这个数**：拿「非一致目标数」
 * 当 N 会把「判不出先后 / 凭据失效、根本写不了」的那些也算进去，于是同一句话里一边说
 * 「会同步 2 份」、一边说「不会覆盖 C」，自相矛盾。
 */
export function writtenMemberIds(plan: Pick<SessionGroupUnifyPlan, "targets">): Set<string> {
  return new Set(
    plan.targets
      .filter((target) => {
        const preview = target.preview;
        if (!preview || target.error) return false;
        if (preview.verdict === "identical") return false;
        return preview.availableModes.some(
          (mode) => mode === "fastForward" || mode === "overwrite" || mode === "unifyOverwrite",
        );
      })
      .map((target) => target.memberId),
  );
}

/**
 * 本次统一**不会覆盖**、但确实有独有记录的分支。
 *
 * 判据三条，缺一不可：
 * - 不是本次的来源（来源本来就保留自己的内容）；
 * - 本次不会写入它（没有预览 / 预览失败 / 判不了先后 → 调用方会拦下确认，或该目标被跳过）；
 * - 它确实比共同旧版多几条（**独有记录**）。内容与来源一致的目标即使不写也没有独有内容，
 *   把它列成「不会覆盖」只会让用户以为还有东西没统一。
 */
export function keptBranchesOf(input: {
  detail: SessionGroupDetail;
  plan: Pick<SessionGroupUnifyPlan, "sourceMemberId" | "targets">;
}): KeptBranch[] {
  const { detail, plan } = input;
  const written = writtenMemberIds(plan);
  return detail.members
    .filter((member) => member.linkState === "active")
    .filter((member) => member.memberId !== plan.sourceMemberId && !written.has(member.memberId))
    .map((member) => ({
      memberId: member.memberId,
      accountName: member.accountName,
      extraLines: extraLinesOfMember(detail, member.memberId),
    }))
    .filter((branch) => branch.extraLines > 0);
}

/** 确认框里那句「不会覆盖谁」；没有这样的分支时为 `null`（那一句整句不出现）。 */
export function unifyKeptNotice(kept: readonly KeptBranch[]): string | null {
  if (kept.length === 0) return null;
  if (kept.length === 1) {
    const [branch] = kept;
    return `不会覆盖「${branch.accountName}」——它有 ${branch.extraLines} 条独有记录`;
  }
  const list = kept
    .map((branch) => `「${branch.accountName}」（${branch.extraLines} 条独有记录）`)
    .join("、");
  return `不会覆盖 ${list}`;
}

/** 确认框的主句：`本次会同步 2 份`；未覆盖说明按需接在后面。 */
export function unifyConfirmText(input: {
  syncCount: number;
  kept: readonly KeptBranch[];
}): string {
  const head = `本次会同步 ${input.syncCount} 份`;
  const tail = unifyKeptNotice(input.kept);
  return tail ? `${head}；${tail}` : `${head}；不会改动其它账号的内容`;
}

/**
 * 统一**完成后**仍未被动到的独立分支（用刷新后的详情重算）。
 *
 * `sourceMemberId` 用来排除「来源所在的那一条」：统一成功后，来源与所有被写入的账号都归到
 * 同一份内容上，剩下的分支才是「用户以为统一了、其实各自还有独有记录」的那些。
 */
export function remainingBranchesAfterUnify(
  detail: SessionGroupDetail,
  sourceMemberId: string,
): KeptBranch[] {
  const divergence = detail.divergence;
  if (!divergence) return [];
  return divergence.branches.flatMap((branch, index) => {
    if (branch.includes(sourceMemberId)) return [];
    const extraLines = divergence.branchExtraLines?.[index] ?? 0;
    if (extraLines <= 0) return [];
    const first = detail.members.find((member) => member.memberId === branch[0]);
    return [{ memberId: branch[0], accountName: first?.accountName ?? "另一份副本", extraLines }];
  });
}

/** 完成后补的那一句：`仍有 1 个独立分支（X，独有 3 条），未被修改`。 */
export function remainingBranchesToast(branches: readonly KeptBranch[]): string | null {
  if (branches.length === 0) return null;
  const items = branches
    .map((branch) => `${branch.accountName}，独有 ${branch.extraLines} 条`)
    .join(" / ");
  return `仍有 ${branches.length} 个独立分支（${items}），未被修改`;
}

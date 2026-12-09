import type { SessionGroupUnifyPlan } from "@/lib/types";

/**
 * 「以此账号为准」确认框的覆盖 / 不受影响清单（ISS-07-B2，纯函数，供弹窗与单测共用）。
 *
 * 口径与 `useSessionActions.confirmUnify` 执行前复核保持同一份：
 * - 可写模式白名单 fastForward / overwrite / unifyOverwrite（见 `blocked-target`）；
 * - `identical` 目标跳过，不进覆盖清单；
 * - `unknown`（基线丢失 / 内容不可验证）不匹配任何写入模式，被阻塞目标清单收走，
 *   这里绝不补一条覆盖模式。
 */

/** 覆盖清单里的单个目标：账号名 + 本次动作档位。 */
export interface UnifyListEntry {
  memberId: string;
  accountName: string;
  action: "追加同步" | "覆盖现有内容" | "覆盖";
}

/** 目标动作档位：fastForward 是追加；ahead / diverge 是覆盖现有内容；其余兜底「覆盖」。 */
function actionOf(target: SessionGroupUnifyPlan["targets"][number]): UnifyListEntry["action"] {
  const verdict = target.preview?.verdict;
  if (verdict === "fastForward") return "追加同步";
  if (verdict === "ahead" || verdict === "diverge") return "覆盖现有内容";
  return "覆盖";
}

/** 会被写入（含追加 / 覆盖）的目标清单；identical 与被阻塞目标不在其中。 */
export function overwriteList(plan: SessionGroupUnifyPlan): UnifyListEntry[] {
  return plan.targets
    .filter((target) =>
      target.preview?.availableModes.some((mode) => mode === "overwrite" || mode === "unifyOverwrite"),
    )
    .map((target) => ({
      memberId: target.memberId,
      accountName: target.accountName,
      action: actionOf(target),
    }));
}

/** 内容相同、本次跳过的目标账号名：确认框单列「不受影响」。 */
export function unchangedTargets(plan: SessionGroupUnifyPlan): string[] {
  return plan.targets
    .filter((target) => target.preview?.verdict === "identical")
    .map((target) => target.accountName);
}

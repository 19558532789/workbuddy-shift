import { useEffect, useState } from "react";
import { Loader2 } from "lucide-react";
import { MessagePreview } from "@/components/message-preview";
import { Button } from "@/components/ui/button";
import * as api from "@/lib/api";
import type { SessionGroupDetail, SessionGroupDivergenceDiff } from "@/lib/types";

/**
 * 「查看差异」按需拉取的逐条记录（issue #75 / T08）。
 *
 * 为什么单独一个文件而不是塞进 `session-group-detail.tsx`：组详情已经是超长组件
 * （成员卡片、连线图、统一确认框都在里面），而「按需读一份分支的逐条差异」是**独立职责**
 * ——它有自己的一次性请求、自己的失败态、自己的展开/收起。放在这里既能被详情复用，
 * 也能在没有整个详情的情况下单测（请求形状与条数文案都不依赖 DOM）。
 */

/** 单个成员的差异请求状态：`loading` / `data` / `error` 三者互斥。 */
export interface MemberDiffState {
  loading: boolean;
  data: SessionGroupDivergenceDiff | null;
  error: string | null;
}

export interface MemberDiffController {
  /** 按成员 id 缓存的状态表；切组 / 切客户端时整表清空。 */
  states: Record<string, MemberDiffState>;
  /** 展开或收起某个成员的差异（已加载则收起，未加载则请求）。 */
  toggle: (memberId: string) => void;
}

/**
 * 差异请求的控制器：只在用户真的点开某个分支成员时才请求。
 *
 * 组详情本身只下发条数（`commonLines` / `branchExtraLines`），上千条分支正文不会跟着
 * 详情一起进载荷。键是成员 id，`detail.client` / `detail.groupId` 变化时整表清空，
 * 避免把上一个组的内容留在屏上。
 *
 * 结果按成员缓存到切组为止：反复展开不必重复请求，同一份正文也不会在两次请求之间变化后
 * 让「条数」和「记录」对不上（后端两次读取之间客户端可能改写过正文）。
 */
export function useGroupMemberDiffs(detail: SessionGroupDetail | null): MemberDiffController {
  const [states, setStates] = useState<Record<string, MemberDiffState>>({});
  const scopeKey = `${detail?.client ?? ""}:${detail?.groupId ?? ""}`;
  useEffect(() => {
    setStates({});
  }, [scopeKey]);

  function setOne(memberId: string, value: MemberDiffState) {
    setStates((previous) => ({ ...previous, [memberId]: value }));
  }

  function toggle(memberId: string) {
    if (!detail) return;
    const entry = states[memberId];
    if (entry?.loading) return;
    if (entry?.data) {
      // 「收起差异」：只丢掉已展开的记录，不重新请求（下次展开仍按需拉取）。
      setStates((previous) => {
        const next = { ...previous };
        delete next[memberId];
        return next;
      });
      return;
    }
    setOne(memberId, { loading: true, data: null, error: null });
    void api
      .getSessionGroupDivergenceDiff({
        client: detail.client,
        groupId: detail.groupId,
        memberId,
        // 详情里的 `variantScope` 是 `null | WbVariant`，请求参数只接受 `undefined | WbVariant`。
        variantScope: detail.variantScope ?? undefined,
      })
      .then((data) => setOne(memberId, { loading: false, data, error: null }))
      // 失败只落在该成员自己的条目里（`role="alert"`），不影响整块详情。
      .catch((error: unknown) =>
        setOne(memberId, { loading: false, data: null, error: api.asError(error) }),
      );
  }

  return { states, toggle };
}

/**
 * 一个分支成员的「查看差异」区块。
 *
 * 只对**有独有记录的分支成员**渲染（调用方已按 `branchExtraLines > 0` 过滤）：
 * 共同旧版成员没有「多出的记录」，因此不给入口。
 */
export function MemberDiffSection(props: {
  memberId: string;
  /** 该成员比共同旧版多几条（来自组详情的 `branchExtraLines`）。 */
  extraLines: number;
  state: MemberDiffState | undefined;
  onToggle: (memberId: string) => void;
}) {
  const { state } = props;
  return (
    <div data-view-diff className="space-y-1.5">
      <Button
        variant="outline"
        size="sm"
        className="h-7 px-2 text-xs"
        disabled={state?.loading}
        onClick={() => props.onToggle(props.memberId)}
      >
        {state?.loading ? <Loader2 className="size-3.5 animate-spin" /> : null}
        {state?.data ? "收起差异" : `查看差异（多 ${props.extraLines} 条）`}
      </Button>
      {state?.error && (
        <p role="alert" className="break-words text-[11px] leading-4 text-danger">
          读取差异失败：{state.error}
        </p>
      )}
      {state?.data &&
        (state.data.records.length > 0 ? (
          <div className="max-h-56 space-y-2 overflow-y-auto rounded-md bg-warning-soft/60 p-2">
            <p>
              本份比共同旧版多 {state.data.extraLines} 条
              {state.data.truncated ? `（仅显示前 ${state.data.records.length} 条）` : ""}：
            </p>
            {state.data.records.map((item, diffIndex) => (
              // speaker 单独一行：正文按 Markdown 渲染（表格 / 代码 / 列表），
              // 与说话人混在同一段会让首件块状内容和名字挤在一行。
              <div key={diffIndex} className="min-w-0 space-y-1">
                <p className="break-words font-medium text-foreground">{item.speaker}：</p>
                <MessagePreview text={item.text} />
              </div>
            ))}
          </div>
        ) : (
          <p className="text-[11px] leading-4">
            {state.data.reason ??
              (state.data.isCommonBase
                ? "这份就是共同旧版，没有多出的记录。"
                : "本份没有可展示的多余记录。")}
          </p>
        ))}
    </div>
  );
}

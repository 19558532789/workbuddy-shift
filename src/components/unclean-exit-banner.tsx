import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { TriangleAlert, X } from "lucide-react";

import * as api from "@/lib/api";
import { cn } from "@/lib/utils";

/** 后端 `unclean-exit` 事件负载（与 core `UncleanExit` 同形）。 */
export type UncleanExitPayload = {
  /** 上次异常退出时正在执行的操作名（如「复制会话」「同步会话」「切换账号」）。 */
  operation: string;
  /** 开始时间（毫秒，core `now_ms` 口径）；标记损坏时为 0。 */
  startedAt: number;
  /** 首要建议动作。 */
  suggestion: "viewLogs" | "retryOperation";
};

/** 事件名：与 Rust 侧 `src-tauri/src/lib.rs` 的 `unclean-exit` 逐字一致，改一处必须同步另一处。 */
export const UNCLEAR_EXIT_EVENT = "unclean-exit";

/** 切换账号类操作回账号页；复制 / 同步回关联会话页。只跳入口，不自动重放上次的写入。 */
function retryRoute(operation: string): string {
  return operation === "切换账号" ? "/" : "/sessions";
}

type BannerContentProps = {
  record: UncleanExitPayload | null;
  dismissed: boolean;
  insetForTitleBar: boolean;
  onViewLogs: () => void;
  onRetry: () => void;
  onDismiss: () => void;
};

/**
 * 纯展示部分：事件订阅与关闭状态在外层 [`UncleanExitBanner`]，便于单测覆盖
 * 「有记录显示 / 无记录不显示 / 关闭后不再出现」三态。
 */
export function BannerContent({
  record,
  dismissed,
  insetForTitleBar,
  onViewLogs,
  onRetry,
  onDismiss,
}: BannerContentProps) {
  if (!record || dismissed) {
    return null;
  }

  const actionClass =
    "-mr-1 shrink-0 rounded-md px-1.5 text-[11px] text-warning transition-colors hover:bg-foreground/[0.06] focus-visible:ring-2 focus-visible:ring-warning-border focus-visible:outline-none";

  return (
    <div
      data-unclean-exit-banner="true"
      role="alert"
      className={cn(
        "flex shrink-0 items-start gap-2 border-b border-warning-border bg-warning-soft px-4 py-1.5 text-[11px] leading-5 text-warning",
        insetForTitleBar && "mt-8",
      )}
    >
      <TriangleAlert className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
      <p className="min-w-0 flex-1">
        上次的{record.operation}没有正常结束。可以先查看日志定位原因，或回到对应入口重新尝试；不会自动重放上次的写入。
      </p>
      <button type="button" className={actionClass} onClick={onViewLogs}>
        查看日志
      </button>
      <button type="button" className={actionClass} onClick={onRetry}>
        重新尝试
      </button>
      <button
        type="button"
        aria-label="关闭此提醒"
        className={cn(actionClass, "p-1")}
        onClick={onDismiss}
      >
        <X className="size-3.5" aria-hidden="true" />
      </button>
    </div>
  );
}

/**
 * 上次异常退出的顶部横幅（ISS-06）。
 *
 * - 订阅 Tauri 启动时投递的 `unclean-exit` 事件；WebUI 没有事件通道，直接不订阅；
 * - 「查看日志」打开本机错误日志位置；「重新尝试」只跳到对应入口，不自动重放写入；
 * - 关闭后本次启动不再出现（标记已在启动时被消费，下次重启不会重复提示）。
 */
export function UncleanExitBanner({ insetForTitleBar }: { insetForTitleBar: boolean }) {
  const navigate = useNavigate();
  const [record, setRecord] = useState<UncleanExitPayload | null>(null);
  const [dismissed, setDismissed] = useState(false);

  useEffect(() => {
    if (api.isWebui()) return;

    let disposed = false;
    let unlisten: (() => void) | undefined;
    void api
      .listenDesktopEvent<UncleanExitPayload>(UNCLEAR_EXIT_EVENT, (payload) => {
        // StrictMode 开发态「挂载 → 卸载 → 再挂载」：订阅回调在清理之后到达时不得写状态。
        if (disposed) return;
        if (!payload?.operation) return;
        setRecord(payload);
      })
      .then((fn) => {
        if (disposed) {
          fn();
          return;
        }
        unlisten = fn;
      })
      .catch(() => {
        // 事件通道不可用（非 Tauri 宿主 / 权限收紧）：静默放弃，横幅不是错误出口。
      });

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  return (
    <BannerContent
      record={record}
      dismissed={dismissed}
      insetForTitleBar={insetForTitleBar}
      onViewLogs={() => {
        api.revealErrorLog().catch(() => {
          // 打开日志位置失败不阻断横幅；用户可从设置页再进。
        });
      }}
      onRetry={() => {
        if (record) navigate(retryRoute(record.operation));
      }}
      onDismiss={() => setDismissed(true)}
    />
  );
}

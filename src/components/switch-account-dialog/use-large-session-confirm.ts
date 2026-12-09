import { useCallback, useState } from "react";

import type { NeedsConfirmItem } from "@/lib/types";

interface LargeConfirmState {
  items: NeedsConfirmItem[];
  /** 确认后带 `confirmLargeSessions: true` 重跑本次请求的闭包。 */
  retry: () => void;
}

/**
 * 大文件预检确认框的状态机（ISS-04）：
 *
 * - 回执里有待确认项 → `inspect` 拦下，把「带 confirm=true 重试」的闭包备好，`blocked` 非空；
 * - 点「仍然继续」→ 跑 `retry`（确认重试）；点「取消」/ Esc / 遮罩 → 清空，不发第二次请求；
 * - 重试回执再次有待确认项时，由调用方再次 `inspect`（避免一轮确认掩盖后续大项）。
 *
 * 纯状态编排：不碰 API、不读 DOM；请求与回执判定都在调用方。
 */
export function useLargeSessionConfirm() {
  const [blocked, setBlocked] = useState<LargeConfirmState | null>(null);

  /**
   * @returns `true` = 有待确认项、已拦下（调用方停止成功收尾）；`false` = 回执无需确认。
   */
  const inspect = useCallback((items: NeedsConfirmItem[], retry: () => void): boolean => {
    if (items.length === 0) return false;
    setBlocked({ items, retry });
    return true;
  }, []);

  const confirm = useCallback(() => {
    setBlocked((current) => {
      current?.retry();
      return null;
    });
  }, []);

  const cancel = useCallback(() => setBlocked(null), []);

  return { blocked, inspect, confirm, cancel };
}

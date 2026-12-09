/**
 * 账号页的「续期所有权」控制器：快照加载、轮询与安全交接。
 *
 * 只读 + 低频（页面可见时每 60 秒重读一次，恢复可见时立即重读）：账号所有权由后台刷新 &
 * 官方客户端行为共同推进，账号页需要跟上，但不订阅任何写事件。
 *
 * 安全交接失败时把后端的中文恢复步骤**原样**展示（交给 toast description），前端不加工、
 * 不根据 owner 猜 OAuth 步骤。
 */

import { useCallback, useMemo, useRef, useState } from "react";
import { toast } from "sonner";

import { useVisibleInterval } from "@/hooks/use-visible-interval";
import * as api from "@/lib/api";
import { asError } from "@/lib/api/core";
import { claimRenewalHandoff, getRenewalOwnership } from "@/lib/api/renewal";
import type {
  RenewalOwnershipMap,
  RenewalOwnershipSnapshot,
  RenewalRole,
} from "@/lib/types";

import { ownershipMap } from "../renewal-ownership";

export interface RenewalOwnershipController {
  snapshot: RenewalOwnershipSnapshot | null;
  map: RenewalOwnershipMap;
  role: RenewalRole | null;
  /** 首次加载中（已有快照后的轮询不置 true，避免状态条闪烁）。 */
  loading: boolean;
  /** 读取失败原因；失败时 `snapshot` 可能仍是上一份成功快照。 */
  error: string | null;
  /** 正在执行安全交接的账号 id。 */
  claimingId: string | null;
  /** 最近一次安全交接失败的原因（后端中文恢复步骤）；成功或重新发起时清空。 */
  claimError: string | null;
  /** 立即重读快照（刷新按钮 / 交接完成后自动调用）。 */
  refresh: () => void;
  /** 发起安全交接（点击即调用；内部防重入）。 */
  claim: (accountId: string) => void;
}

export function useRenewalOwnership(intervalMs = 60_000): RenewalOwnershipController {
  const [snapshot, setSnapshot] = useState<RenewalOwnershipSnapshot | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [claimingId, setClaimingId] = useState<string | null>(null);
  const [claimError, setClaimError] = useState<string | null>(null);
  const inFlight = useRef(false);

  const load = useCallback(async (): Promise<void> => {
    // 演示 / 截图模式没有后端：不发起请求，也不把「读不到」显示成错误。
    if (api.isDemoMode()) {
      setLoading(false);
      return;
    }
    if (inFlight.current) return;
    inFlight.current = true;
    try {
      const next = await getRenewalOwnership();
      setSnapshot(next);
      setError(null);
    } catch (caught) {
      setError(asError(caught));
    } finally {
      inFlight.current = false;
      setLoading(false);
    }
  }, []);

  const refresh = useCallback(() => {
    void load();
  }, [load]);

  // 页面可见时按 60 秒重读；挂载 / 恢复可见会立即执行一次（useVisibleInterval 的语义）。
  useVisibleInterval(refresh, intervalMs);

  const claim = useCallback(
    (accountId: string): void => {
      if (claimingId !== null) return;
      setClaimingId(accountId);
      setClaimError(null);
      void (async () => {
        try {
          await claimRenewalHandoff(accountId);
          toast.success("已完成安全交接", {
            description:
              "该账号的凭据所有权已交给本机（只 adopt 新一代凭据，不发网络请求）；卡片状态即将刷新。",
          });
        } catch (caught) {
          const message = asError(caught);
          setClaimError(message);
          toast.error("安全交接未完成", { description: message });
        } finally {
          setClaimingId(null);
          // 成功与失败都重读：失败时后端可能已写入一条 owner 迁移（如 handoff_pending），
          // 界面必须以后端状态为准，不能停在点击前的旧快照。
          await load();
        }
      })();
    },
    [claimingId, load],
  );

  const map = useMemo(() => ownershipMap(snapshot) as RenewalOwnershipMap, [snapshot]);

  return {
    snapshot,
    map,
    role: snapshot?.role ?? null,
    loading,
    error,
    claimingId,
    claimError,
    refresh,
    claim,
  };
}

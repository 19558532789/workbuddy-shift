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

import { handoffOutcome, ownershipMap } from "../renewal-ownership";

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
  // 交接的防重入必须用 ref：`claimingId` 是异步状态，同一 tick 的两次点击都会读到 null。
  const claimingRef = useRef(false);
  // 读取序号：轮询与交接后的重读可能并发，只允许「最后发出」的那次覆盖界面状态，
  // 否则一个更早发出的轮询后返回，会把刚刚交接成功的结果又盖回「官方客户端持有」。
  const readSeq = useRef(0);

  const readSnapshot = useCallback(async (): Promise<RenewalOwnershipSnapshot> => {
    const ticket = readSeq.current + 1;
    readSeq.current = ticket;
    const next = await getRenewalOwnership();
    if (ticket === readSeq.current) {
      setSnapshot(next);
      setError(null);
    }
    return next;
  }, []);

  const load = useCallback(async (): Promise<RenewalOwnershipSnapshot | null> => {
    // 演示 / 截图模式没有后端：不发起请求，也不把「读不到」显示成错误。
    if (api.isDemoMode()) {
      setLoading(false);
      return null;
    }
    if (inFlight.current) return null;
    inFlight.current = true;
    try {
      return await readSnapshot();
    } catch (caught) {
      setError(asError(caught));
      return null;
    } finally {
      inFlight.current = false;
      setLoading(false);
    }
  }, [readSnapshot]);

  const refresh = useCallback(() => {
    void load();
  }, [load]);

  // 页面可见时按 60 秒重读；挂载 / 恢复可见会立即执行一次（useVisibleInterval 的语义）。
  useVisibleInterval(refresh, intervalMs);

  const claim = useCallback(
    (accountId: string): void => {
      if (claimingRef.current) return;
      claimingRef.current = true;
      setClaimingId(accountId);
      setClaimError(null);
      void (async () => {
        let failure: string | null = null;
        try {
          await claimRenewalHandoff(accountId);
        } catch (caught) {
          failure = asError(caught);
        }
        // 以后端状态为准：RPC 抛错也可能已经写入了所有权（写盘成功后返回途中失败），
        // 只有「读回来的状态仍是官方客户端持有」才算没交接成功。这样不会再出现
        // 「卡片已经变成本机负责续期、右下角却弹安全交接未完成」（实机 2026-12-10）。
        let next: RenewalOwnershipSnapshot | null = null;
        try {
          next = await readSnapshot();
        } catch (caught) {
          if (failure === null) failure = asError(caught);
        }
        const entry = next?.accounts.find((item) => item.accountId === accountId);
        const outcome = handoffOutcome(entry, failure);
        if (outcome.kind === "success") {
          setClaimError(null);
          toast.success("已完成安全交接", {
            description:
              "该账号的凭据所有权已交给本机（只 adopt 新一代凭据，不发网络请求）；卡片状态已刷新。",
          });
        } else if (outcome.kind === "failure") {
          setClaimError(outcome.message);
          toast.error("安全交接未完成", { description: outcome.message });
        } else {
          setClaimError("安全交接已提交，但状态尚未更新；请稍后刷新账号页。");
          toast.message("安全交接已提交", {
            description: "所有权状态尚未更新，请稍后刷新账号页。",
          });
        }
        setClaimingId(null);
        claimingRef.current = false;
      })();
    },
    [readSnapshot],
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

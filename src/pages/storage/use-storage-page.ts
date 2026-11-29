import { useCallback, useEffect, useRef, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import {
  invalidateStorageCache,
  isStorageScanCacheFresh,
  loadStorageScan,
  loadStorageSessions,
  loadStorageTrash,
  readStorageScanCache,
  readStorageSessionsCache,
  readStorageTrashCache,
} from "@/lib/storage-cache";
import type {
  StorageCleanPlan,
  StorageCleanResult,
  StorageCleanTarget,
  StorageScan,
  StorageSession,
  StorageTrashPayload,
} from "@/lib/types";

import { formatCleanSize } from "./format";
import { useCleanDialog } from "./use-clean-dialog";

/** 外部删除重校验的防抖时长：页面 focus / 可见性变化后 3 秒才查一次。 */
const REVALIDATE_DEBOUNCE_MS = 3000;
/** 单次重校验的会话上限（core 侧硬上限 100，分类另算一次请求）。 */
const REVALIDATE_SESSIONS = 80;
/** 总览渲染后的空闲预取延迟（第三轮第 6 条 6.4：1–2 秒）。 */
const PREFETCH_DELAY_MS = 1200;
/** 受保护项后台补算的轮询间隔与上限（拿到完整总量就停）。 */
const PENDING_POLL_MS = 2500;
const PENDING_POLL_LIMIT = 15;

/** 页签：决定「按需加载」的时机。 */
export type StorageTab = "categories" | "sessions" | "trash";

interface UseStoragePage {
  scan: StorageScan | null;
  sessions: StorageSession[] | null;
  /** 一键清理冗余副本会删掉的条数（服务端算，与 `redundantAll` 同源）。 */
  redundantCleanable: number;
  trash: StorageTrashPayload | null;
  /** 总览（首屏）加载中。 */
  scanLoading: boolean;
  /** 会话资产加载中（tab 内小 loader，不阻塞整页）。 */
  sessionsLoading: boolean;
  /** 回收站加载中。 */
  trashLoading: boolean;
  /** 总览错误：整页提示条。 */
  error: string | null;
  /** 会话资产错误：tab 内提示 + 重试。 */
  sessionsError: string | null;
  /** 回收站错误：tab 内提示 + 重试。 */
  trashError: string | null;
  /** 写入请求进行中：只有它禁用操作按钮（R7-06）。 */
  busy: boolean;
  /** 后台静默刷新进行中：不阻塞交互，不禁用按钮（R7-06）。 */
  refreshing: boolean;
  presence: Record<string, string>;
  lastRevalidatedAt: number | null;
  plan: StorageCleanPlan | null;
  dialogOpen: boolean;
  /** 本批是否为「清理残留文件」：决定确认框要不要显示「同时删除数据库行」复选框。 */
  residualBatch: boolean;
  /** 确认框复选框的当前值；每开一批都重置为 `false`（默认不删行）。 */
  deleteRow: boolean;
  /** 「重新扫描」：只刷新已加载的 scope。 */
  refresh: () => Promise<void>;
  /** 页签切换：按需加载尚未拉过的数据。 */
  selectTab: (tab: StorageTab) => void;
  retrySessions: () => Promise<void>;
  retryTrash: () => Promise<void>;
  previewClean: (targets: StorageCleanTarget[]) => Promise<void>;
  /** 「清理残留文件」：只勾 `softDeleted && files > 0` 的会话，默认不删数据库行。 */
  previewResidualClean: () => Promise<void>;
  /** 「清理全部已删除行」（R7-07）：只勾当前档位 `softDeleted` 行，一律删数据库行。 */
  previewSoftDeletedRowClean: () => Promise<void>;
  /** 切换「同时删除数据库行」：勾上会重算 dry-run 计划，让确认框里的行数跟着变。 */
  changeDeleteRow: (deleteRow: boolean) => Promise<void>;
  closeDialog: () => void;
  confirmClean: () => Promise<void>;
  restore: (id: string) => Promise<void>;
  purge: (id: string) => Promise<void>;
  purgeAll: () => Promise<void>;
  reveal: (path: string, mode: "select" | "open", scope?: "storage" | "cwd") => Promise<void>;
}

/**
 * 存储管理页的数据编排（第三轮第 6 条 6.3）。
 *
 * 加载策略：
 * - 挂载只拉**总览**（首帧用客户端缓存，超过 60 秒后台刷新）；
 * - 会话资产 / 回收站切到对应页签才拉（tab 内 loader），总览渲染后空闲 1.2 秒预取；
 * - 清理 / 恢复 / 清空后作废客户端缓存并刷新当前 scope；
 * - 外部删除同步：focus / visibility 变化防抖 3 秒，只校验分类 + 前 80 条会话。
 */
export function useStoragePage(): UseStoragePage {
  // 首帧直接用缓存（stale-while-revalidate）：有缓存就不显示整页骨架。
  const [scan, setScan] = useState<StorageScan | null>(() => readStorageScanCache());
  const [sessions, setSessions] = useState<StorageSession[] | null>(() => {
    const cached = readStorageSessionsCache();
    return cached === null ? null : cached.sessions;
  });
  const [redundantCleanable, setRedundantCleanable] = useState(
    () => readStorageSessionsCache()?.redundantCleanable ?? 0,
  );
  const [trash, setTrash] = useState<StorageTrashPayload | null>(() => readStorageTrashCache());
  const [scanLoading, setScanLoading] = useState(true);
  const [sessionsLoading, setSessionsLoading] = useState(false);
  const [trashLoading, setTrashLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [sessionsError, setSessionsError] = useState<string | null>(null);
  const [trashError, setTrashError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [presence, setPresence] = useState<Record<string, string>>({});
  const [lastRevalidatedAt, setLastRevalidatedAt] = useState<number | null>(null);
  const sessionsRef = useRef<StorageSession[]>([]);
  sessionsRef.current = sessions ?? [];
  /** 当前页签，供「重新扫描」决定刷新哪些 scope。 */
  const tabRef = useRef<StorageTab>("categories");
  /** 已加载过的 scope：决定「重新扫描」要不要顺便拉会话 / 回收站。 */
  const loadedRef = useRef({ sessions: false, trash: false });

  /**
   * 拉总览。
   *
   * `silent` 为真时不碰任何 loading / error 状态（R7-06 的后台静默刷新）：
   * 刷新失败只由调用方写日志，界面保留旧数字，不弹错、不阻塞。
   */
  const loadScan = useCallback(async (force: boolean, silent = false) => {
    if (!silent) {
      setScanLoading(true);
      setError(null);
    }
    try {
      const nextScan = await loadStorageScan({ force });
      setScan(nextScan);
    } catch (cause) {
      // 静默模式把错误抛给后台刷新（由它只写日志）；非静默模式转成界面错误，不再外抛，
      // 避免 `void loadScan()` 这类调用产生未处理的 rejection。
      if (silent) throw cause;
      setError(api.asError(cause));
    } finally {
      if (!silent) setScanLoading(false);
    }
  }, []);

  const loadSessions = useCallback(async (force: boolean, silent = false) => {
    if (!silent) {
      setSessionsLoading(true);
      setSessionsError(null);
    }
    try {
      const payload = await loadStorageSessions({ force });
      setSessions(payload.sessions);
      setRedundantCleanable(payload.redundantCleanable ?? 0);
      loadedRef.current.sessions = true;
    } catch (cause) {
      if (silent) throw cause;
      setSessionsError(api.asError(cause));
    } finally {
      if (!silent) setSessionsLoading(false);
    }
  }, []);

  const loadTrash = useCallback(async (force: boolean, silent = false) => {
    if (!silent) {
      setTrashLoading(true);
      setTrashError(null);
    }
    try {
      const payload = await loadStorageTrash({ force });
      setTrash(payload);
      loadedRef.current.trash = true;
    } catch (cause) {
      if (silent) throw cause;
      setTrashError(api.asError(cause));
    } finally {
      if (!silent) setTrashLoading(false);
    }
  }, []);

  /** 「重新扫描」：强制刷新当前已加载的 scope（未加载的不主动拉，避免又把整棵树跑一遍）。 */
  const refresh = useCallback(async () => {
    const tasks: Promise<void>[] = [loadScan(true)];
    if (loadedRef.current.sessions || tabRef.current === "sessions") {
      tasks.push(loadSessions(true));
    }
    if (loadedRef.current.trash || tabRef.current === "trash") {
      tasks.push(loadTrash(true));
    }
    await Promise.all(tasks);
  }, [loadScan, loadSessions, loadTrash]);

  const selectTab = useCallback(
    (tab: StorageTab) => {
      tabRef.current = tab;
      if (tab === "sessions" && sessionsRef.current.length === 0 && !loadedRef.current.sessions) {
        void loadSessions(false);
      }
      if (tab === "trash" && !loadedRef.current.trash) {
        void loadTrash(false);
      }
    },
    [loadSessions, loadTrash],
  );

  // 挂载：只有总览必须等。缓存还新鲜时也不跳过 —— 首帧已经用缓存渲染，
  // 这里只做 60 秒 TTL 内的「不重复请求」判断。
  useEffect(() => {
    const cached = readStorageScanCache();
    if (cached !== null && isStorageScanCacheFresh()) {
      setScan(cached);
      setScanLoading(false);
      return;
    }
    void loadScan(false);
  }, [loadScan]);

  // 总览就绪后空闲预取会话资产与回收站：切页签时基本是「即时」的。
  // 演示模式跳过（没有真实后端）；卸载时取消定时器。
  useEffect(() => {
    if (scan === null || api.isDemoMode()) return;
    const timer = setTimeout(() => {
      if (!loadedRef.current.sessions && sessionsRef.current.length === 0) {
        void loadSessions(false);
      }
      if (!loadedRef.current.trash) {
        void loadTrash(false);
      }
    }, PREFETCH_DELAY_MS);
    return () => {
      clearTimeout(timer);
    };
  }, [scan, loadSessions, loadTrash]);

  // 受保护项还在后台计量：轻量轮询到完整值（最多 15 次，不做无限轮询）。
  useEffect(() => {
    if (scan?.protectedPending !== true) return;
    let attempts = 0;
    let cancelled = false;
    const tick = window.setInterval(() => {
      attempts += 1;
      if (cancelled || attempts > PENDING_POLL_LIMIT) {
        window.clearInterval(tick);
        return;
      }
      // 只刷总览，且走缓存层（服务端在受保护项补齐后会重建快照）。
      void loadStorageScan()
        .then((next) => {
          if (cancelled) return;
          setScan(next);
          if (next.protectedPending !== true) window.clearInterval(tick);
        })
        .catch(() => {
          window.clearInterval(tick);
        });
    }, PENDING_POLL_MS);
    return () => {
      cancelled = true;
      window.clearInterval(tick);
    };
  }, [scan?.protectedPending]);

  // 外部删除同步：不监听文件系统，只在用户切回页面时按当前一页校验。
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | null = null;
    const run = async () => {
      const current = sessionsRef.current;
      if (current.length === 0) return;
      const sessionTargets = current
        .slice(0, REVALIDATE_SESSIONS)
        .map((session) => `session:${session.id}`);
      const categoryTargets = (scan?.categories ?? []).map((category) => `category:${category.id}`);
      try {
        const [sessionResult, categoryResult] = await Promise.all([
          api.storageRevalidate(sessionTargets),
          categoryTargets.length > 0
            ? api.storageRevalidate(categoryTargets)
            : Promise.resolve({ items: [] }),
        ]);
        setPresence((previous) => {
          const next = { ...previous };
          for (const item of sessionResult.items) {
            const id = item.target.startsWith("session:") ? item.target.slice(8) : "";
            if (id && item.presence) next[id] = item.presence;
          }
          return next;
        });
        setScan((previous) => {
          if (!previous) return previous;
          const byId = new Map(categoryResult.items.map((item) => [item.target, item]));
          return {
            ...previous,
            categories: previous.categories.map((category) => {
              const item = byId.get(`category:${category.id}`);
              return item ? { ...category, bytes: item.bytes, files: item.files } : category;
            }),
          };
        });
        setLastRevalidatedAt(Date.now());
      } catch {
        // 重校验失败不打扰用户：保留上一次数字，下次 focus 再试。
      }
    };
    const schedule = () => {
      if (document.visibilityState !== "visible") return;
      if (timer) clearTimeout(timer);
      timer = setTimeout(() => {
        timer = null;
        void run();
      }, REVALIDATE_DEBOUNCE_MS);
    };
    window.addEventListener("focus", schedule);
    document.addEventListener("visibilitychange", schedule);
    return () => {
      if (timer) clearTimeout(timer);
      window.removeEventListener("focus", schedule);
      document.removeEventListener("visibilitychange", schedule);
    };
    // `scan.categories` 只用于拼 targets；分类数量变化时重新挂载监听没有副作用。
  }, [scan?.categories]);

  /**
   * 写入成功后的后台静默刷新（R7-06）：
   * - 不置 `busy`：刷新期间操作按钮仍可点，交互不被阻塞；
   * - 串行 `loadSessions(true)` → `loadScan(true)`，回收站只在当前页签是回收站时刷；
   * - 失败只写日志，不弹错、不抛给调用方。
   *
   * 乐观摘行 / 子项存在性更新由 [`applyCleanResult`] 在写请求返回后立即完成，不等这次刷新。
   */
  const refreshAfterWrite = useCallback(async () => {
    invalidateStorageCache("all");
    loadedRef.current.sessions = true;
    setRefreshing(true);
    try {
      // 静默：不置 loading、不写 error 状态，失败只落到下面的 console.error。
      await loadSessions(true, true);
      await loadScan(true, true);
      if (tabRef.current === "trash") {
        // 回收站只在用户正看着它时刷新：否则白扫一遍备份目录。
        loadedRef.current.trash = true;
        await loadTrash(true, true);
      }
    } catch (cause) {
      // 静默刷新失败不打扰用户：保留上一次本地状态，下次「重新扫描」或切页签再校正。
      console.error("[storage] 写入后后台静默刷新失败", cause);
    } finally {
      setRefreshing(false);
    }
  }, [loadScan, loadSessions, loadTrash]);

  /**
   * 清理结果的乐观落表（R7-06）：写请求一返回就按 `sessionIds` 摘行、按
   * `movedSessionIds` 把子项标记为不存在，并就地扣减总览数字，不等后台刷新。
   *
   * `targets` 是这一批实际提交的目标：整分类清理成功时把该分类的 bytes / files 直接置零，
   * 用户不用等重扫就能看到「已经空了」。（`categories` 的精确值仍由后台静默刷新校正。）
   */
  const applyCleanResult = useCallback((result: StorageCleanResult, targets: StorageCleanTarget[]) => {
    const cleanedCategoryIds = new Set(
      targets.flatMap((target) => (target.kind === "category" ? [target.id] : [])),
    );
    // 有失败项时分类可能只删掉一部分，置零会撒谎；这时只靠后台刷新校正。
    const zeroCategories = result.failures.length === 0;
    setSessions((current) => {
      if (current === null) return null;
      const removed = new Set(result.sessionIds);
      const moved = new Set(result.movedSessionIds);
      return current
        .filter((session) => !removed.has(session.id))
        .map((session) => {
          if (!moved.has(session.id)) return session;
          return {
            ...session,
            bytes: 0,
            files: 0,
            entries: session.entries.map((entry) => ({ ...entry, exists: false })),
          };
        });
    });
    setScan((previous) => {
      if (previous === null) return null;
      const totals = {
        bytes: Math.max(0, previous.totals.bytes - result.bytes),
        files: Math.max(0, previous.totals.files - result.files),
      };
      const sessionsUsage = {
        bytes: Math.max(0, previous.sessions.bytes - result.bytes),
        files: Math.max(0, previous.sessions.files - result.files),
      };
      const categories =
        zeroCategories && cleanedCategoryIds.size > 0
          ? previous.categories.map((category) =>
              cleanedCategoryIds.has(category.id)
                ? { ...category, bytes: 0, files: 0, units: 0 }
                : category,
            )
          : previous.categories;
      return { ...previous, totals, categories, sessions: { ...previous.sessions, ...sessionsUsage } };
    });
  }, []);

  /**
   * 清理确认流程（dry-run → 确认 → 执行 → 回收站）。
   *
   * 状态与动作都在 `use-clean-dialog.ts`：它们只依赖「已加载的会话资产」与「写入后刷新」，
   * 与这里的加载 / 预取 / 重校验无关。`busy` 仍由本 hook 持有并传下去，
   * 避免两套 loading 互相把对方的禁用解掉。
   */
  const clean = useCleanDialog({
    sessions: sessions ?? [],
    onDone: refreshAfterWrite,
    applyResult: applyCleanResult,
    setBusy,
  });

  const restore = useCallback(
    async (id: string) => {
      setBusy(true);
      try {
        const result = await api.storageTrashRestore(id);
        if (result.failures.length > 0) {
          toast.warning(
            `恢复 ${result.restoredFiles} 个文件 / ${result.restoredRows} 行，${result.failures.length} 项失败`,
            { description: result.failures[0]?.error },
          );
        } else {
          toast.success(`已恢复 ${result.restoredFiles} 个文件 / ${result.restoredRows} 行`);
        }
      } catch (cause) {
        toast.error("恢复失败", { description: api.asError(cause) });
        return;
      } finally {
        // R7-06：写请求一返回就解锁界面，后台静默刷新不阻塞交互。
        setBusy(false);
      }
      void refreshAfterWrite();
    },
    [refreshAfterWrite],
  );

  const purge = useCallback(
    async (id: string) => {
      setBusy(true);
      try {
        const result = await api.storageTrashPurge(id);
        toast.success(`已彻底删除，释放 ${formatCleanSize(result.bytes)}`);
      } catch (cause) {
        toast.error("彻底删除失败", { description: api.asError(cause) });
        return;
      } finally {
        setBusy(false);
      }
      void refreshAfterWrite();
    },
    [refreshAfterWrite],
  );

  const purgeAll = useCallback(async () => {
    setBusy(true);
    try {
      await api.storageTrashPurge();
      toast.success("回收站已清空");
    } catch (cause) {
      toast.error("清空回收站失败", { description: api.asError(cause) });
      return;
    } finally {
      setBusy(false);
    }
    void refreshAfterWrite();
  }, [refreshAfterWrite]);

  /**
   * 定位到文件管理器。
   *
   * `scope: "cwd"` 用于会话「工作目录」：只读打开任意绝对目录（后端拒绝 UNC / 设备 /
   * 相对路径，且不执行目标文件）。`fellBack` 为真时提示「已打开最近的上层目录」。
   */
  const reveal = useCallback(
    async (path: string, mode: "select" | "open", scope: "storage" | "cwd" = "storage") => {
      if (!path) {
        toast.error("没有可定位的路径");
        return;
      }
      try {
        const result = await api.storageReveal(path, mode, scope);
        if (result.fellBack) {
          toast.info("目录不存在，已打开最近的上层目录", {
            description: result.path,
          });
        }
      } catch (cause) {
        toast.error("定位失败", { description: api.asError(cause) });
      }
    },
    [],
  );

  return {
    scan,
    sessions,
    redundantCleanable,
    trash,
    scanLoading,
    sessionsLoading,
    trashLoading,
    error,
    sessionsError,
    trashError,
    busy,
    refreshing,
    presence,
    lastRevalidatedAt,
    ...clean,
    refresh,
    selectTab,
    retrySessions: () => loadSessions(true),
    retryTrash: () => loadTrash(true),
    restore,
    purge,
    purgeAll,
    reveal,
  };
}

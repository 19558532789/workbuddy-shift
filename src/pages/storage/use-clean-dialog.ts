import { useCallback, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import type {
  StorageCleanPlan,
  StorageCleanResult,
  StorageCleanTarget,
  StorageSession,
} from "@/lib/types";

import { formatCleanSize } from "./format";
import { residualTargets, withDeleteRow } from "./residual";

interface UseCleanDialogOptions {
  /** 已加载的会话资产：`清理残留文件` 的取数来源（不自己再拉一遍）。 */
  sessions: StorageSession[];
  /** 写入成功后刷新各 scope（作废客户端缓存 + 重新拉取）。 */
  onDone: () => Promise<void>;
  /**
   * 与页面共用同一个 `busy`。
   *
   * 页面上的「重新扫描 / 恢复 / 清空回收站」都会置忙；这里如果再自己维护一份，
   * 两个 loading 会互相覆盖（一个先结束就把另一个的禁用解掉了）。
   */
  setBusy: (busy: boolean) => void;
}

/** 清理确认流程对外暴露的状态与动作。 */
export interface CleanDialogState {
  plan: StorageCleanPlan | null;
  dialogOpen: boolean;
  /** 本批是否为「清理残留文件」：决定确认框要不要显示「同时删除数据库行」复选框。 */
  residualBatch: boolean;
  /** 复选框的当前值；每开一批都重置为 `false`（默认不删行）。 */
  deleteRow: boolean;
  previewClean: (targets: StorageCleanTarget[]) => Promise<void>;
  previewResidualClean: () => Promise<void>;
  changeDeleteRow: (deleteRow: boolean) => Promise<void>;
  closeDialog: () => void;
  confirmClean: () => Promise<void>;
}

/**
 * 「dry-run → 确认 → 执行 → 回收站」这条链路的唯一实现（R9-06 抽出）。
 *
 * 单独成文件的原因：这一段的正确性只由三件事决定 —— 计划与实际执行必须同源、
 * `deleteRow` 默认必须为假、残留批量的目标必须只含「已删除且有残留」的会话。
 * 把它和页面的加载 / 预取 / 重校验混在一起时，这三条容易被无关改动踩到。
 */
export function useCleanDialog({
  sessions,
  onDone,
  setBusy,
}: UseCleanDialogOptions): CleanDialogState {
  const [plan, setPlan] = useState<StorageCleanPlan | null>(null);
  const [pending, setPending] = useState<StorageCleanTarget[] | null>(null);
  const [dialogOpen, setDialogOpen] = useState(false);
  const [residualBatch, setResidualBatch] = useState(false);
  const [deleteRow, setDeleteRow] = useState(false);

  /**
   * 展开确认框并拉 dry-run 计划。
   *
   * `residual` 标记本批是不是「清理残留文件」：只有它才在确认框里给「同时删除数据库行」
   * 复选框 —— 其它批次（删整条会话、清分类、清冗余副本）的删行语义由调用方直接决定。
   * 每开一批都把 `deleteRow` 归零，保证「默认不删行」不是靠调用方自觉。
   */
  const runPreview = useCallback(
    async (targets: StorageCleanTarget[], residual: boolean) => {
      setBusy(true);
      setPlan(null);
      setPending(targets);
      setResidualBatch(residual);
      setDeleteRow(false);
      setDialogOpen(true);
      try {
        const result = await api.storageClean(targets, true);
        if (result.dryRun) {
          setPlan(result);
        }
      } catch (cause) {
        setDialogOpen(false);
        setPending(null);
        setResidualBatch(false);
        toast.error("无法清理", { description: api.asError(cause) });
      } finally {
        setBusy(false);
      }
    },
    [setBusy],
  );

  const previewClean = useCallback(
    (targets: StorageCleanTarget[]) => runPreview(targets, false),
    [runPreview],
  );

  /** 「清理残留文件」：目标只含 `softDeleted && files > 0`，`entries` 只放存在的 kind。 */
  const previewResidualClean = useCallback(
    () => runPreview(residualTargets(sessions), true),
    [runPreview, sessions],
  );

  /**
   * 切换「同时删除数据库行」。
   *
   * 勾上会让这一批多出数据库行，所以必须**重算** dry-run 计划：确认框上写的行数
   * 与实际删的行数必须是同一份数据（否则就是「确认的内容 ≠ 执行的内容」）。
   */
  const changeDeleteRow = useCallback(
    async (checked: boolean) => {
      setDeleteRow(checked);
      if (!residualBatch || pending === null) return;
      const next = withDeleteRow(pending, checked);
      setPending(next);
      setPlan(null);
      setBusy(true);
      try {
        const result = await api.storageClean(next, true);
        if (result.dryRun) {
          setPlan(result);
        }
      } catch (cause) {
        toast.error("无法重算清理计划", { description: api.asError(cause) });
      } finally {
        setBusy(false);
      }
    },
    [residualBatch, pending, setBusy],
  );

  const closeDialog = useCallback(() => {
    setDialogOpen(false);
    setPlan(null);
    setPending(null);
    setResidualBatch(false);
    setDeleteRow(false);
  }, []);

  const confirmClean = useCallback(async () => {
    if (!pending) return;
    setBusy(true);
    try {
      const result = (await api.storageClean(pending, false)) as StorageCleanResult;
      const failed = result.failures.length;
      if (failed > 0) {
        toast.warning(`已清理 ${result.moved} 项，${failed} 项失败`, {
          description: result.failures[0]?.error,
        });
      } else {
        const detail = `${formatCleanSize(result.bytes)} 已移入回收站 ${
          result.deletedRows > 0 ? `· 删除 ${result.deletedRows} 条会话行` : ""
        }`;
        toast.success(`已清理 ${result.moved} 项`, {
          // 一键清理冗余副本会带一句「删了几条、按什么规则保留」的说明，优先展示它。
          description: result.note ? `${result.note} · ${detail}` : detail,
        });
      }
      for (const warning of result.warnings) toast.info(warning);
      closeDialog();
      await onDone();
    } catch (cause) {
      toast.error("清理失败（未写入）", { description: api.asError(cause) });
    } finally {
      setBusy(false);
    }
  }, [pending, onDone, closeDialog, setBusy]);

  return {
    plan,
    dialogOpen,
    residualBatch,
    deleteRow,
    previewClean,
    previewResidualClean,
    changeDeleteRow,
    closeDialog,
    confirmClean,
  };
}

import { useEffect, useState } from "react";
import { toast } from "sonner";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
} from "@/components/ui/alert-dialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { CardContent } from "@/components/ui/card";
import { Switch } from "@/components/ui/switch";
import * as api from "@/lib/api";
import { invalidateTokenStatisticsCache } from "@/lib/stats-cache";
import type { TokenHistoryConfig } from "@/lib/types";

import { SettingsFieldRow, SettingsGroup } from "./rows";

/**
 * 字节数显示：历史库体积是**保留策略的另一半**（本轮不设自动上限，只能靠体积让用户
 * 判断要不要清空）。用 KB / MB 而不是精确到字节的原始数字——用户要的是量级。
 */
export function formatHistoryBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 KB";
  const kilo = 1024;
  if (bytes < kilo * kilo) return `${Math.max(1, Math.round(bytes / kilo))} KB`;
  return `${(bytes / (kilo * kilo)).toFixed(1)} MB`;
}

/** 卡片里的三段文案集中在这里：设置页的说明性文字必须与 core 的口径逐句对齐。 */
const KEEP_DESCRIPTION =
  "会话从 WorkBuddy 里删除后，Token 统计仍显示它的历史用量（标记「已删除（历史）」）。" +
  "只能保留至少被本工具扫描过一次的会话；默认开启，不设保留上限。";

const KEEP_OFF_HINT =
  "关闭后不再记录新消失的会话，已有历史仍留在本机，直到你点「清空已删除历史」。" +
  "重新打开即可恢复显示（未清空时）。";

const CREDIT_DESCRIPTION =
  "积分按请求记账，不区分会话；在 WorkBuddy 里删除会话不会改变已发生的消耗，也无法按会话撤销。";

/**
 * 设置页「已删除会话的统计」（R9-01）。
 *
 * 三段：
 * 1. Token 真开关（默认开）——写 `token_history.json` 的 `keepDeleted`；
 * 2. 「清空已删除历史」——只删 `deleted_at` 非空的会话，仍在磁盘上的会话不受影响；
 * 3. 积分**只读**状态行——积分来自官方账单、按请求记账，对话没会话维度，
 *    所以这里不能给开关（给了就是骗人的开关），只说明为什么没有。
 */
export function TokenHistoryCard() {
  const [config, setConfig] = useState<TokenHistoryConfig | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  /** 递增即重试：与 `companion-card` 同样的「读失败后可以再点一次」写法。 */
  const [reload, setReload] = useState(0);

  useEffect(() => {
    let cancelled = false;
    setError("");
    api
      .getTokenHistoryConfig()
      .then((value) => {
        if (!cancelled) setConfig(value);
      })
      .catch((cause: unknown) => {
        if (cancelled) return;
        setConfig(null);
        setError(api.asError(cause));
      });
    return () => {
      cancelled = true;
    };
  }, [reload]);

  const keepDeleted = config?.keepDeleted ?? true;
  const status = config?.status;
  const deletedSessions = status?.deletedSessions ?? 0;
  const bytes = status?.bytes ?? 0;

  async function onToggle(next: boolean) {
    setBusy(true);
    try {
      // 回包与读取同形：直接用宿主的归一结果覆盖本地状态，不在前端猜「保存后会怎样」。
      const saved = await api.saveTokenHistoryConfig(next);
      setConfig(saved);
      setError("");
      // 开关改变的是「下次扫描是否合并历史行」：不清 Token 页缓存，用户回到统计页
      // 还会看到 10 分钟内的旧数据，像是开关没生效。
      invalidateTokenStatisticsCache();
      toast.success(
        saved.keepDeleted
          ? "已开启已删除会话的统计"
          : "已关闭已删除会话的统计（已有历史保留到手动清空）",
      );
    } catch (cause) {
      toast.error("保存设置失败", { description: api.asError(cause) });
    } finally {
      setBusy(false);
    }
  }

  async function onClear() {
    setBusy(true);
    try {
      const result = await api.clearDeletedTokenHistory();
      setConfig(result);
      setError("");
      // 清空后历史行不会再出现在任何一次扫描里：缓存必须一起作废。
      invalidateTokenStatisticsCache();
      toast.success(
        result.removed > 0
          ? `已清空 ${result.removed} 个已删除会话的历史`
          : "没有需要清空的已删除历史",
      );
    } catch (cause) {
      toast.error("清空已删除历史失败", { description: api.asError(cause) });
    } finally {
      setBusy(false);
    }
  }

  return (
    <SettingsGroup id="settings-token-history" title="已删除会话的统计">
      <CardContent className="space-y-0 p-0">
        <SettingsFieldRow
          label="已删除会话的统计"
          description={
            <>
              {KEEP_DESCRIPTION}
              {keepDeleted ? null : ` ${KEEP_OFF_HINT}`}
            </>
          }
          htmlFor="token-history-keep-deleted"
        >
          <div className="flex items-center gap-2">
            {error ? (
              <Button size="sm" variant="outline" onClick={() => setReload((value) => value + 1)}>
                重试
              </Button>
            ) : null}
            <Switch
              id="token-history-keep-deleted"
              checked={keepDeleted}
              disabled={busy || config === null}
              onCheckedChange={(value) => void onToggle(value)}
              aria-label="已删除会话的统计"
            />
          </div>
        </SettingsFieldRow>

        <SettingsFieldRow
          label="清空已删除历史"
          description={
            config === null
              ? error
                ? "读取历史库概况失败，可先重试。"
                : "正在读取历史库概况…"
              : deletedSessions > 0
                ? `当前保留 ${deletedSessions} 个已删除会话的历史（共 ${status?.sessions ?? 0} 个会话，历史库 ${formatHistoryBytes(bytes)}）。清空只删已删除会话，仍在磁盘上的会话不受影响。`
                : `当前没有已删除会话的历史（共 ${status?.sessions ?? 0} 个会话，历史库 ${formatHistoryBytes(bytes)}）。`
          }
        >
          <AlertDialog>
            <AlertDialogTrigger asChild>
              <Button
                size="sm"
                variant="ghost"
                disabled={busy || deletedSessions === 0}
              >
                清空已删除历史
              </Button>
            </AlertDialogTrigger>
            <AlertDialogContent>
              <AlertDialogHeader>
                <AlertDialogTitle>清空已删除会话的历史？</AlertDialogTitle>
                <AlertDialogDescription>
                  将删除 {deletedSessions} 个已删除会话在本机历史库里的用量记录（含标题、项目与账号归属），
                  无法恢复。仍在磁盘上的会话不受影响；清空后 Token 统计只显示当前日志里的用量。
                </AlertDialogDescription>
              </AlertDialogHeader>
              <AlertDialogFooter>
                <AlertDialogCancel>取消</AlertDialogCancel>
                <AlertDialogAction onClick={() => void onClear()}>清空</AlertDialogAction>
              </AlertDialogFooter>
            </AlertDialogContent>
          </AlertDialog>
        </SettingsFieldRow>

        {/*
          积分侧只读：积分账本来自官方账单、按请求记账，没有会话维度，
          「删除会话后是否保留积分」这个问题本身不成立，给开关等于骗人。
        */}
        <SettingsFieldRow
          className="border-b-0"
          label="积分消耗"
          description={CREDIT_DESCRIPTION}
        >
          <Badge variant="secondary" className="text-[11px] font-normal">
            始终保留 · 来自官方账单
          </Badge>
        </SettingsFieldRow>
      </CardContent>
    </SettingsGroup>
  );
}

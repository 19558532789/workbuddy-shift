import { useState } from "react";
import { RotateCcw } from "lucide-react";
import { toast } from "sonner";

import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { CardContent } from "@/components/ui/card";
import { DemoAction } from "@/components/demo-action";
import * as api from "@/lib/api";
import {
  DEFAULT_CREDIT_BAR_PALETTE,
  setCreditBarPalette,
  setUrgentWindowDays,
  DEFAULT_URGENT_WINDOW_DAYS,
} from "@/lib/credit-bar-palette";
import {
  DEFAULT_CREDIT_REFRESH_INTERVAL,
  setCreditRefreshInterval,
} from "@/hooks/use-credit-auto-refresh";
import {
  DEFAULT_CREDIT_BATCH_CONCURRENCY,
  DEFAULT_CREDIT_BATCH_JITTER,
  setCreditBatchConcurrency,
  setCreditBatchJitter,
} from "@/lib/credit-batch";
import { booleanPreference, writePreference } from "@/lib/persisted-preference";
import { setThemePreference, type ThemePreference } from "@/lib/theme";
import {
  DEFAULT_SESSION_PAGE_SIZE,
  setSessionPageSize,
} from "@/pages/sessions/constants";
import { DEFAULT_SORT_PREFERENCE, STORAGE_SORT_PREFERENCE } from "@/pages/storage/sort";

import type { DefaultChange } from "./helpers";
import { SettingsFieldRow, SettingsGroup } from "./rows";
import { downloadJson } from "./settings-bundle-card";

/**
 * 去掉回包里的 `defaults` 字段。
 *
 * `defaults` 是后端随 `get_*_config` 一起下发的「出厂默认值」（纯增量字段），
 * 不是配置本体：整份回填时若把它一起提交，保存请求里就会多一个嵌套对象，
 * 落盘后的配置文件会多出这一层（下次导入设置包时还会被白名单当成未知字段拒绝）。
 */
export function stripDefaults<T extends object>(config: T): Omit<T, "defaults"> {
  const copy: Record<string, unknown> = { ...config } as Record<string, unknown>;
  delete copy.defaults;
  // 拷贝只是去掉了可选字段 `defaults`，其余键与类型完全一致，这里是一次形状已知的收窄。
  return copy as Omit<T, "defaults">;
}

/**
 * 明确「恢复默认不会动什么」的统一清单（卡片级与全局恢复共用）。
 *
 * 用户对「恢复默认」最大的恐惧是「会不会把我的账号也清了」；这句话必须每次都出现，
 * 而不是只在全局恢复里说。
 */
export const RESTORE_UNTOUCHED_SUMMARY =
  "不会改动：账号库、凭据、会话与关联、日志与通知存档、备份与回收站";

/** 全局恢复覆盖的四份后端配置（顺序即提示里的顺序）。 */
export const RESET_ALL_BACKEND_CONFIGS = [
  "自动签到",
  "派猫猫旅行",
  "自动轮换",
  "限额监听",
] as const;

/**
 * 全局恢复覆盖的 **9 项前端偏好**。
 *
 * 这是「已持久化且属于设置」的全部 key：漏一项就是「恢复了但仍保留旧偏好」，
 * 所以清单写在这里、实际写入也在同一个函数里（`resetFrontendPreferences`），
 * 两处必须一一对应（`restore-defaults.test.ts` 会逐项断言）。
 *
 * 最后两项是 Q20 的批量刷新并发数与抖动区间：它们在 Q22 之后才可配，漏进这份清单的话
 * 「恢复了所有设置」就成了一句假话——用户点完仍在用 1 并发 + 0 抖动的排障档。
 */
export const RESET_ALL_FRONTEND_PREFERENCES = [
  "主题",
  "紧凑模式",
  "排序",
  "积分条配色",
  "积分刷新间隔",
  "批量刷新并发数",
  "批量刷新抖动区间",
  "会话每页",
  "紧急窗口",
] as const;

/** 全局恢复**明确不含**的东西（页面筛选类偏好也不含：它们只影响「当前看什么」）。 */
export const RESET_ALL_UNTOUCHED = [
  "账号库与凭据",
  "会话与关联关系",
  "日志与通知存档",
  "备份与回收站",
  "限额台账与积分历史",
  "页面筛选类偏好（状态筛选、搜索词、客户端标签）",
] as const;

/** 主题的出厂默认值（与 `lib/theme.ts` 的 fallback 同源，见那里的 `THEME_PREFERENCE`）。 */
const DEFAULT_THEME_PREFERENCE: ThemePreference = "system";

/**
 * 紧凑模式偏好：键与事件名必须与 `pages/accounts/use-compact-mode.ts` 一致。
 *
 * 那个模块只导出 hook、不导出 options，而「账号页」目录当前不在本轮可改范围内，
 * 所以这里按同一份 `booleanPreference` 三元组重建一次。重复的只是两个字符串常量，
 * 不是逻辑；真正的读写仍然走 `persisted-preference` 的唯一实现。
 */
const COMPACT_MODE_PREFERENCE = booleanPreference(
  "workbuddy-shift.compact",
  "workbuddy-shift:compact-changed",
  true,
);

/**
 * 把 9 项前端偏好逐项写回默认值。
 *
 * 每一项都用各自模块导出的 setter（而不是直接 `localStorage.removeItem`）：
 * setter 会广播同页事件，积分条、会话列表、外观卡在**不刷新页面**的情况下
 * 立刻回到默认观感——这正是 Q22 验收里「恢复后 UI 立即反映」那一条。
 */
export function resetFrontendPreferences(): void {
  setThemePreference(DEFAULT_THEME_PREFERENCE);
  writePreference(COMPACT_MODE_PREFERENCE, COMPACT_MODE_PREFERENCE.fallback);
  writePreference(STORAGE_SORT_PREFERENCE, DEFAULT_SORT_PREFERENCE);
  setCreditBarPalette(DEFAULT_CREDIT_BAR_PALETTE);
  setCreditRefreshInterval(DEFAULT_CREDIT_REFRESH_INTERVAL);
  setCreditBatchConcurrency(DEFAULT_CREDIT_BATCH_CONCURRENCY);
  setCreditBatchJitter(DEFAULT_CREDIT_BATCH_JITTER);
  setSessionPageSize(DEFAULT_SESSION_PAGE_SIZE);
  setUrgentWindowDays(DEFAULT_URGENT_WINDOW_DAYS);
}

/**
 * 把四份后端配置写回出厂默认值（返回实际写成功的配置名与跳过的配置名）。
 *
 * 默认值**只来自后端下发**：旧后端没有 `defaults` 时跳过该份配置并在结果里说明，
 * 绝不用前端常量兜底（那会写出一个既不是默认、也不是用户设置的中间状态）。
 * 一份失败不阻断其它三份：全局恢复是多份配置的合集，一份写不进去时用户更需要
 * 知道「哪些已经回默认、哪些没有」，而不是整批回滚。
 */
async function resetBackendConfigs(): Promise<{ reset: string[]; skipped: string[] }> {
  const reset: string[] = [];
  const skipped: string[] = [];

  const checkin = await api.getAutoCheckinConfig();
  if (checkin.defaults) {
    await api.saveAutoCheckinConfig(stripDefaults(checkin.defaults));
    reset.push("自动签到");
  } else {
    skipped.push("自动签到");
  }

  const travel = await api.getAutoTravelConfig();
  if (travel.defaults) {
    await api.saveAutoTravelConfig(stripDefaults(travel.defaults));
    reset.push("派猫猫旅行");
  } else {
    skipped.push("派猫猫旅行");
  }

  const rotate = await api.getAutoRotateConfig();
  if (rotate.defaults) {
    await api.saveAutoRotateConfig(stripDefaults(rotate.defaults));
    reset.push("自动轮换");
  } else {
    skipped.push("自动轮换");
  }

  const rateLimit = await api.getRateLimitConfig();
  if (rateLimit.defaults) {
    await api.saveRateLimitConfig(stripDefaults(rateLimit.defaults));
    reset.push("限额监听");
  } else {
    skipped.push("限额监听");
  }

  return { reset, skipped };
}

interface RestoreDefaultsRowProps {
  /** 回填动作：由卡片把 `defaults` 提交给它自己的保存链。 */
  onRestore: () => void;
  /** 默认值还没拿到（配置未加载）或正在保存时禁用。 */
  disabled?: boolean;
  /** 说清「恢复默认」到底会改哪些东西（含不会改的），避免用户把它当重置按钮。 */
  description: string;
  /**
   * 将被改写的字段（Q22 卡片级确认）：由卡片用 [`defaultChanges`] 对比
   * `defaults` 与当前值算出来。不传时确认框只说明范围，不再逐字段列出。
   */
  changes?: DefaultChange[];
}

/**
 * 「恢复默认」行：设置页统一放在各配置卡的参数区末尾。
 *
 * 默认值**一律来自后端的 `defaults` 字段**，前端不硬编码任何数值：
 * 默认值写两份（core 一份、前端一份）必然漂移，而漂移的后果是用户点了「恢复默认」
 * 却得到一个既不是默认值、也不是自己设置值的中间状态。
 *
 * Q22：点击不再直接落盘，而是先弹确认框——恢复默认会同时改写同卡的多个字段，
 * 误触的代价是用户得逐项改回来。确认框里列出**具体哪几个字段会变、变成什么**，
 * 以及明确不会动的部分；取消时 0 写入、0 状态变化。
 */
export function RestoreDefaultsRow({
  onRestore,
  disabled,
  description,
  changes = [],
}: RestoreDefaultsRowProps) {
  const [confirming, setConfirming] = useState(false);
  return (
    <div className="mt-1 flex min-w-0 items-center justify-between gap-3 border-t border-border/50 pt-2">
      <p className="min-w-0 text-xs leading-4 text-muted-foreground/75">{description}</p>
      <DemoAction>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          className="shrink-0 text-muted-foreground"
          disabled={disabled}
          onClick={() => setConfirming(true)}
        >
          <RotateCcw />
          恢复默认
        </Button>
      </DemoAction>
      <AlertDialog open={confirming} onOpenChange={setConfirming}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>恢复这张卡的默认值？</AlertDialogTitle>
            <AlertDialogDescription>{description}</AlertDialogDescription>
          </AlertDialogHeader>
          <div className="space-y-2 text-xs leading-5">
            {changes.length > 0 ? (
              <>
                <p className="font-medium text-foreground">将被改写的字段（{changes.length} 项）</p>
                <ul className="space-y-0.5">
                  {changes.map((change) => (
                    <li key={change.label} className="tabular-nums text-muted-foreground">
                      {change.label}：<span className="text-foreground">{change.from}</span> →{" "}
                      <span className="text-foreground">{change.to}</span>
                    </li>
                  ))}
                </ul>
              </>
            ) : (
              <p className="text-muted-foreground">当前值已与默认值一致，确认后不会发生变化。</p>
            )}
            <p className="text-muted-foreground">{RESTORE_UNTOUCHED_SUMMARY}</p>
          </div>
          <AlertDialogFooter>
            <AlertDialogCancel>取消</AlertDialogCancel>
            <Button
              type="button"
              onClick={() => {
                setConfirming(false);
                onRestore();
              }}
            >
              确认恢复默认
            </Button>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  );
}

interface SettingsResetAllCardProps {
  /** 恢复成功后回调：页面据此重挂载各配置卡（它们只在挂载时读一次配置）。 */
  onRestored?: () => void;
}

/**
 * 「恢复所有设置」卡（Q22 全局恢复）。
 *
 * 范围 = 四份后端配置 + 9 项前端偏好；**不含**账号库、凭据、会话、日志、备份、
 * 限额台账与页面筛选类偏好。实现方式是顺序调用既有的 `save_*`，不新增批量接口：
 * 批量接口要做「部分成功怎么办」的语义设计，而这个操作一年用一次，
 * 用四条既有命令拼起来最省且与单卡保存的成功/失败口径完全一致。
 *
 * 破坏性操作的两道保险：
 * 1. 二次确认里两栏写明「会改什么 / 不会动什么」；
 * 2. 确认后**先自动导出一次设置包**（既有 `export_settings_bundle` + 浏览器下载），
 *    文件名带 `backup` 与时间戳。用户反悔时用「更新与设置包 → 导入设置包」即可回滚，
 *    不需要新增备份命令、也不占用数据目录。
 */
export function SettingsResetAllCard({ onRestored }: SettingsResetAllCardProps) {
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);

  async function resetAll() {
    if (busy) return;
    setBusy(true);
    try {
      // ① 先备份：失败就**不动任何配置**（备份是这次操作的可回退前提）。
      let backupName = "";
      try {
        const bundle = await api.exportSettingsBundle();
        const stamp = new Date().toISOString().slice(0, 19).replace(/[:T]/g, "-");
        backupName = `workbuddy-shift-settings-backup-${stamp}.json`;
        downloadJson(backupName, bundle);
      } catch (error) {
        toast.error("恢复所有设置已取消", {
          description: `备份现有设置失败，未改动任何配置：${api.asError(error)}`,
        });
        return;
      }

      // ② 四份后端配置回默认。
      const { reset, skipped } = await resetBackendConfigs();

      // ③ 9 项前端偏好回默认（写回各自模块的 setter，同页订阅者立即同步）。
      resetFrontendPreferences();

      // ④ 让各配置卡重新挂载：它们只在挂载时读一次配置，不重挂会继续显示旧值。
      onRestored?.();

      toast.success("已恢复所有设置", {
        description: [
          `后端配置：${reset.join("、") || "无"}`,
          skipped.length > 0 ? `（${skipped.join("、")} 未提供默认值，已跳过）` : "",
          `前端偏好：${RESET_ALL_FRONTEND_PREFERENCES.join("、")}`,
          `原设置已备份为 ${backupName}`,
        ].filter(Boolean).join("；"),
      });
    } catch (error) {
      toast.error("恢复所有设置失败", {
        description: `${api.asError(error)}（已回默认的部分不会自动撤回，可用备份的设置包导入还原）`,
      });
    } finally {
      setBusy(false);
    }
  }

  return (
    <SettingsGroup id="settings-reset-all" title="恢复所有设置">
      <CardContent className="space-y-0 p-0">
        <div className="border-b border-border/50 px-4 py-3 text-xs leading-5 text-muted-foreground sm:px-5">
          把四份自动化配置与 9 项前端偏好一次恢复为出厂默认。确认后会**先自动导出一份设置包备份**，
          想撤回时用「更新与设置包 → 导入设置包」选那份文件即可。
        </div>
        <SettingsFieldRow
          className="border-b-0"
          label="恢复所有设置"
          description="范围：自动签到、派猫猫旅行、自动轮换、限额监听 + 主题、紧凑模式、排序、积分条配色、积分刷新间隔、批量刷新并发数、批量刷新抖动区间、会话每页、紧急窗口"
          operational
        >
          <Button size="sm" variant="outline" disabled={busy} onClick={() => setConfirming(true)}>
            <RotateCcw />
            恢复所有设置
          </Button>
        </SettingsFieldRow>
      </CardContent>
      <AlertDialog open={confirming} onOpenChange={(open) => { if (!busy) setConfirming(open); }}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>恢复所有设置为出厂默认？</AlertDialogTitle>
            <AlertDialogDescription>
              这是全量恢复：会把下面两栏里的东西一起改回默认值。确认后先自动备份一份设置包，再开始写入。
            </AlertDialogDescription>
          </AlertDialogHeader>
          <div className="grid gap-3 text-xs leading-5 sm:grid-cols-2">
            <div>
              <p className="font-medium text-foreground">会被恢复</p>
              <p className="mt-1 text-muted-foreground">
                后端配置：{RESET_ALL_BACKEND_CONFIGS.join("、")}
              </p>
              <p className="mt-1 text-muted-foreground">
                前端偏好：{RESET_ALL_FRONTEND_PREFERENCES.join("、")}
              </p>
            </div>
            <div>
              <p className="font-medium text-foreground">不会改动</p>
              <ul className="mt-1 space-y-0.5 text-muted-foreground">
                {RESET_ALL_UNTOUCHED.map((item) => (
                  <li key={item}>{item}</li>
                ))}
              </ul>
            </div>
          </div>
          <AlertDialogFooter>
            <AlertDialogCancel disabled={busy}>取消</AlertDialogCancel>
            <DemoAction>
              <Button type="button" disabled={busy} onClick={() => { setConfirming(false); void resetAll(); }}>
                {busy ? "正在恢复…" : "确认恢复所有设置"}
              </Button>
            </DemoAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </SettingsGroup>
  );
}

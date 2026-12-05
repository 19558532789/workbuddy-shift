import { useEffect, useRef, useState } from "react";
import { Loader2 } from "lucide-react";
import { toast } from "sonner";

import {
  AccountHealthSection,
  CopyButton,
  CreditsSummarySection,
  DiagnosticsSection,
  QuickActionsSection,
  RecentUsageSection,
  RenewalStatusSection,
  type QuickActionKey,
} from "@/components/account-info/sections";
import {
  accountHealthSummary,
  renewalRiskNotes,
  renewalStatusRows,
} from "@/components/account-info/renewal-status";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { RadioGroup, RadioGroupItem } from "@/components/ui/radio-group";
import * as api from "@/lib/api";
import { accountIdentity } from "@/lib/account-display";
import { avatarTone } from "@/lib/avatar-tone";
import { cn } from "@/lib/utils";
import { accountVariant, variantLabel } from "@/lib/variant";
import type {
  AccountMeta,
  CheckinConfig,
  CreditExpiry,
  DisplayField,
  TravelStatus,
} from "@/lib/types";

/** 备注长度上限：与后端 NOTE_MAX_CHARS 保持一致。 */
const NOTE_MAX_LENGTH = 24;

/**
 * 「卡片显示」只有两态（R5-07）：
 *
 * 显示名统一为「备注优先」，所以「备注」不再是独立选项——有备注时自然会显示备注。
 * - `nickname` → 「账号名」：无备注时用昵称 / 邮箱 / UID；
 * - `phone` → 「手机号」：始终压过备注（唯一例外）。
 *
 * 存量 `displayField === "note"` 在 UI 上映射到「账号名」，用户保存后写回 `nickname`
 *（仅 UI 映射，不迁移数据）。
 */
const FIELD_OPTIONS: Array<{ value: "nickname" | "phone"; label: string }> = [
  { value: "nickname", label: "账号名" },
  { value: "phone", label: "手机号" },
];

interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** 目标账号；为空时不渲染内容。 */
  account: AccountMeta | null;
  /** 保存成功后回调（携带更新后的账号元数据）。 */
  onSaved?: (account: AccountMeta) => void;
  /**
   * 后台保活配置（Q10）：`keepalive_days` 是续期状态三行的唯一阈值来源，
   * 与卡片徽标（Q9）共用同一份设置，不在这里另造判据。未加载时按出厂默认 7 天。
   */
  keepaliveConfig?: CheckinConfig | null;
  /** 该账号的积分快照（Q18）：与卡片同一份 store 数据。 */
  credit?: CreditExpiry;
  creditLoading?: boolean;
  creditUpdatedAt?: number;
  /** 今日签到状态（Q18）：与卡片 `checkinMap` 同源；`undefined` = 查询中/该档位不支持。 */
  todayCheckedIn?: boolean;
  /** 今日旅行状态（Q18）：与卡片同源；`undefined` = 未查询或旅行未启用。 */
  travelStatus?: TravelStatus;
  /**
   * 快捷动作（Q18）：三个 handler 全部来自账号页控制器，弹窗只做入口转发。
   * 结果提示、失败分类、`kept_plaintext`「无需手动刷新」分支都由账号页负责。
   */
  onRefreshToken?: (account: AccountMeta) => Promise<void> | void;
  onRefreshCredits?: (account: AccountMeta) => Promise<void> | void;
  onRelogin?: (account: AccountMeta) => void;
}

/**
 * 账号信息弹框：查看账号信息、编辑本地备注、选择卡片显示字段。
 * 备注与显示字段只保存在本机账号库，不影响官方登录数据。
 *
 * Q10 / Q18 起弹窗分成八个区块（顺序见 `docs` 里的方案表）：
 * 基本信息 → 账号健康 → 续期状态 → 积分摘要（默认收起）→ 最近使用与今日状态 →
 * 快捷动作 → 本地设置 → 诊断信息（默认收起）。
 */
export function AccountInfoDialog({
  open,
  onOpenChange,
  account,
  onSaved,
  keepaliveConfig,
  credit,
  creditLoading,
  creditUpdatedAt,
  todayCheckedIn,
  travelStatus,
  onRefreshToken,
  onRefreshCredits,
  onRelogin,
}: Props) {
  const [note, setNote] = useState("");
  const [field, setField] = useState<DisplayField>("nickname");
  const [busy, setBusy] = useState(false);
  /** 正在进行的快捷动作（Q18）：同一时刻只允许一个，避免同一账号并发刷新。 */
  const [busyAction, setBusyAction] = useState<QuickActionKey>(null);
  /**
   * 折叠区开合（Q18 方案第 5 条）：积分摘要与诊断信息**默认收起**，每次打开重置。
   * 放在弹窗里而不是区块里，才能保证「关掉再打开一定回到默认」。
   */
  const [creditsOpen, setCreditsOpen] = useState(false);
  const [diagnosticsOpen, setDiagnosticsOpen] = useState(false);
  /** 续期状态三行的相对时长每分钟走一次钟；只在弹窗打开时开定时器。 */
  const [now, setNow] = useState(() => Date.now());
  // 关闭时父组件会清空 account：保留最后一次的账号继续渲染，让退出动画播完再卸载。
  const [snapshot, setSnapshot] = useState<AccountMeta | null>(null);
  /**
   * 草稿复位用的「已同步账号」标记。
   *
   * 父组件现在传的是「从账号库实时查到的账号」（快捷动作完成后要就地刷新），因此
   * `account` 的**对象身份会随每次 `fetchAll`（后台每 60s 一次 reconcile）变化。
   * 若让 `[open, account]` 直接复位草稿，用户正在输备注时会被后台刷新清空。
   * 这里只在「打开」或「换了账号」时复位，同一账号的数据刷新不动草稿。
   */
  const syncedAccountId = useRef<string | null>(null);

  // 每次打开按目标账号重置草稿状态与折叠状态。
  useEffect(() => {
    if (!open) {
      syncedAccountId.current = null;
      return;
    }
    if (!account) return;
    if (syncedAccountId.current === account.id) return;
    syncedAccountId.current = account.id;
    setNote(account.note ?? "");
    setField(account.displayField ?? "nickname");
    setBusy(false);
    setBusyAction(null);
    setCreditsOpen(false);
    setDiagnosticsOpen(false);
  }, [open, account]);

  useEffect(() => {
    if (account) setSnapshot(account);
  }, [account]);

  // 相对时长（`2 天 14 小时前` / `还剩 25 天`）按分钟推进：弹窗可能开着很久。
  useEffect(() => {
    if (!open) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 60_000);
    return () => window.clearInterval(timer);
  }, [open]);

  const current = account ?? snapshot;
  if (!current) return null;
  // 闭包内不继承 `current` 的收窄（函数声明会被提升），先取一个非空常量给回调用。
  const activeAccount: AccountMeta = current;

  // 闭包内收窄：函数参数在闭包里不被 TS 收窄，先取到局部常量。
  const accountId = current.id;
  const hasPhone = Boolean(current.phoneNumber);
  /**
   * UI 上的两态取值（R5-07）：
   * - 选中「手机号」且确实有手机号 → `phone`；
   * - 其余（含存量的 `note` 偏好、以及选了 phone 但账号没有手机号）→ `nickname`。
   */
  const effectiveField: "nickname" | "phone" = field === "phone" && hasPhone ? "phone" : "nickname";

  // 头部身份区展示官方字段（昵称 / 手机号 / 邮箱），不随本地显示偏好变化。
  const name = current.nickname ?? current.uid ?? current.id ?? "未命名账号";
  const subtitle = current.phoneNumber ?? accountIdentity(current);
  const uid = current.uid;

  /**
   * 健康摘要只在「值得说一句」时存在（Q18：剩余 `>= keepalive_days` 不显示），
   * 阈值与下面三行同源，不另造判据。
   */
  const health = accountHealthSummary(current, now, keepaliveConfig?.keepalive_days);
  const renewalRows = renewalStatusRows(current, now, keepaliveConfig?.keepalive_days);
  const riskNotes = renewalRiskNotes(keepaliveConfig?.keepalive_days);

  /**
   * 「卡片显示」每格的实时预览值：账号名格跟随备注草稿（备注优先），
   * 这样用户边输入备注就能看到卡片上会变成什么名字。
   */
  function previewValue(value: "nickname" | "phone"): string {
    if (value === "phone") return current?.phoneNumber ?? "无手机号";
    return note.trim() || current?.nickname || current?.email || current?.uid || "—";
  }

  /**
   * 快捷动作的包装：只管 busy 与异常兜底，成功/失败的文案一律由账号页的 handler 给。
   * 动作完成后父组件的 `onSaved`/`fetchAll` 会把新数据回传到 `account`，弹窗就地刷新。
   */
  async function runAction(key: Exclude<QuickActionKey, null>, action?: (a: AccountMeta) => Promise<void> | void) {
    if (!action || busyAction !== null) return;
    setBusyAction(key);
    try {
      await action(activeAccount);
    } catch (e) {
      // handler 自己已经 toast 过；这里只兜住未捕获异常，避免弹窗里出现 unhandled rejection。
      toast.error("操作失败", { description: api.asError(e) });
    } finally {
      setBusyAction(null);
    }
  }

  async function save() {
    setBusy(true);
    try {
      const res = await api.updateAccountDisplay(accountId, {
        note: note.trim() || null,
        displayField: effectiveField,
      });
      onSaved?.(res.account);
      toast.success("账号信息已保存");
      onOpenChange(false);
    } catch (e) {
      toast.error("保存失败", { description: api.asError(e) });
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      {/*
        弹窗最多占 85vh，中间内容区自己滚动：头部与「保存/取消」始终在视野内，
        375×667 的小屏也不会把主操作挤出屏幕（Q10 / Q18 的共同风险项）。
      */}
      <DialogContent className="flex max-h-[85vh] min-w-0 flex-col overflow-hidden sm:max-w-md">
        <DialogHeader>
          <DialogTitle>账号信息</DialogTitle>
          <DialogDescription>备注与显示字段仅保存在本机。</DialogDescription>
        </DialogHeader>

        <div className="min-h-0 flex-1 space-y-4 overflow-y-auto pr-1">
          {/* 基本信息：身份区与卡片同一视觉语言。 */}
          <div className="flex items-center gap-3">
            <div
              className={cn(
                "flex size-11 shrink-0 items-center justify-center rounded-full text-base font-semibold",
                avatarTone(name),
              )}
              aria-hidden="true"
            >
              {name.charAt(0).toUpperCase()}
            </div>
            <div className="min-w-0 flex-1">
              <div className="flex min-w-0 items-center gap-2">
                <span className="truncate text-sm font-semibold" title={name}>
                  {name}
                </span>
                <Badge variant="secondary" className="shrink-0 px-1.5 py-0 text-[10px] font-medium">
                  {variantLabel(accountVariant(current))}
                </Badge>
              </div>
              <p className="mt-0.5 truncate text-xs text-muted-foreground" title={subtitle}>
                {subtitle}
              </p>
            </div>
          </div>

          {/* 次级字段：企业名与 UID（等宽 + 一键复制）。 */}
          <dl className="divide-y divide-border/70 rounded-lg border text-xs">
            <div className="flex items-center gap-3 px-3 py-2.5">
              <dt className="w-12 shrink-0 text-muted-foreground">企业名</dt>
              <dd className="min-w-0 flex-1 truncate font-medium" title={current.enterpriseName ?? ""}>
                {current.enterpriseName || "—"}
              </dd>
            </div>
            <div className="flex items-center gap-3 px-3 py-2.5">
              <dt className="w-12 shrink-0 text-muted-foreground">UID</dt>
              <dd
                className="min-w-0 flex-1 truncate font-mono text-[11px] text-muted-foreground"
                title={uid ?? ""}
              >
                {uid ?? "—"}
              </dd>
              {uid && <CopyButton value={uid} label="复制 UID" />}
            </div>
          </dl>

          {/* 账号健康（Q18）：只在需要提醒时出现；健康账号整块不渲染。 */}
          <AccountHealthSection summary={health} />

          {/* 续期状态（Q10）：三行 + 三层风险说明。 */}
          <RenewalStatusSection
            rows={renewalRows}
            needsRelogin={health?.overridesRenewalTone ?? false}
            riskNotes={riskNotes}
          />

          {/* 积分摘要（Q18）：摘要常显、全部积分包默认收起。 */}
          <CreditsSummarySection
            credit={credit}
            creditLoading={creditLoading}
            creditUpdatedAt={creditUpdatedAt}
            open={creditsOpen}
            onOpenChange={setCreditsOpen}
          />

          {/* 最近使用与今日状态（Q18）。 */}
          <RecentUsageSection
            account={current}
            now={now}
            todayCheckedIn={todayCheckedIn}
            travelStatus={travelStatus}
          />

          {/* 快捷动作（Q18）：复用账号页 handler；演示模式下由 DemoAction 置灰。 */}
          <QuickActionsSection
            busy={busyAction}
            onRefreshToken={() => void runAction("token", onRefreshToken)}
            onRefreshCredits={() => void runAction("credits", onRefreshCredits)}
            onRelogin={() => onRelogin?.(activeAccount)}
          />

          {/* 本地设置：备注与卡片显示字段。 */}
          <div className="space-y-1.5">
            <div className="flex items-baseline justify-between">
              <Label htmlFor="account-note" className="text-[11px] font-medium text-muted-foreground">
                备注
              </Label>
              <span className="text-[11px] tabular-nums text-muted-foreground">
                {note.length}/{NOTE_MAX_LENGTH}
              </span>
            </div>
            <Input
              id="account-note"
              value={note}
              maxLength={NOTE_MAX_LENGTH}
              placeholder={`最多 ${NOTE_MAX_LENGTH} 个字符`}
              onChange={(e) => setNote(e.target.value)}
            />
          </div>

          <div className="space-y-1.5">
            <Label className="text-[11px] font-medium text-muted-foreground">卡片显示</Label>
            <RadioGroup
              value={effectiveField}
              onValueChange={(value) => setField(value as DisplayField)}
              className="grid grid-cols-2 gap-2"
            >
              {FIELD_OPTIONS.map((opt) => {
                const id = `display-field-${opt.value}`;
                const disabled = opt.value === "phone" && !hasPhone;
                const selected = effectiveField === opt.value;
                return (
                  <Label
                    key={opt.value}
                    htmlFor={id}
                    className={cn(
                      "flex cursor-pointer flex-col gap-1 rounded-lg border px-2.5 py-2 transition-colors",
                      selected ? "border-primary/60 bg-primary/5" : "border-border hover:bg-muted/40",
                      disabled && "cursor-not-allowed opacity-50 hover:bg-transparent",
                    )}
                  >
                    <span className="flex items-center justify-between gap-1">
                      <span className="text-xs font-medium">{opt.label}</span>
                      <RadioGroupItem
                        value={opt.value}
                        id={id}
                        disabled={disabled}
                        className="size-3.5 shrink-0"
                      />
                    </span>
                    <span className="truncate text-[11px] text-muted-foreground">
                      {previewValue(opt.value)}
                    </span>
                  </Label>
                );
              })}
            </RadioGroup>
            <p className="text-[11px] leading-4 text-muted-foreground">
              已填写备注时，卡片与列表优先显示备注；选择手机号则始终显示手机号。
            </p>
            {!hasPhone && (
              <p className="text-[11px] text-muted-foreground">该账号没有手机号，无法按手机号显示。</p>
            )}
          </div>

          {/* 诊断信息（Q18）：内部 ID 与创建时间，默认收起。 */}
          <DiagnosticsSection
            account={current}
            open={diagnosticsOpen}
            onOpenChange={setDiagnosticsOpen}
          />
        </div>

        <DialogFooter>
          <Button variant="outline" disabled={busy} onClick={() => onOpenChange(false)}>
            取消
          </Button>
          <Button disabled={busy} onClick={() => void save()}>
            {busy && <Loader2 className="animate-spin" />}
            保存
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

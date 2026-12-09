import { useEffect, useState } from "react";
import { Eye, MonitorSmartphone, RotateCcw, ShieldCheck } from "lucide-react";
import { toast } from "sonner";

import { Button } from "@/components/ui/button";
import { CardContent } from "@/components/ui/card";
import { RadioGroup, RadioGroupItem } from "@/components/ui/radio-group";
import { asError } from "@/lib/api/core";
import {
  getRenewalOwnership,
  getRenewalPolicy,
  saveRenewalPolicy,
} from "@/lib/api/renewal";
import type {
  RenewalOwnershipSnapshot,
  RenewalPolicy,
  RenewalRole,
} from "@/lib/types";
import { cn } from "@/lib/utils";

import { formatTime } from "./helpers";
import {
  canSaveRole,
  defaultRole,
  migrationHint,
  READONLY_COVERAGE_NOTE,
  RENEWAL_BOUNDARY_NOTES,
  RENEWAL_ROLE_OPTIONS,
  roleDirty,
  roleLabel,
  roleSaveHint,
  roleSourceNotice,
  saveButtonLabel,
  savedRoleMessage,
} from "./renewal-role-state";
import { SettingsFieldRow, SettingsGroup } from "./rows";

/** 把 RadioGroup 的字符串值收窄回 RenewalRole（后端/选项表之外的值一律忽略）。 */
function asRole(value: string): RenewalRole | null {
  return value === "primary" || value === "readonly" ? value : null;
}

/**
 * 设置页「续期主机与只读」卡（CONTRACT-V2-FROZEN 第 4 节 UI 最低范围）。
 *
 * 三件事：
 * 1. 选择本机角色（唯一续期主机 / 只读副机），**保存后回读**并以回读值为准；
 * 2. 说清只读生效后「本机所有 RT 入口零请求」与跨机/外部边界（哪些事本机管不到）；
 * 3. 展示后端所有权快照里的迁移期提示（有多少账号当前不会自动续期）。
 *
 * 闸门在 core，**不在这里**：本卡不弹「确认以继续」的二次确认来放行任何请求，
 * 也不根据选择值替后端做判断——按钮是否禁用只看后端回包（`allowed` / `role`）。
 */
export function RenewalRoleCard() {
  const [policy, setPolicy] = useState<RenewalPolicy | null>(null);
  const [snapshot, setSnapshot] = useState<RenewalOwnershipSnapshot | null>(null);
  const [selected, setSelected] = useState<RenewalRole | null>(null);
  const [pending, setPending] = useState(false);
  const [loadError, setLoadError] = useState("");
  const [inlineError, setInlineError] = useState("");
  /** 保存后回读的落盘时间（用于「已回读」行的可核对信息）。 */
  const [readbackAt, setReadbackAt] = useState<number | null>(null);

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const loaded = await getRenewalPolicy();
        if (cancelled) return;
        setPolicy(loaded);
        setSelected(loaded.role);
        // 所有权快照是**额外只读信息**（迁移期提示）；失败不影响角色卡的读写，
        // 因此单独 catch：不要因为快照读不到就让整张卡显示「加载失败」。
        void getRenewalOwnership()
          .then((ownership) => {
            if (!cancelled) setSnapshot(ownership);
          })
          .catch(() => {});
      } catch (error) {
        if (!cancelled) setLoadError(asError(error));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  async function refreshOwnership(): Promise<void> {
    try {
      setSnapshot(await getRenewalOwnership());
    } catch {
      // 只读提示刷新失败不改变角色保存结果，静默保留上一份快照。
    }
  }

  async function onSave(): Promise<void> {
    if (!canSaveRole(policy, selected, pending) || !selected) return;
    setPending(true);
    setInlineError("");
    try {
      const saved = await saveRenewalPolicy(selected);
      setPolicy(saved);
      setSelected(saved.role);
      setReadbackAt(saved.updatedAt);
      toast.success(savedRoleMessage(saved), { description: roleSaveHint(saved) ?? undefined });
      await refreshOwnership();
    } catch (error) {
      const message = asError(error);
      setInlineError(`保存失败：${message}`);
      toast.error("设备角色保存失败", { description: message });
    } finally {
      setPending(false);
    }
  }

  function onRestoreDefault(): void {
    const fallback = defaultRole(policy);
    if (fallback) setSelected(fallback);
  }

  const dirty = roleDirty(policy, selected);
  const sourceNotice = roleSourceNotice(policy);
  const migration = migrationHint(snapshot);
  const fallback = defaultRole(policy);
  const restoreVisible = fallback !== null && selected !== fallback;

  return (
    <SettingsGroup id="settings-renewal-role" title="续期主机与只读">
      <CardContent className="space-y-0 p-0">
        <div className="border-b border-border/50 px-4 py-3 text-xs leading-5 text-muted-foreground sm:px-5">
          <p className="flex items-start gap-2">
            <MonitorSmartphone className="mt-0.5 size-4 shrink-0 text-muted-foreground" />
            <span>
              同一时刻只让一台机器负责续期：这台机器刷新凭据并写回，其它机器设为只读。
              这里是本机的设备角色，不是账号所有权——官方客户端是否持有某个账号的凭据由「账号所有权」单独判定。
            </span>
          </p>
        </div>

        {loadError ? (
          <p className="px-4 py-3 text-xs text-danger sm:px-5">
            设备角色读取失败：{loadError}（续期闸门仍按 core 的后端状态工作，本页只是读不到展示值）
          </p>
        ) : !policy ? (
          <p className="px-4 py-3 text-sm text-muted-foreground sm:px-5">加载设备角色中…</p>
        ) : (
          <>
            <div className="mx-4 border-b border-border/50 py-2.5 sm:mx-5">
              <p className="text-xs leading-5 text-muted-foreground">
                当前生效：
                <span className="font-medium text-foreground">{roleLabel(policy.role)}</span>
                {" · "}
                保存于 {policy.updatedAt > 0 ? formatTime(policy.updatedAt) : "尚未保存（使用默认值）"}
                {readbackAt !== null ? ` · 本次已回读 ${formatTime(readbackAt)}` : ""}
              </p>
            </div>

            {sourceNotice ? (
              <p
                role="status"
                className="mx-4 mt-2 rounded-md border border-warning-border bg-warning-soft px-2.5 py-1.5 text-xs leading-5 text-warning sm:mx-5"
              >
                {sourceNotice}
              </p>
            ) : null}

            <RadioGroup
              className="mx-4 gap-0 py-1.5 sm:mx-5"
              value={selected ?? undefined}
              onValueChange={(value) => {
                const next = asRole(value);
                if (next) setSelected(next);
              }}
              disabled={pending}
              aria-label="本机设备角色"
            >
              {RENEWAL_ROLE_OPTIONS.map((option) => {
                const id = `renewal-role-${option.value}`;
                return (
                  <label
                    key={option.value}
                    htmlFor={id}
                    className={cn(
                      "flex cursor-pointer items-start gap-2.5 rounded-lg px-2 py-2 transition-colors",
                      selected === option.value ? "bg-primary-soft/40" : "hover:bg-muted/40",
                      pending && "cursor-not-allowed opacity-60",
                    )}
                  >
                    <RadioGroupItem id={id} value={option.value} className="mt-0.5" />
                    <span className="min-w-0">
                      <span className="flex items-center gap-1.5 text-[13px] font-medium leading-4">
                        {option.value === "readonly" ? (
                          <Eye className="size-3.5 text-muted-foreground" />
                        ) : (
                          <ShieldCheck className="size-3.5 text-primary" />
                        )}
                        {option.label}
                      </span>
                      <span className="mt-0.5 block text-xs leading-4 text-muted-foreground/75">
                        {option.description}
                      </span>
                    </span>
                  </label>
                );
              })}
            </RadioGroup>

            <p className="mx-4 mb-1 border-t border-border/50 px-0 pt-2 text-xs leading-5 text-muted-foreground sm:mx-5">
              {READONLY_COVERAGE_NOTE}
            </p>

            {migration ? (
              <p
                role="status"
                className="mx-4 mb-1 rounded-md border border-border/60 bg-muted/30 px-2.5 py-1.5 text-xs leading-5 text-muted-foreground sm:mx-5"
              >
                {migration}
              </p>
            ) : null}

            <SettingsFieldRow
              label="保存设备角色"
              description={
                dirty
                  ? "选择已改：点保存后以后端回读值为准，立即生效（闸门在 core，无需二次确认）。"
                  : "选择与已保存值一致时不重复落盘；保存接口只接受 role 一个白名单键。"
              }
              operational
            >
              <div className="flex items-center gap-2">
                {restoreVisible ? (
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    className="text-muted-foreground"
                    disabled={pending}
                    onClick={onRestoreDefault}
                    title={`恢复默认：${roleLabel(fallback)}`}
                  >
                    <RotateCcw />
                    恢复默认
                  </Button>
                ) : null}
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  disabled={!canSaveRole(policy, selected, pending)}
                  onClick={() => void onSave()}
                >
                  {saveButtonLabel(pending)}
                </Button>
              </div>
            </SettingsFieldRow>

            {inlineError ? (
              <p role="alert" className="border-b border-border/50 px-4 py-2 text-xs text-danger sm:px-5">
                {inlineError}
              </p>
            ) : null}

            <div className="mx-4 py-2.5 sm:mx-5">
              <p className="text-xs font-medium leading-4 text-muted-foreground">本机管不到的边界</p>
              <ul className="mt-1 space-y-0.5 text-xs leading-5 text-muted-foreground">
                {RENEWAL_BOUNDARY_NOTES.map((note) => (
                  <li key={note}>· {note}</li>
                ))}
              </ul>
              <p className="mt-1.5 text-xs leading-5 text-muted-foreground/75">
                出厂默认：{fallback ? roleLabel(fallback) : "由后端下发"}；手动续期与自动续期共用同一道闸门，
                <span className="font-medium text-foreground">不存在「确认后强制刷新」的入口</span>。
              </p>
            </div>
          </>
        )}
      </CardContent>
    </SettingsGroup>
  );
}

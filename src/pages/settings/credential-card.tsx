import { useEffect, useState } from "react";
import { Activity, ShieldCheck } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { CardContent } from "@/components/ui/card";
import { Switch } from "@/components/ui/switch";
import { asError } from "@/lib/api/core";
import { getCredentialConfig, saveCredentialConfig } from "@/lib/api/credential";
import type { CredentialConfig } from "@/lib/types/credential";
import { useAccountsStore } from "@/stores/accounts";
import { cn } from "@/lib/utils";

import {
  probeButtonState,
  probeDescription,
  probeResultMessage,
  probeTextState,
  switchDisabled,
  switchTextState,
  writeSwitchDisabled,
  writeSwitchTextState,
  PROBE_TONE_CLASS,
  SWITCH_TONE_CLASS,
  type CredentialPending,
} from "./credential-switch-state";
import { RestoreDefaultsRow, stripDefaults } from "./restore-defaults";
import { SettingsFieldRow, SettingsGroup } from "./rows";

/**
 * R6-06：用本机 WorkBuddy 客户端凭据填补「加密凭据账号」的空档。
 *
 * # 为什么需要这张卡片
 *
 * WorkBuddy 5.6 起把认证文件里的 token 存成加密信封，账号库里导入的也可能是信封。
 * 这类账号过去完全不可用（积分 / 签到 / 旅行全部只拿到「凭据已加密」）。Shift 现在
 * 可以在**本机内存里**解出 access token 用于本次请求 —— 但这属于动用本机凭据，
 * 必须由用户显式打开，且只读与写操作分成两个开关。
 *
 * # 前端只做四件事
 *
 * 1. 展示/切换两个开关（`decryptReadOnly` / `decryptWrite`），带**文字状态**；
 * 2. 保存中只在自己那一行显示「保存中…」，失败的行内红字说明原因；
 * 3. 展示平台探测结论，并提供「立即检测」重新探测一次（R9-05）；
 * 4. 首次说明置位 `firstPromptShown`。
 *
 * 界面上任何地方都不显示、也不请求令牌本身：解密能力没有对外接口。
 *
 * # 状态为什么是 `pending` 而不是 `saving`
 *
 * 改造前只有一个 `saving` 布尔量：它说不清「哪一行在保存」，于是保存期间整张卡片一起
 * 变灰、两行开关同时静默。现在每个动作一个取值，行内文案由
 * `./credential-switch-state` 的纯函数派生（也便于单测）。
 */
export function CredentialCard() {
  const [cfg, setCfg] = useState<CredentialConfig | null>(null);
  const [pending, setPending] = useState<CredentialPending>(null);
  const [loadError, setLoadError] = useState("");
  /** 行内错误：保存 / 检测失败时贴在卡片里，不只弹 toast（R9-05）。 */
  const [inlineError, setInlineError] = useState("");

  /**
   * 探测目标 = 当前档位的客户端。
   *
   * 国内版与国际版的可执行文件、认证文件都不同：在国际版机器上探测国内版客户端，
   * 只会得到一个与眼前界面无关的「不可用」。
   */
  const variant = useAccountsStore((state) => state.variant);

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const loaded = await getCredentialConfig();
        if (!cancelled) setCfg(loaded);
      } catch (error) {
        if (!cancelled) setLoadError(asError(error));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  /**
   * 提交开关位（可选顺带探测一次）并采用回读值。
   *
   * 必须采用回读值而不是本地拼的那一份：后端会把「只读关闭」时的写开关一并归一成
   * 关闭、会忽略提交里的探测结论，探测也会改写 `platformProbe`。拿本地对象当权威状态
   * 会让界面与磁盘不一致。
   *
   * 返回回读值（失败返回 `null`），让「立即检测」能直接拿结论决定提示语。
   */
  async function submit(
    kind: Exclude<CredentialPending, null>,
    patch: Partial<CredentialConfig>,
    successTitle: string,
  ): Promise<CredentialConfig | null> {
    if (!cfg || pending !== null) return null;
    setPending(kind);
    setInlineError("");
    try {
      const saved = await saveCredentialConfig(
        { ...cfg, ...patch },
        { probeNow: kind === "probe", variant },
      );
      setCfg(saved);
      if (kind === "probe") {
        const result = probeResultMessage(saved);
        if (result.ok) {
          toast.success(result.message);
        } else {
          toast.warning(result.message, {
            description: "开关已保存。解密能力不可用时，加密凭据的账号仍按「凭据已加密」处理。",
          });
        }
      } else {
        toast.success(successTitle);
      }
      return saved;
    } catch (error) {
      const message = asError(error);
      setInlineError(kind === "probe" ? `检测失败：${message}` : `保存失败：${message}`);
      toast.error(kind === "probe" ? "检测失败" : "凭据设置保存失败", { description: message });
      return null;
    } finally {
      setPending(null);
    }
  }

  function onToggleReadOnly(next: boolean) {
    // 只读关闭时写开关一并失效：本地先跟着变，避免出现「只读已关、写还亮着」的错觉；
    // 权威结果仍以后端回读值为准。
    void submit(
      "read",
      { decryptReadOnly: next, decryptWrite: next ? cfg?.decryptWrite === true : false },
      next ? "已允许本机凭据用于只读查询" : "已关闭本机凭据解密（只读）",
    );
  }

  function onToggleWrite(next: boolean) {
    void submit(
      "write",
      { decryptWrite: next },
      next ? "已允许本机凭据用于写操作" : "已关闭本机凭据解密（写操作）",
    );
  }

  function onAcknowledgeNotice() {
    void submit("notice", { firstPromptShown: true }, "不再提示");
  }

  /** R9-05「立即检测」：保存（开关不动）并让后端顺带探测一次。 */
  function onProbe() {
    void submit("probe", {}, "已提交检测");
  }

  function onRestoreDefaults() {
    const defaults = cfg?.defaults;
    if (!defaults) return;
    // 恢复默认只回填三个开关位：探测结论由闸门自己写，前端不碰。
    const patch = stripDefaults(defaults);
    void submit(
      "restore",
      {
        decryptReadOnly: patch.decryptReadOnly,
        decryptWrite: patch.decryptWrite,
        firstPromptShown: patch.firstPromptShown,
      },
      "已恢复默认开关",
    );
  }

  const readOnlyOn = cfg?.decryptReadOnly === true;
  const writeOn = cfg?.decryptWrite === true;

  const readOnlyText = switchTextState(readOnlyOn, "read", pending);
  const writeText = writeSwitchTextState(writeOn, readOnlyOn, pending);
  const probeText = probeTextState(cfg?.platformProbe ?? "unknown", pending);
  const probeButton = probeButtonState({ readOnlyOn, pending, hasConfig: cfg !== null });

  return (
    <SettingsGroup id="settings-credential" title="本机客户端凭据">
      <CardContent className="space-y-0 p-0">
        {loadError ? (
          <p className="px-4 py-3 text-xs text-danger sm:px-5">凭据设置读取失败：{loadError}</p>
        ) : !cfg ? (
          <p className="px-4 py-3 text-sm text-muted-foreground sm:px-5">加载配置中…</p>
        ) : (
          <>
            {!cfg.firstPromptShown && (
              <div className="border-b border-border/60 bg-muted/25 px-4 py-3 sm:px-5">
                <div className="flex items-start gap-2">
                  <ShieldCheck className="mt-0.5 size-4 shrink-0 text-muted-foreground" />
                  <div className="min-w-0 space-y-1.5 text-xs leading-5 text-muted-foreground">
                    <p>
                      开启后，加密凭据的账号也能正常查积分、签到与派猫猫：Shift 会用本机
                      WorkBuddy 客户端当前的登录凭据，在内存里解出访问令牌用于本次请求。
                    </p>
                    <p>
                      不会写回账号库、不会改动客户端登录态、不会进入导出备份；解出的令牌只保留
                      最多 5 分钟，refresh token 从不解密。客户端没有登录同一账号时，这些账号
                      仍按原来的「凭据已加密」处理。
                    </p>
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={onAcknowledgeNotice}
                      disabled={switchDisabled(pending)}
                    >
                      {pending === "notice" ? "保存中…" : "知道了"}
                    </Button>
                  </div>
                </div>
              </div>
            )}

            {inlineError && (
              <p role="alert" className="px-4 pt-2.5 text-xs text-danger sm:px-5">
                {inlineError}
              </p>
            )}

            <SettingsFieldRow
              label="只读查询使用本机凭据"
              description="积分、官方用量查询。关闭后写操作开关一并失效，也不再拉起客户端进程。"
              operational
            >
              <div className="flex items-center gap-2">
                <span className={cn("text-xs", SWITCH_TONE_CLASS[readOnlyText.tone])}>
                  {readOnlyText.text}
                </span>
                <Switch
                  aria-label="只读查询使用本机凭据"
                  checked={readOnlyOn}
                  disabled={switchDisabled(pending)}
                  onCheckedChange={onToggleReadOnly}
                />
              </div>
            </SettingsFieldRow>

            <SettingsFieldRow
              label="写操作使用本机凭据"
              description="签到、派猫猫旅行、每日活跃。默认关闭；只在只读开关打开时可开启。"
              operational
            >
              <div className="flex items-center gap-2">
                <span className={cn("text-xs", SWITCH_TONE_CLASS[writeText.tone])}>
                  {writeText.text}
                </span>
                <Switch
                  aria-label="写操作使用本机凭据"
                  checked={writeOn}
                  disabled={writeSwitchDisabled(readOnlyOn, pending)}
                  onCheckedChange={onToggleWrite}
                />
              </div>
            </SettingsFieldRow>

            {/*
              行内错误放在**两行开关下方**：用户刚刚拨的就是这两行，错误紧贴它们才看得见；
              贴在卡片顶部会离操作点太远，仍会退化成「只有 toast」。
            */}
            {inlineError && (
              <p role="alert" className="px-4 pt-2.5 text-xs text-danger sm:px-5">
                {inlineError}
              </p>
            )}

            <SettingsFieldRow
              label="本机客户端解密能力"
              description={probeDescription(cfg)}
              className="border-b-0"
              operational
            >
              <div className="flex items-center gap-2">
                {probeButton.hint && (
                  <span className="text-xs text-muted-foreground/75">{probeButton.hint}</span>
                )}
                <span className={cn("text-xs", PROBE_TONE_CLASS[probeText.tone])}>
                  {probeText.text}
                </span>
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  onClick={onProbe}
                  disabled={probeButton.disabled}
                >
                  <Activity />
                  {probeButton.label}
                </Button>
              </div>
            </SettingsFieldRow>

            <div className="mx-4 sm:mx-5">
              <RestoreDefaultsRow
                description="把两个开关恢复为出厂值（只读开、写关），不改动探测结论。"
                disabled={switchDisabled(pending) || !cfg.defaults}
                onRestore={onRestoreDefaults}
              />
            </div>
          </>
        )}
      </CardContent>
    </SettingsGroup>
  );
}

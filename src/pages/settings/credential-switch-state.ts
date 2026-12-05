import type { CredentialConfig, CredentialProbeState } from "@/lib/types/credential";

/**
 * 凭据开关卡的**纯状态派生**（R9-05）。
 *
 * # 为什么抽出来
 *
 * 这几条规则会同时被「设置页渲染」和「单测」用到。留在组件里只能靠渲染测试覆盖，而
 * 文案与禁用条件一旦各写一份，就会出现 R9-05 报告的界面：开关只有颜色没有文字、
 * 禁用了却不给原因、保存时整张卡片跟着静默。
 *
 * 这个模块不 import React、不读后端：输入是回读值与当前 pending，输出是纯数据。
 */

/**
 * 正在进行的单次写操作；`null` = 空闲。
 *
 * 取代改造前的 `saving: boolean`：布尔量说不清「哪一行在保存」，于是保存期间两行
 * 开关都只能一起变灰、一起显示同一个状态。
 */
export type CredentialPending = null | "read" | "write" | "probe" | "notice" | "restore";

/** 两行开关各自的标识（同时也是 `pending` 的两个取值）。 */
export type CredentialSwitchKind = "read" | "write";

/** 开关状态的语义色调（具体 class 见 [`SWITCH_TONE_CLASS`]）。 */
export type SwitchTone = "on" | "off" | "busy";

export interface SwitchTextState {
  /** `需先开启只读` 只出现在写开关行（见 [`writeSwitchTextState`]）。 */
  text: "已开启" | "已关闭" | "保存中…" | "需先开启只读";
  tone: SwitchTone;
}

/** 行内文字色调 → class（纯展示映射，集中一处，便于深浅色统一）。 */
export const SWITCH_TONE_CLASS: Record<SwitchTone, string> = {
  on: "text-success",
  off: "text-muted-foreground",
  busy: "text-muted-foreground",
};

export type ProbeTone = "ok" | "failed" | "unknown" | "busy";

export interface ProbeTextState {
  text: "可用" | "不可用" | "尚未探测" | "检测中…";
  tone: ProbeTone;
}

/** 探测结论的文字色调 → class（`failed` 用 warning 而非 danger：可以照常保存开关）。 */
export const PROBE_TONE_CLASS: Record<ProbeTone, string> = {
  ok: "text-success",
  failed: "text-warning",
  unknown: "text-muted-foreground",
  busy: "text-muted-foreground",
};

/**
 * 某一行开关此刻该显示什么。
 *
 * 规则：
 * - 空闲：按实际开关位显示 `已开启` / `已关闭`；
 * - 这一行在保存：`保存中…`；
 * - 「恢复默认」会同时改两个开关，因此两行都显示 `保存中…`；
 * - 其它 pending（`notice` / `probe`）只影响自己那一行/那个按钮，开关文字保持实际状态
 *   —— 用户点「立即检测」时不该看到开关变成「保存中…」。
 */
export function switchTextState(
  enabled: boolean,
  kind: CredentialSwitchKind,
  pending: CredentialPending,
): SwitchTextState {
  if (pending === kind || pending === "restore") {
    return { text: "保存中…", tone: "busy" };
  }
  return enabled ? { text: "已开启", tone: "on" } : { text: "已关闭", tone: "off" };
}

/** 只读关闭时写开关与「立即检测」共用的禁用原因。 */
export const NEED_READ_ONLY = "需先开启只读";

/**
 * 写开关这一行该显示什么。
 *
 * 与只读行的差别：只读关闭时**用禁用原因替代状态文字**（`需先开启只读`），因为此时
 * 写开关恒为关闭，「已关闭」既没有信息量、也没告诉用户该怎么打开它。
 */
export function writeSwitchTextState(
  writeOn: boolean,
  readOnlyOn: boolean,
  pending: CredentialPending,
): SwitchTextState {
  if (pending === "write" || pending === "restore") {
    return { text: "保存中…", tone: "busy" };
  }
  if (!readOnlyOn) return { text: NEED_READ_ONLY, tone: "off" };
  return writeOn ? { text: "已开启", tone: "on" } : { text: "已关闭", tone: "off" };
}

/** 任何写操作进行中，两个开关都禁用（避免并发提交互相覆盖回读值）。 */
export function switchDisabled(pending: CredentialPending): boolean {
  return pending !== null;
}

/** 写开关：只读关闭时**保持禁用**（后端也会把写开关归一成关闭）。 */
export function writeSwitchDisabled(readOnlyOn: boolean, pending: CredentialPending): boolean {
  return pending !== null || !readOnlyOn;
}

/** 「本机客户端解密能力」这一行的文字状态。 */
export function probeTextState(
  probe: CredentialProbeState,
  pending: CredentialPending,
): ProbeTextState {
  if (pending === "probe") return { text: "检测中…", tone: "busy" };
  switch (probe) {
    case "ok":
      return { text: "可用", tone: "ok" };
    case "failed":
      return { text: "不可用", tone: "failed" };
    default:
      return { text: "尚未探测", tone: "unknown" };
  }
}

export interface ProbeButtonInput {
  readOnlyOn: boolean;
  pending: CredentialPending;
  /** 配置还没读到（`cfg === null`）时不能探测：没有 `variant` 之外的依据也没有回读值可更新。 */
  hasConfig: boolean;
}

export interface ProbeButtonState {
  disabled: boolean;
  label: "立即检测" | "检测中…";
  /** 禁用原因；`null` = 可点。禁用却不说原因正是 R9-05 要修的问题。 */
  hint: string | null;
}

/**
 * 「立即检测」按钮的状态。
 *
 * 禁用条件（三条缺一不可）：
 * 1. `!readOnlyOn`：只读关闭时不探测 —— 探测要拉起客户端取密钥，用户已经声明不用
 *    本机凭据了，就不该为它启动进程；
 * 2. `pending !== null`：任何写操作在跑都不并发提交；
 * 3. `!hasConfig`：配置还没读到时没有可信的基线。
 */
export function probeButtonState({ readOnlyOn, pending, hasConfig }: ProbeButtonInput): ProbeButtonState {
  if (!hasConfig) return { disabled: true, label: "立即检测", hint: null };
  if (!readOnlyOn) return { disabled: true, label: "立即检测", hint: NEED_READ_ONLY };
  if (pending !== null) {
    return {
      disabled: true,
      label: pending === "probe" ? "检测中…" : "立即检测",
      hint: null,
    };
  }
  return { disabled: false, label: "立即检测", hint: null };
}

/**
 * 探测结论的说明：把「什么时候会重试」与「检测的是哪个档位」讲清楚。
 *
 * 档位必须写进文案：探测结论在 `credential.json` 里是**全局单值**（既有设计，不按档位
 * 分开存），结论只反映**当前档位**的 live 文件。同时用国内版与国际版的用户切换档位后
 * 再检测会覆盖上一个结论 —— 不说明白，用户会以为「明明刚才还可用」。
 */
export function probeDescription(cfg: CredentialConfig): string {
  const scope = "「立即检测」按当前档位（国内版 / 国际版）验证；结论只存一份，切换档位后重新检测会覆盖。";
  const version = cfg.platformProbeVersion ? `（客户端 ${cfg.platformProbeVersion}）` : "";
  switch (cfg.platformProbe) {
    case "ok":
      return `已在本机验证通过${version}。客户端升级后会重新验证一次。仅对客户端当前登录的那个账号生效——切换账号后需在客户端切回该账号。${scope}`;
    case "failed":
      return `本机当前验证未通过${version}，不会反复重试；客户端升级后会自动再验一次。${scope}`;
    default:
      return `首次用到时会自动验证一次；验证通过后才真正启用解密。${scope}`;
  }
}

/**
 * 探测结束后的提示语（成功 toast 的正文），把结论与版本一次说清。
 *
 * 探测"失败"不是保存失败：返回的仍然是成功提示，只是文案不同 —— 调用方用
 * `toast.warning` 展示 `ok === false` 的那一档。
 */
export function probeResultMessage(cfg: CredentialConfig): { ok: boolean; message: string } {
  const version = cfg.platformProbeVersion ? `客户端 ${cfg.platformProbeVersion}` : "未取到客户端版本";
  if (cfg.platformProbe === "ok") {
    return { ok: true, message: `本机客户端解密可用（${version}）` };
  }
  if (cfg.platformProbe === "failed") {
    return { ok: false, message: `本机客户端解密不可用（${version}）` };
  }
  return { ok: false, message: `未得到探测结论（${version}）` };
}

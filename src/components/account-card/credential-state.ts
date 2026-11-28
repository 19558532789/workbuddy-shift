import type { AccountMeta, CredentialConfig } from "@/lib/types";

/**
 * 信封账号的凭据 chip 该说什么（R9-07）：按**有效读取能力**派生，而不是按 token 的存储形态。
 *
 * # 为什么需要这个模块
 *
 * R6-02 加「凭据已加密」时它是对的：那时候信封账号确实读不了明文，chip 是在替换一个
 * 更误导的「需重新登录」。R6-06 之后只读解密默认开启，信封账号的积分与官方用量已经
 * 走「读本机 live 凭据 → 内存解密 → 发请求」这条路 —— 积分都显示出来了，chip 还挂着
 * 「凭据已加密」，用户只能读成「这账号其实还是不能用」。
 *
 * chip 要回答的问题因此从「token 是什么形态」变成「**现在能不能读**」：
 * - 能读（只读解密开 + 平台探测没失败）→「按需解密」；
 * - 读不了 → 仍然是「凭据已加密」，但 tooltip 说清是**哪一种**读不了、该怎么修。
 *
 * # 为什么是纯函数
 *
 * 判定要同时看账号与全局配置，放进 `status-chips.tsx` 只能靠渲染测试覆盖；而该文件已在
 * ARCHITECTURE 的「>500 行」豁免表里，继续堆判定会让它更难拆。这里不 import React、
 * 不读后端，输入是账号与配置，输出是纯数据。
 */

/**
 * 「删除该账号后重新 OAuth 扫码」——账号真的失效时**唯一**的恢复路径（R6-05 / R6-02 共用）。
 *
 * 只在这一处定义：失效提示、凭据 chip 的三种加密说明都要提它，各写一遍必然漂移。
 */
export const OAUTH_RELOGIN_RECOVERY = "删除该账号后重新 OAuth 扫码";

/** 「需重新登录 / Token 已过期」chip 的 hover 说明（R6-05）。 */
export const RELOGIN_RECOVERY_HINT = `若客户端仍可正常使用，请${OAUTH_RELOGIN_RECOVERY}`;

/** 信封（加密）凭据账号的 chip 文案（R6-02）：读不到明文时用它。 */
export const ENCRYPTED_CREDENTIAL_LABEL = "凭据已加密";

/**
 * 能按需解密时的 chip 文案（R9-07）。
 *
 * 只用「按需」两个字交代了范围：解密发生在用到的那一刻、在本机内存里，凭据本身仍是信封。
 */
export const DECRYPTABLE_CREDENTIAL_LABEL = "按需解密";

/**
 * 「按需解密」的 hover 说明。
 *
 * 必须点明**写操作要另外开**：只读解密只管积分与官方用量，用户看到「按需解密」很容易
 * 以为签到 / 旅行也通了（那需要 `decryptWrite`，默认关闭）。
 */
export const DECRYPTABLE_CREDENTIAL_HINT =
  "凭据以加密信封保存；积分与官方用量按需在本机内存解密。签到、旅行等写操作需在设置中另开「写解密」";

/**
 * 「凭据已加密」的默认说明（配置未加载 / 读取失败时用它，与 R6-02 原文一致）。
 *
 * 配置没读到就**不能**断言「读不了」：这种时候只能给出两条通用路径，等配置到了再细分。
 */
export const ENCRYPTED_CREDENTIAL_HINT = `可用本机客户端凭据读取，或${OAUTH_RELOGIN_RECOVERY}`;

/** 只读解密开关关着时的说明：这是用户自己能改的一步，所以直接写路径。 */
export const ENCRYPTED_CREDENTIAL_READ_OFF_HINT =
  "在 设置 → 凭据解密 开启只读解密后，才能查询积分与官方用量";

/** 平台探测明确失败时的说明：本机解不了，换机器或重新登录才有用。 */
export const ENCRYPTED_CREDENTIAL_PROBE_FAILED_HINT =
  `本机平台无法自动解密；请在客户端查看，或${OAUTH_RELOGIN_RECOVERY}`;

/**
 * 判定依据。
 *
 * 单测与后续调参要靠它区分「同一个文案、不同原因」：三种 `encrypted-*` 的 chip 文字
 * 完全一样，只有 hint 与可操作性不同。
 */
export type CredentialChipReason =
  | "decryptable"
  | "read-off"
  | "probe-failed"
  | "config-missing";

export interface CredentialChipState {
  /** 展示文案：只可能是两个常量之一（两态 chip，形态不变）。 */
  label: typeof DECRYPTABLE_CREDENTIAL_LABEL | typeof ENCRYPTED_CREDENTIAL_LABEL;
  /** hover 说明，逐种原因不同。 */
  hint: string;
  /** 为什么是这个文案。 */
  reason: CredentialChipReason;
}

/**
 * 信封账号的凭据 chip 状态；**非信封账号返回 `null`**（不渲染该 chip）。
 *
 * 判定顺序与理由（顺序会影响 `read-off` 与 `probe-failed` 同时成立时的结论）：
 *
 * 1. 非 `envelope` → `null`。`plain` / `missing` / 缺省（旧后端、旧快照）完全走改造前
 *    的「需重新登录 / Token 已过期」逻辑，本模块不参与；
 * 2. 配置未加载（`config == null`，含读取失败）→ 「凭据已加密」+ 通用说明。配置是增强，
 *    首屏不得因为**还没读到**就误判成「按需解密」；
 * 3. `platformProbe === "failed"` → 「凭据已加密」+ 本机不可用说明。**排在只读开关之前**：
 *    平台解不了的时候，让用户去打开只读开关是死路（打开也解不了），先说真话；
 *    探测为 `unknown` 不算失败 —— 那只是「还没验过」，首次使用时会验，Windows 读取侧
 *    还把 `unknown` 归一成 `ok`；
 * 4. `decryptReadOnly !== true` → 「凭据已加密」+ 去设置开启的路径；
 * 5. 其余 → 「按需解密」。写开关不单独出 chip：后端 `resolve_credential_config` 保证
 *    「写开则读必开」，读写差异写在 hint 里。
 */
export function credentialChipState(
  account: AccountMeta,
  config: CredentialConfig | null | undefined,
): CredentialChipState | null {
  if (account.credentialKind !== "envelope") return null;

  if (!config) {
    return {
      label: ENCRYPTED_CREDENTIAL_LABEL,
      hint: ENCRYPTED_CREDENTIAL_HINT,
      reason: "config-missing",
    };
  }

  if (config.platformProbe === "failed") {
    return {
      label: ENCRYPTED_CREDENTIAL_LABEL,
      hint: ENCRYPTED_CREDENTIAL_PROBE_FAILED_HINT,
      reason: "probe-failed",
    };
  }

  if (config.decryptReadOnly !== true) {
    return {
      label: ENCRYPTED_CREDENTIAL_LABEL,
      hint: ENCRYPTED_CREDENTIAL_READ_OFF_HINT,
      reason: "read-off",
    };
  }

  return {
    label: DECRYPTABLE_CREDENTIAL_LABEL,
    hint: DECRYPTABLE_CREDENTIAL_HINT,
    reason: "decryptable",
  };
}

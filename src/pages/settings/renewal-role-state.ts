/**
 * 设置页「续期主机与只读」卡的纯逻辑（文案 / 脏检查 / 迁移提示）。
 *
 * 为什么单独一层而不全写在组件里：这些判定要能被 Vitest 直接钉住（角色选择是否可保存、
 * 迁移期提示的计数口径、默认值优先来自后端），组件只负责渲染。所有**状态**仍然以后端
 * 回包为准：这里不猜角色、不猜 ownership，只翻译后端字段。
 */

import type {
  RenewalOwnershipSnapshot,
  RenewalPolicy,
  RenewalRole,
} from "@/lib/types";

/** 角色在用户界面的全称（含唯一主机语义，避免「primary」直译）。 */
export const RENEWAL_ROLE_LABELS: Record<RenewalRole, string> = {
  primary: "负责续期（唯一主机）",
  readonly: "只读副机",
};

/** 两个角色选项的文案（顺序固定：先主机、后只读）。 */
export const RENEWAL_ROLE_OPTIONS: ReadonlyArray<{
  value: RenewalRole;
  label: string;
  description: string;
}> = [
  {
    value: "primary",
    label: "本机负责续期（唯一主机）",
    description:
      "本机为账号发起刷新、写回新凭据。同一时刻只允许一台机器负责续期；两台都设为主机时本机无法自动侦测。",
  },
  {
    value: "readonly",
    label: "本机只读（副机）",
    description:
      "本机所有续期入口都不会发出刷新令牌请求，也不会执行切号/安全交接等凭据写回动作；普通查询在凭据可用时仍继续。",
  },
];

/** 只读生效后的覆盖面说明（契约 0/1.1/6 的用户可见版本）。 */
export const READONLY_COVERAGE_NOTE =
  "只读生效后，本机所有会产生 POST /auth/token/refresh 的入口——后台保活、立即续期、401 兜底、" +
  "签到、积分、派猫猫旅行、每日活跃、自动轮换、令牌复核、CLI/WebUI、启动任务——请求数都是 0；" +
  "需要写回凭据的切号与安全交接同样被禁止。普通资源请求（访问令牌可用时）不受此闸门限制。";

/** 本机文件管不到的外部边界（报告「不能承诺什么」的用户可见版本）。 */
export const RENEWAL_BOUNDARY_NOTES: readonly string[] = [
  "本机角色文件无法约束官方 WorkBuddy 客户端、另一台离线机器、旧版 Shift、导出文件持有人或上游管理员撤销。",
  "两台互相离线的安装仍可能都被用户设为主机；本机无法跨机 fencing，请人工保证唯一主机。",
  "不承诺以后绝不出现 401；承诺的是本构建在可观察路径上 fail closed，并给出 OAuth 恢复步骤。",
];

/** 角色选项的显示名。 */
export function roleLabel(role: RenewalRole): string {
  return RENEWAL_ROLE_LABELS[role];
}

/**
 * 角色来源提示：只在磁盘状态与默认值不一致（读坏 / 从未保存）时给，避免正常用户看到噪音。
 *
 * 取值来自 core 的 `roleSource`：`file`（正常落盘）/ `missing-defaulted`（文件缺失）/
 * `invalid-defaulted`（文件值非法，已按 primary 读取）。
 */
export function roleSourceNotice(policy: RenewalPolicy | null): string | null {
  if (!policy) return null;
  switch (policy.roleSource) {
    case "invalid-defaulted":
      return "设备角色配置文件里的值无效，已按默认值「负责续期」读取；请重新选择并保存，确认本机角色。";
    case "missing-defaulted":
      return "尚未保存过设备角色，当前按默认值「负责续期」运行；账号所有权仍默认未知，迁移期不会自动续期。";
    default:
      return null;
  }
}

/** 选择值与已保存值是否不同（未加载时不算脏）。 */
export function roleDirty(
  policy: RenewalPolicy | null,
  selected: RenewalRole | null,
): boolean {
  return Boolean(policy && selected && selected !== policy.role);
}

/**
 * 「保存并回读」是否可点。
 *
 * 必须同时满足：配置已加载、选择值有效、与已保存值不同、没有在途保存。
 * 未改动时保持禁用：反复点保存会制造无意义的落盘与回读竞态。
 */
export function canSaveRole(
  policy: RenewalPolicy | null,
  selected: RenewalRole | null,
  pending: boolean,
): boolean {
  return Boolean(policy && selected && !pending && selected !== policy.role);
}

/** 保存按钮文案（pending 时明确「保存中」）。 */
export function saveButtonLabel(pending: boolean): string {
  return pending ? "保存中…" : "保存并回读";
}

/** 保存成功后的提示：必须用**回读值**，不能说「已切换为」本地选中值。 */
export function savedRoleMessage(policy: RenewalPolicy): string {
  return `已保存并回读：本机为${roleLabel(policy.role)}`;
}

/** 后端下发的出厂默认角色；没下发时返回 null（不渲染「恢复默认」入口）。 */
export function defaultRole(policy: RenewalPolicy | null): RenewalRole | null {
  return policy?.defaults?.role ?? null;
}

/**
 * 迁移期提示：按后端 ownership 快照数「当前不会自动续期」的账号。
 *
 * 计数口径 = `allowed === false` 的账号数（后端闸门结论，不是前端按 owner 推断）。
 * 快照未加载 / 全部放行时返回 null（不显示空提示）。
 */
export function migrationHint(snapshot: RenewalOwnershipSnapshot | null): string | null {
  if (!snapshot) return null;
  const blocked = snapshot.accounts.filter((account) => !account.allowed).length;
  if (blocked === 0) return null;
  if (snapshot.role === "readonly") {
    return `本机为只读副机：${blocked} 个账号不会由本机发出续期请求（原因见账号页卡片）。`;
  }
  return (
    `迁移期提示：${blocked} 个账号的凭据所有权尚未交给本机，自动与手动续期都不会发出请求。` +
    "逐账号完成 OAuth 重新登录或安全交接后才会恢复；详情与恢复步骤见账号页的账号卡。"
  );
}

/** 保存成功后的下一步提示（只读方向要给「去账号页确认」的落点）。 */
export function roleSaveHint(policy: RenewalPolicy | null): string | null {
  if (!policy) return null;
  return policy.role === "readonly"
    ? "已生效：本机所有续期入口已按只读阻断；需要续期请回到唯一主机操作。"
    : "已生效：本机作为唯一主机为已确认所有权的账号续期；所有权未知的账号仍需逐个 OAuth 或安全交接。";
}

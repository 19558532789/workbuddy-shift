/**
 * ISS-05 前端侧错误信封的读取与展示结构。
 *
 * 目标信封（宿主侧落地后）：`{ ok: false, error, code, hint }`
 * - `error`：人话文案，**逐字不变**（旧前端 / 旧脚本兼容，语义与改造前一致）；
 * - `code`：恒非空的稳定错误码，形如 `SHIFT-<模块>-<原因>`；
 * - `hint`：可执行的下一步 + 界面入口路径，可缺失。
 *
 * # 兼容期口径（宿主信封尚未全部落地）
 *
 * Tauri 通道可能只回一个 String（旧 `Err(String)`），HTTP 老响应也可能不带 `code`/`hint`。
 * 此时：
 * 1. 文案里若内嵌 `SHIFT-<模块>-<原因>` 前缀，用正则提取出来当 `code`；
 * 2. 提取不到就 `code = null`——绝不为了凑结构造一个假码；
 * 3. 任何字段缺失都安全降级，**解析本身绝不抛错**。
 *
 * 本模块只放纯函数与类型，不依赖 `api/`、不依赖 React，便于两侧宿主与单测复用。
 */

/** 这次失败是否改动了用户数据；`unknown` = 调用方没给口径，界面按「不确定」展示。 */
export type ChangedData = "changed" | "unchanged" | "unknown";

/** 解析后的一条失败；`message` 与既有 `asError` 口径一致。 */
export interface ShiftErrorInfo {
  /** 人话文案（脱敏前的原文；展示层再过一遍 {@link maskSensitive}）。 */
  message: string;
  /** 稳定错误码 `SHIFT-<模块>-<原因>`；缺失 / 提取不到时为 `null`。 */
  code: string | null;
  /** 可执行的下一步 + 入口路径；缺失时为 `null`。 */
  hint: string | null;
}

/**
 * 阻断类错误码清单。
 *
 * 这类失败 toast 会自动消失、用户来不及读，因此前端必须改用**不会自动消失的对话框**
 * 展示「原因 + 下一步 + 复制诊断」。清单与 core 的 `failure` 模块逐字对齐；
 * 新增阻断码时两处一起改。
 */
export const BLOCKING_CODES = [
  "SHIFT-SESSION-COPY-NOT-READ",
  "SHIFT-SWITCH-PROFILE-RESIDUE",
  "SHIFT-CLI-PROCESS-UNKNOWN",
  "SHIFT-CREDENTIAL-REVOKED",
  "SHIFT-SESSION-RECOVERY-BLOCKED",
] as const;

/** 错误码词法：`SHIFT-` 开头，模块与原因各一段大写字母 / 数字，段间连字符。 */
const SHIFT_CODE_RE = /\bSHIFT-[A-Z0-9]+(?:-[A-Z0-9]+)+\b/;

/** 邮箱（脱敏时只保留域名，本地名打码）。 */
const EMAIL_RE = /([A-Za-z0-9._%+-]+)@([A-Za-z0-9.-]+\.[A-Za-z]{2,})/g;

/** 长串不透明令牌 / id（≥24 位字母数字 / 连字符 / 下划线）；错误码本身不在此列。 */
const TOKEN_RE = /\b[A-Za-z0-9_-]{24,}\b/g;

/** 从一段文案里提取第一个 `SHIFT-...` 错误码；没有则返回 `null`。 */
export function extractCode(text: string): string | null {
  const match = SHIFT_CODE_RE.exec(text);
  return match ? match[0] : null;
}

/** 判断错误码是否属于阻断类；`null` / `undefined` 一律 `false`（不猜）。 */
export function isBlockingCode(code: string | null | undefined): boolean {
  if (code === null || code === undefined) return false;
  return (BLOCKING_CODES as readonly string[]).includes(code);
}

function asRecord(value: unknown): Record<string, unknown> | null {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return null;
  return value as Record<string, unknown>;
}

function asNonEmptyString(value: unknown): string | null {
  return typeof value === "string" && value.trim() !== "" ? value : null;
}

/**
 * 把任意抛出值解析成 {@link ShiftErrorInfo}。
 *
 * 口径与既有 `asError` 保持一致（字符串原样、`Error` 取 `message`、其余 `JSON.stringify`），
 * 在此之上额外读出 `code` / `hint`；缺字段安全降级，不抛错。
 */
export function parseShiftError(value: unknown): ShiftErrorInfo {
  if (typeof value === "string") {
    return { message: value, code: extractCode(value), hint: null };
  }
  if (value instanceof Error) {
    // `ApiFailure` 会把宿主信封的字符串 `code` / `hint` 挂在实例上（ISS-05）：优先取字段，
    // 缺字段再回落到「从文案里提取错误码」的旧口径，保证既有调用点行为不变。
    const structured = value as Error & { shiftCode?: unknown; hint?: unknown };
    return {
      message: value.message,
      code: asNonEmptyString(structured.shiftCode) ?? extractCode(value.message),
      hint: asNonEmptyString(structured.hint),
    };
  }

  const record = asRecord(value);
  if (record) {
    const message =
      asNonEmptyString(record.error) ??
      asNonEmptyString(record.message) ??
      JSON.stringify(value ?? "未知错误");
    const rawCode = asNonEmptyString(record.code);
    const code = rawCode
      ? SHIFT_CODE_RE.test(rawCode)
        ? rawCode
        : extractCode(message)
      : extractCode(message);
    const hint = asNonEmptyString(record.hint);
    return { message, code, hint };
  }

  // 数字 / null / undefined：与既有 `asError` 的怪癖保持一致（null → 带引号的「未知错误」）。
  return { message: JSON.stringify(value ?? "未知错误"), code: null, hint: null };
}

/** 四段式展示结构：发生了什么 / 下一步 / 是否改动数据。 */
export interface FailureSegment {
  /** 发生了什么（已脱敏）。 */
  whatHappened: string;
  /** 下一步（`hint` 优先，缺省回落通用入口提示）。 */
  nextStep: string;
  /** 是否改动数据；调用方缺省传 `unknown`。 */
  changedData: ChangedData;
}

/** 没有 `hint` 时的通用下一步入口提示。 */
const FALLBACK_NEXT_STEP =
  "可在「设置 → 诊断包」预览 / 导出诊断后反馈；若界面一直无法恢复，请从托盘菜单检查更新。";

/**
 * 把一条失败组装成四段式展示结构（纯函数，不读网络 / 磁盘）。
 *
 * @param info 解析后的失败
 * @param opts.changedData 是否改动数据；缺省 `unknown`（界面显示「不确定」）
 * @param opts.entryHint 调用方给的下一步入口提示；`hint` 缺失时回落使用
 */
export function describeFailure(
  info: ShiftErrorInfo,
  opts: { changedData?: ChangedData; entryHint?: string } = {},
): FailureSegment {
  return {
    whatHappened: maskSensitive(info.message),
    nextStep: info.hint?.trim() || opts.entryHint?.trim() || FALLBACK_NEXT_STEP,
    changedData: opts.changedData ?? "unknown",
  };
}

/**
 * 脱敏：去掉邮箱本地名、长串令牌 / id；错误码原样保留。
 * 诊断文本与 toast 展示前都过一遍，保证复制出去的内容不含 token、完整账号 id / 邮箱。
 */
export function maskSensitive(text: string): string {
  return text
    .replace(EMAIL_RE, "***@$2")
    .replace(TOKEN_RE, (match) => (SHIFT_CODE_RE.test(match) ? match : "***"));
}

const CHANGED_DATA_LABEL: Record<ChangedData, string> = {
  changed: "已改动数据",
  unchanged: "未改动数据",
  unknown: "是否改动数据：不确定",
};

/**
 * 组装「复制诊断信息」的纯文本。
 *
 * 内容含：错误码、原因、下一步、数据影响、界面入口与日志路径提示；
 * 不含 token、完整账号 id / 邮箱（原因行先经 {@link maskSensitive} 脱敏）。
 */
export function buildDiagnostic(
  errors: readonly ShiftErrorInfo[],
  opts: { source?: string; changedData?: ChangedData; entryHint?: string } = {},
): string {
  const lines: string[] = [
    "WorkBuddy Shift 失败诊断",
    `时间: ${new Date().toISOString()}`,
    `来源: ${opts.source?.trim() || "未知界面"}`,
  ];

  errors.forEach((info, index) => {
    const segment = describeFailure(info, opts);
    lines.push(`--- 第 ${index + 1} 条 ---`);
    lines.push(`错误码: ${info.code ?? "（未提供）"}`);
    lines.push(`原因: ${segment.whatHappened}`);
    lines.push(`下一步: ${segment.nextStep}`);
  });

  lines.push(`数据影响: ${CHANGED_DATA_LABEL[opts.changedData ?? "unknown"]}`);
  lines.push("完整排障信息：设置 → 诊断包 → 预览 / 导出；本机错误日志见设置 → 错误日志。");
  return lines.join("\n");
}

/** 从一组失败里挑出第一条阻断类；没有阻断类时返回 `null`。 */
export function findBlockingError(
  errors: readonly ShiftErrorInfo[],
): ShiftErrorInfo | null {
  return errors.find((info) => isBlockingCode(info.code)) ?? null;
}

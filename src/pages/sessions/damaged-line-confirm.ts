/**
 * 「中间坏行」的二次确认：解析后端诊断、生成确认文案、取出跳过记账。
 *
 * 为什么单独一个纯函数模块：这段逻辑决定「要不要给用户一个丢数据的按钮」，判错的代价
 * 不对称——多给一个入口会让人误以为还有更宽松的默认值，少给一个入口只是维持现状。
 * 因此全部做成可单测的纯函数，界面层只负责弹框与重试。
 */

/** 拦路的坏行位置：行号 1-based，`bytes` 是那一行的 UTF-8 字节数。 */
export interface DamagedLineHint {
  line: number;
  bytes: number;
}

/** 命中坏行诊断的原文（重试提示与日志排查都靠它，不要只留解析结果）。 */
export interface DamagedLineMatch extends DamagedLineHint {
  message: string;
}

/**
 * 二次确认的正文：**逐字固定**。
 *
 * 「可能导致缺失 1–2 条记录」必须留着：一行 JSONL 正常就是一条记录，但粘连形态下可能是
 * 两条，说少了会让用户以为损失可控到 1 条。
 */
export function damagedLineConfirmText(hint: DamagedLineHint): string {
  return `第 ${hint.line} 行（${hint.bytes} 字节）无法解析。继续将跳过该行，可能导致缺失 1–2 条记录。`;
}

/**
 * 从后端诊断里解析出「拦路的坏行」。
 *
 * 判据（缺一不可，缺任一条就返回 `null`，界面保持原来的错误提示）：
 * 1. 同时出现 `第 N 行` 与 `该行 M 字节`：这是 `describe_parse_failure` 的完整骨架。
 *    只有前者的是「已跳过第 N 行（M 字节）」这类**成功记账**，不是待确认的失败；
 * 2. 不是 `文件末行`：末行形态由既有的「末行截断」修复自动处理（保留完整值、只丢残尾），
 *    再给一个「跳过整行」的按钮，会让人以为要连带丢掉已经写完整的记录；
 * 3. 取**第一个** `第 N 行`：诊断里还会出现「第 1 列」，列号绝不能当行号。
 */
export function parseDamagedLine(message: string): DamagedLineHint | null {
  if (!message) return null;
  // 末行形态：整行跳过帮不上忙（既有修复会保住行内完整记录）。
  if (message.includes("文件末行")) return null;
  const line = /第\s*(\d+)\s*行/.exec(message);
  const bytes = /该行\s*(\d+)\s*字节/.exec(message);
  if (!line || !bytes) return null;
  const lineNo = Number(line[1]);
  const byteCount = Number(bytes[1]);
  // 0 行 / 0 字节都不可能是真实坏行（行号 1-based；空行另有专门文案）。
  if (!Number.isFinite(lineNo) || !Number.isFinite(byteCount)) return null;
  if (lineNo < 1 || byteCount < 1) return null;
  return { line: lineNo, bytes: byteCount };
}

/**
 * 在若干条错误里找第一条「拦路的坏行」。
 *
 * 一次提交可能多个会话同时失败，但二次确认只针对**同一份正文**重试：取第一条足以说明
 * 「这类失败可以被显式跳过」，用户确认后整批重试（其余失败项的重试成本与原来一致）。
 */
export function findDamagedLine(messages: readonly string[]): DamagedLineMatch | null {
  for (const message of messages) {
    const hint = parseDamagedLine(message);
    if (hint) return { ...hint, message };
  }
  return null;
}

/**
 * 界面该不该弹「跳过并继续」。
 *
 * `dropDamagedLines` = 本次请求**已经**带了跳过开关：带着开关还失败，说明问题不在这一行
 * （例如跳过之后记录数仍对不上），继续问只会变成死循环。返回 `null` 时调用方必须保持
 * 原来的错误提示，不得自动重试——这是「解析不出行号就不弹框、不自动重试」的唯一判据。
 */
export function shouldAskToDrop(
  messages: readonly string[],
  dropDamagedLines: boolean,
): DamagedLineMatch | null {
  if (dropDamagedLines) return null;
  return findDamagedLine(messages);
}

/**
 * 从复制报告里取出「已跳过第 N 行」这类记账，用于成功后的结果提示。
 *
 * 跳过是有损操作，成功也必须说清「丢了哪一行」：只报「已复制 N 个会话」等于把损失藏起来。
 */
export function skippedLineNotes(report: {
  copied?: { sourceRepaired?: string }[];
}): string[] {
  const notes = (report.copied ?? [])
    .map((item) => item.sourceRepaired)
    .filter((note): note is string => Boolean(note));
  return notes.filter((note) => note.includes("已跳过第"));
}

import { toast } from "sonner";

import { shiftErrorOf } from "@/lib/api";

/**
 * 失败提示的统一正文（ISS-05 接线）。
 *
 * 口径：**发生了什么**（与 `asError` 逐字一致的 message）+ **下一步**（宿主 `hint`）+
 * **错误码**（可复制的稳定标识）。缺字段时逐项省略，不补猜测文案。
 *
 * 为什么不用 `asError`：它只回 message，用户拿不到「该点哪里」；但 `asError` 仍是既有
 * 一百多处调用点的契约，不能替换，所以新提示统一走这里。
 */
export function failureDescription(error: unknown): string {
  const info = shiftErrorOf(error);
  const parts: string[] = [];
  const message = info.message.trim();
  if (message) parts.push(message);
  const hint = info.hint?.trim();
  if (hint) parts.push(`下一步：${hint}`);
  if (info.code) parts.push(`错误码：${info.code}`);
  return parts.join("；");
}

/**
 * 失败 toast：阻断类错误不要用它（toast 会自动消失），改用 `BlockingErrorDialog`。
 *
 * 展示时长放宽到 8 秒：带「下一步」的文案比一句话长，默认 4 秒读不完。
 */
export function notifyFailure(title: string, error: unknown): void {
  toast.error(title, { description: failureDescription(error), duration: 8000 });
}

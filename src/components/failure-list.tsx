import { useState } from "react";
import { Check, ChevronDown, ChevronRight, Copy } from "lucide-react";
import { toast } from "sonner";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { writeClipboardText } from "@/lib/clipboard";
import {
  buildDiagnostic,
  describeFailure,
  maskSensitive,
  type ChangedData,
  type ShiftErrorInfo,
} from "@/lib/types/shift-error";
import { cn } from "@/lib/utils";

interface FailureListProps {
  /** 解析后的失败条目；空数组整块不渲染。 */
  errors: readonly ShiftErrorInfo[];
  /** 来源标识（界面 / 操作名），写进复制诊断文本，便于作者定位。 */
  source?: string;
  /** 是否改动数据；缺省按「不确定」展示。 */
  changedData?: ChangedData;
  /** 紧凑模式：toast 内使用，去掉外层卡片间距。 */
  compact?: boolean;
  /** 初次挂载是否展开多条列表；缺省收起。 */
  initiallyExpanded?: boolean;
}

/**
 * 失败条目列表（toast 描述位的呈现组件）。
 *
 * N 条失败不再 `join("；")` 压成一行：单条直接展开，多条默认收起并给出「展开 N 条失败」，
 * 每条显示错误码徽标 + 原因 + 下一步提示；「复制诊断信息」按钮复制脱敏后的诊断文本
 * （含 code / hint、入口路径与日志提示，不含 token、完整账号 id / 邮箱）。
 *
 * 组件本身不判阻断类：阻断类由 {@link BlockingErrorDialog} 接管，不进 toast。
 */
export function FailureList({ errors, source, changedData, compact, initiallyExpanded }: FailureListProps) {
  const [expanded, setExpanded] = useState(initiallyExpanded ?? false);
  const [copied, setCopied] = useState(false);

  if (errors.length === 0) return null;

  const multiple = errors.length > 1;

  async function copyDiagnostic() {
    const text = buildDiagnostic(errors, { source, changedData });
    const ok = await writeClipboardText(text);
    if (ok) {
      setCopied(true);
      toast.success("诊断信息已复制");
      window.setTimeout(() => setCopied(false), 2000);
    } else {
      toast.error("复制失败", { description: "剪贴板不可用，可展开条目后手动选中复制。" });
    }
  }

  return (
    <div className={cn("flex flex-col gap-2", !compact && "py-1")}>
      {multiple && (
        <button
          type="button"
          onClick={() => setExpanded((value) => !value)}
          className="flex w-fit items-center gap-1 text-xs font-medium text-foreground hover:underline"
        >
          {expanded ? (
            <ChevronDown className="size-3.5" />
          ) : (
            <ChevronRight className="size-3.5" />
          )}
          {expanded ? "收起失败条目" : `展开 ${errors.length} 条失败`}
        </button>
      )}

      {(!multiple || expanded) && (
        <ul className="flex flex-col gap-2">
          {errors.map((info, index) => {
            const segment = describeFailure(info, { changedData });
            return (
              <li key={`${info.code ?? "error"}-${index}`} className="flex flex-col gap-1">
                <div className="flex flex-wrap items-center gap-1.5">
                  {info.code && <Badge variant="danger">{info.code}</Badge>}
                  <span className="text-xs leading-5 text-foreground">{segment.whatHappened}</span>
                </div>
                {info.hint && (
                  <p className="text-xs leading-5 text-muted-foreground">
                    下一步：{maskSensitive(info.hint)}
                  </p>
                )}
              </li>
            );
          })}
        </ul>
      )}

      <div>
        <Button variant="outline" size="sm" onClick={() => void copyDiagnostic()}>
          {copied ? <Check /> : <Copy />}
          {copied ? "已复制诊断信息" : "复制诊断信息"}
        </Button>
      </div>
    </div>
  );
}

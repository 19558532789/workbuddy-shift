import { useState } from "react";
import { Check, Copy } from "lucide-react";
import { toast } from "sonner";

import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { writeClipboardText } from "@/lib/clipboard";
import {
  buildDiagnostic,
  describeFailure,
  type ChangedData,
  type ShiftErrorInfo,
} from "@/lib/types/shift-error";

const CHANGED_DATA_LABEL: Record<ChangedData, string> = {
  changed: "已改动数据",
  unchanged: "未改动数据",
  unknown: "是否改动数据：不确定",
};

interface BlockingErrorDialogProps {
  /** 阻断类失败；`null` 时对话框关闭。 */
  error: ShiftErrorInfo | null;
  /** 来源标识（界面 / 操作名），写进复制诊断文本。 */
  source?: string;
  /** 是否改动数据；缺省按「不确定」展示。 */
  changedData?: ChangedData;
  onClose: () => void;
}

/**
 * 阻断类失败对话框（ISS-05）。
 *
 * 阻断类错误码（见 `types/shift-error.ts` 的 `BLOCKING_CODES`）toast 会自动消失、用户来不及读，
 * 因此改用这个不会自动消失的对话框：展示「发生了什么 / 下一步 / 数据影响」+ 错误码徽标，
 * 并提供「复制诊断信息」。组件无业务耦合：不判阻断类、不发请求，只按传入的错误呈现。
 *
 * 选择口径：调用方先用 `findBlockingError` 判定——命中阻断类渲染本框、不弹 toast；
 * 未命中再走可自动消失的 toast（`FailureList`）。
 */
export function BlockingErrorDialog({
  error,
  source,
  changedData,
  onClose,
}: BlockingErrorDialogProps) {
  const [copied, setCopied] = useState(false);
  const segment = error ? describeFailure(error, { changedData }) : null;

  async function copyDiagnostic() {
    if (!error) return;
    const text = buildDiagnostic([error], { source, changedData });
    const ok = await writeClipboardText(text);
    if (ok) {
      setCopied(true);
      toast.success("诊断信息已复制");
      window.setTimeout(() => setCopied(false), 2000);
    } else {
      toast.error("复制失败", { description: "剪贴板不可用，可手动选中诊断文本复制。" });
    }
  }

  return (
    <AlertDialog open={error !== null} onOpenChange={(next) => { if (!next) onClose(); }}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>操作被阻断</AlertDialogTitle>
          <AlertDialogDescription>
            这次操作没有继续执行；请按下方下一步处理，必要时复制诊断信息反馈。
          </AlertDialogDescription>
        </AlertDialogHeader>

        <div className="flex flex-col gap-2 text-sm">
          {error?.code && <Badge variant="danger">{error.code}</Badge>}
          <p>
            <span className="text-muted-foreground">发生了什么：</span>
            {segment?.whatHappened ?? ""}
          </p>
          <p>
            <span className="text-muted-foreground">下一步：</span>
            {segment?.nextStep ?? ""}
          </p>
          <p className="text-muted-foreground">
            数据影响：{CHANGED_DATA_LABEL[changedData ?? "unknown"]}
          </p>
        </div>

        <AlertDialogFooter>
          <AlertDialogCancel onClick={onClose}>关闭</AlertDialogCancel>
          <Button variant="outline" onClick={() => void copyDiagnostic()}>
            {copied ? <Check /> : <Copy />}
            {copied ? "已复制诊断信息" : "复制诊断信息"}
          </Button>
          <AlertDialogAction onClick={onClose}>知道了</AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";

/**
 * 切号前的防遗忘拦截框（ISS-11-B）。
 *
 * 触发条件：存在可安全快进的组但一项都没勾；只拦「可快进」项，用户明确不勾的分歧组不拦。
 * 同一次弹窗内只拦一次：选「仍然切换」后由调用方置位，不再打开本框。
 */
export function SwitchUnsyncedGuard({
  open,
  count,
  onProceed,
  onBack,
}: {
  open: boolean;
  /** 可安全快进、尚未勾选的组数。 */
  count: number;
  /** 仍然切换：跳过同步直接执行切换。 */
  onProceed: () => void;
  /** 回去勾选：关闭拦截框，留在弹窗继续操作。 */
  onBack: () => void;
}) {
  return (
    <AlertDialog open={open} onOpenChange={(next) => { if (!next) onBack(); }}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>{`有 ${count} 个会话落后，本次不同步？`}</AlertDialogTitle>
          <AlertDialogDescription>
            这些会话可以安全快进到目标账号；不勾选则本次切换不会同步它们。存在分歧的会话不会被自动覆盖。
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel onClick={onBack}>回去勾选</AlertDialogCancel>
          <Button variant="destructive" onClick={onProceed}>仍然切换</Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

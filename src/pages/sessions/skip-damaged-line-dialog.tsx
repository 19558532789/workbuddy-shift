import { AlertDialog, AlertDialogAction, AlertDialogCancel, AlertDialogContent, AlertDialogDescription, AlertDialogFooter, AlertDialogHeader, AlertDialogTitle } from "@/components/ui/alert-dialog";

import { damagedLineConfirmText, type DamagedLineHint } from "./damaged-line-confirm";

/**
 * 「跳过坏行」的二次确认框。
 *
 * 单独一个组件而不是写在 `add-linked-session-dialog.tsx` 里：那个文件已经承载了来源 / 会话 /
 * 目标三段选择，再塞一层确认框既超阈值，也让「默认焦点在哪」这种细节淹没在长 JSX 里。
 *
 * 三条硬约束（方案 T1d 第 3 条，改任何一条都要先改用例）：
 * 1. 文案逐字固定（`damagedLineConfirmText`），行号与字节数取实际值；
 * 2. **默认焦点在「取消」**：焦点在「跳过并继续」上时，一次回车就会丢一整行记录；
 * 3. Esc / 点遮罩 / 关闭 = 取消，取消不发任何请求（`onConfirm` 只有点「跳过并继续」才调用）。
 */
export function SkipDamagedLineDialog({ hint, busy, onCancel, onConfirm }: {
  /** `null` = 没有待确认项（此时对话框关闭）。 */
  hint: DamagedLineHint | null;
  busy: boolean;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  return <AlertDialog open={!!hint} onOpenChange={(next) => { if (!next) onCancel(); }}>
    <AlertDialogContent
      onOpenAutoFocus={(event) => {
        // Radix 默认把焦点交给第一个可聚焦元素（这里是「取消」，但不能靠顺序巧合）；
        // 显式 preventDefault 后用 data 属性定位，避免「以后调整按钮顺序就悄悄变成危险默认」。
        event.preventDefault();
        const content = event.target as HTMLElement | null;
        content?.querySelector<HTMLButtonElement>("[data-drop-cancel]")?.focus();
      }}
    >
      <AlertDialogHeader>
        <AlertDialogTitle>跳过这一行继续复制？</AlertDialogTitle>
        <AlertDialogDescription>
          {hint ? damagedLineConfirmText(hint) : ""}
        </AlertDialogDescription>
      </AlertDialogHeader>
      <AlertDialogFooter>
        <AlertDialogCancel data-drop-cancel disabled={busy}>取消</AlertDialogCancel>
        <AlertDialogAction disabled={busy} onClick={(event) => {
          // 自己接管关闭时机：先关框再重试，避免请求失败后还压着一个「跳过」按钮。
          event.preventDefault();
          onConfirm();
        }}>跳过并继续</AlertDialogAction>
      </AlertDialogFooter>
    </AlertDialogContent>
  </AlertDialog>;
}

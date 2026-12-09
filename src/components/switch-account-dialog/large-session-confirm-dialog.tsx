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
import type { NeedsConfirmItem } from "@/lib/types";

import {
  backendWarnings,
  describeLargeSession,
  isOverTwoGibibytes,
  overTwoGibWarning,
} from "./large-session-confirm";

/**
 * 大文件预检二次确认框（ISS-04）。
 *
 * 三条硬约束（与「跳过坏行」确认框同口径，改任何一条都要先改用例）：
 * 1. 五要素逐行展示：大小 / 预计耗时 / 预计内存峰值 / 需要磁盘 / 中断后果；
 * 2. **默认焦点在「取消」**：焦点在「仍然继续」上时一次回车就会带着大文件继续，
 *    必须显式把焦点交给取消按钮，避免以后调整按钮顺序悄悄变成危险默认；
 * 3. Esc / 点遮罩 / 关闭 = 取消，取消不发任何请求（`onConfirm` 只有点「仍然继续」才调用）。
 */
export function LargeSessionConfirmDialog({
  items,
  busy,
  onCancel,
  onConfirm,
}: {
  /** `null` / 空数组 = 没有待确认项（对话框关闭）。 */
  items: NeedsConfirmItem[] | null;
  busy: boolean;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const list = items ?? [];
  return (
    <AlertDialog open={list.length > 0} onOpenChange={(next) => { if (!next) onCancel(); }}>
      <AlertDialogContent
        onOpenAutoFocus={(event) => {
          // Radix 默认把焦点交给第一个可聚焦元素；显式 preventDefault 后定位到取消按钮，
          // 不依赖按钮顺序巧合（与 SkipDamagedLineDialog 同一做法）。
          event.preventDefault();
          const content = event.target as HTMLElement | null;
          content?.querySelector<HTMLButtonElement>("[data-large-cancel]")?.focus();
        }}
      >
        <AlertDialogHeader>
          <AlertDialogTitle>
            {list.length > 1 ? `确认继续处理这 ${list.length} 个大体积会话？` : "确认继续处理这个大体积会话？"}
          </AlertDialogTitle>
          <AlertDialogDescription>
            这些会话体积较大，继续前请确认下面的耗时、磁盘与中断风险。取消则不执行本次复制 / 同步。
            <ul className="mt-3 space-y-3">
              {list.map((item, index) => (
                <li key={item.id ?? item.groupId ?? index} className="rounded-md border p-3">
                  <div className="mb-1 text-sm font-medium">
                    {item.id ? `会话 ${item.id}` : `关联会话组 ${item.groupId ?? index}`}
                  </div>
                  <dl className="grid grid-cols-[7rem_1fr] gap-x-3 gap-y-1 text-sm">
                    {describeLargeSession(item).map((row) => (
                      <div key={row.label} className="contents">
                        <dt className="text-muted-foreground">{row.label}</dt>
                        <dd>{row.value}</dd>
                      </div>
                    ))}
                  </dl>
                  {backendWarnings(item).length > 0 && (
                    <ul className="mt-2 space-y-1 text-xs text-muted-foreground">
                      {backendWarnings(item).map((warning) => (
                        <li key={warning}>· {warning}</li>
                      ))}
                    </ul>
                  )}
                  {isOverTwoGibibytes(item) && (
                    <p className="mt-2 text-xs text-amber-600">{overTwoGibWarning()}</p>
                  )}
                </li>
              ))}
            </ul>
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel data-large-cancel disabled={busy} onClick={onCancel}>
            取消
          </AlertDialogCancel>
          <AlertDialogAction
            disabled={busy}
            onClick={(event) => {
              // 自己接管关闭时机：先关框再重试，避免请求失败后还压着一个「继续」按钮。
              event.preventDefault();
              onConfirm();
            }}
          >
            仍然继续
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

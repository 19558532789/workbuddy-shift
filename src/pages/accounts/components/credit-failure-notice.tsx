import { useState } from "react";
import { TriangleAlert } from "lucide-react";

import { displayName } from "@/lib/account-display";
import type { AccountMeta } from "@/lib/types";
import { useAccountsStore, type CreditFailureState } from "@/stores/accounts";

/** 聚合明细里的一行：账号 + 归类后的文案（原文只进 `title`）。 */
export interface CreditFailureRow {
  id: string;
  name: string;
  message: string;
  detail: string;
  /** 该账号是否还会自动重试（凭据失效不会）。 */
  retrying: boolean;
}

/**
 * 从「账号列表 + 失败表」里挑出当前仍是失败态的行（纯函数，供单测直接钉住）。
 *
 * 顺序跟随账号列表：横幅里的明细与页面上的卡片顺序一致，用户才能对上号。
 * 只有账号库里仍在的 id 才进结果——删掉的账号不该继续出现在横幅里。
 */
export function creditFailureRows(
  accounts: AccountMeta[],
  failures: Record<string, CreditFailureState>,
): CreditFailureRow[] {
  const rows: CreditFailureRow[] = [];
  for (const account of accounts) {
    const failure = failures[account.id];
    if (!failure) continue;
    rows.push({
      id: account.id,
      name: displayName(account),
      message: failure.message,
      detail: failure.detail,
      retrying: failure.nextRetryAt > 0,
    });
  }
  return rows;
}

/**
 * 横幅主文案：数量 + 「会怎样」（正在重试 / 需要重新登录）。
 *
 * 三档而不是两档：一页里既有网络失败又有凭据失效是常态，只说「正在重试」会让
 * 那部分需要动手的账号被含混掉——用户看不出「有几个是真的要我去重新登录」。
 */
export function creditFailureSummary(rows: CreditFailureRow[]): string {
  if (rows.length === 0) return "";
  const retrying = rows.filter((row) => row.retrying).length;
  const needRelogin = rows.length - retrying;
  if (needRelogin === 0) return `${rows.length} 个账号积分获取失败，正在重试`;
  if (retrying === 0) return `${rows.length} 个账号积分获取失败，需重新登录`;
  return `${rows.length} 个账号积分获取失败：${retrying} 个正在重试，${needRelogin} 个需重新登录`;
}

/**
 * 聚合横幅的**渲染本体**（纯展示，无 store 依赖）。
 *
 * 拆出来是为了可测：SSR 下 zustand 的 `getServerSnapshot` 读的是初始 state，
 * `renderToStaticMarkup` 看不到 `setState`，明细只能由入参注入。
 */
export function CreditFailureBanner({ rows }: { rows: CreditFailureRow[] }) {
  const [open, setOpen] = useState(false);
  if (rows.length < 2) return null;

  return (
    <div
      role="status"
      data-credit-failure-notice="true"
      className="mb-4 rounded-xl border border-warning-border bg-warning-soft px-3.5 py-2.5 text-xs leading-5 text-warning"
    >
      <div className="flex min-w-0 items-start gap-2">
        <TriangleAlert className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
        <p className="min-w-0 flex-1">{creditFailureSummary(rows)}</p>
        <button
          type="button"
          aria-expanded={open}
          className="-my-0.5 shrink-0 cursor-pointer rounded-md px-1.5 transition-colors hover:bg-foreground/[0.06] focus-visible:ring-2 focus-visible:ring-warning-border focus-visible:outline-none"
          onClick={() => setOpen((value) => !value)}
        >
          {open ? "收起明细" : "查看明细"}
        </button>
      </div>
      {open && (
        <ul className="mt-2 min-w-0 space-y-1 border-t border-warning-border pt-2">
          {rows.map((row) => (
            <li key={row.id} className="flex min-w-0 items-start gap-2" title={row.detail}>
              <span className="min-w-0 max-w-[45%] truncate font-medium">{row.name}</span>
              <span className="min-w-0 flex-1 truncate">{row.message}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/**
 * 账号页的积分失败聚合提示（Q17）：读 store，挑出仍是失败态的行交给
 * {@link CreditFailureBanner}。单账号失败时不渲染——那属于个别情况，
 * 卡片上的提示已经足够，横幅会变成噪音。
 */
export function CreditFailureNotice() {
  const accounts = useAccountsStore((state) => state.accounts);
  const failures = useAccountsStore((state) => state.creditFailureMap);
  return <CreditFailureBanner rows={creditFailureRows(accounts, failures)} />;
}

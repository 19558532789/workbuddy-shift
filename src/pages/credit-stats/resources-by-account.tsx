import { useCreditBarTones } from "@/lib/credit-bar-palette";

import type {
  CreditExpiry,
  CreditResource,
  CreditStatsAccount,
} from "@/lib/types";

import { accountLabel } from "./data";
import { ResourceBreakdown, ResourceTable } from "./resource-breakdown";
import { sortResourcesByExpiry } from "./detail-filters";

/** 一行跨账号资源包：账号名与资源包绑在一起，混排后仍能看出归属。 */
interface CrossAccountRow {
  accountName: string;
  resource: CreditResource;
}

/**
 * 把各账号的资源包摊平成一张表。
 *
 * **必须整体排序而不是按账号分段**：混排的意义就是让所有包排成一条到期时间线，
 * 用户才能一眼看到「最快到期的是哪个账号的哪个包」。分段会让每段各自排序，
 * 最快到期的那个包被埋在某一段里，等于白排。
 *
 * 已用完的资源包（`remaining <= 0`）与其他账号口径一致：不展示。
 */
export function flattenAccountResources(
  accounts: CreditStatsAccount[],
  creditMap: Record<string, CreditExpiry>,
): CrossAccountRow[] {
  const rows: CrossAccountRow[] = [];
  for (const account of accounts) {
    const credit = creditMap[account.accountId];
    for (const resource of credit?.resources ?? []) {
      if (resource.remaining > 0) {
        rows.push({ accountName: accountLabel(account), resource });
      }
    }
  }
  // 按**对象引用**建索引再排序：同一个包可能在不同账号下是不同对象，
  // 但对象引用唯一，用它回填账号名才不会串号（按 id 回填会串）。
  const owner = new Map<CreditResource, string>();
  for (const row of rows) owner.set(row.resource, row.accountName);
  return sortResourcesByExpiry(rows.map((row) => row.resource)).map((resource) => ({
    resource,
    accountName: owner.get(resource) ?? "",
  }));
}

/** 各账号里最新的一次采集时间：混排表的「最近采集」取最大值，而不是某一个账号的。 */
export function latestUpdatedAt(
  accounts: CreditStatsAccount[],
  creditMap: Record<string, CreditExpiry>,
): number | undefined {
  let latest: number | undefined;
  for (const account of accounts) {
    const ts = creditMap[account.accountId]?.updatedAt;
    if (typeof ts === "number" && (latest === undefined || ts > latest)) latest = ts;
  }
  return latest;
}

export function ResourcesByAccount({
  accounts,
  creditMap,
  creditLoadingMap,
}: {
  accounts: CreditStatsAccount[];
  creditMap: Record<string, CreditExpiry>;
  creditLoadingMap: Record<string, boolean>;
}) {
  const tones = useCreditBarTones();
  if (accounts.length === 0) {
    return <div className="px-4 py-8 text-center text-sm text-muted-foreground sm:px-5">暂无账号统计。</div>;
  }
  if (accounts.length === 1) {
    const account = accounts[0];
    return <ResourceBreakdown credit={creditMap[account.accountId]} loading={creditLoadingMap[account.accountId]} />;
  }
  // 多账号：所有包按到期时间混排 + 「账号」列，而不是按账号分段。
  const anyLoading = accounts.some((account) => creditLoadingMap[account.accountId]);
  if (anyLoading) {
    return (
      <div className="flex items-center gap-2 px-4 py-8 text-sm text-muted-foreground sm:px-5">
        正在加载资源包…
      </div>
    );
  }
  const rows = flattenAccountResources(accounts, creditMap);
  if (rows.length === 0) {
    return (
      <div className="px-4 py-8 text-center text-sm text-muted-foreground sm:px-5">
        当前没有可用积分，已用完的资源包不展示。
      </div>
    );
  }
  return (
    <ResourceTable
      rows={rows.map((row) => ({ resource: row.resource, accountName: row.accountName }))}
      tones={tones}
      updatedAt={latestUpdatedAt(accounts, creditMap)}
      showAccount
    />
  );
}

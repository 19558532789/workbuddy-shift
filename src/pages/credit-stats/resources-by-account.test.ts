import { describe, expect, it } from "vitest";

import type { CreditExpiry, CreditResource, CreditStatsAccount } from "@/lib/types";

import { flattenAccountResources, latestUpdatedAt } from "./resources-by-account";

const at = (month: number, day: number) => new Date(2026, month - 1, day, 10).getTime();

function resource(code: string, expireAt: number | null, remaining = 100): CreditResource {
  return {
    packageCode: code,
    packageName: code,
    total: 100,
    remaining,
    used: 100 - remaining,
    status: 0,
    startAt: at(11, 1),
    expireAt,
    expired: false,
    expiringSoon: false,
  };
}

/** 只用到 `accountId`，其余字段不参与本次判定。 */
function account(accountId: string, name: string): CreditStatsAccount {
  return { accountId, accountName: name } as unknown as CreditStatsAccount;
}

function credit(resources: CreditResource[], updatedAt?: number): CreditExpiry {
  return { ok: true, resources, updatedAt } as unknown as CreditExpiry;
}

const ACCOUNTS = [account("a", "账号 A"), account("b", "账号 B")];

describe("跨账号资源包混排", () => {
  it("不同账号的包按到期时间整体排序，而不是按账号分段", () => {
    const rows = flattenAccountResources(ACCOUNTS, {
      a: credit([resource("a-late", at(12, 31)), resource("a-early", at(11, 20))]),
      b: credit([resource("b-middle", at(12, 5))]),
    });
    // 分段排会得到 a-early / a-late / b-middle；整体排必须是时间线顺序。
    expect(rows.map((row) => row.resource.packageCode)).toEqual([
      "a-early",
      "b-middle",
      "a-late",
    ]);
  });

  it("每一行都带对账号名", () => {
    const rows = flattenAccountResources(ACCOUNTS, {
      a: credit([resource("a1", at(12, 1))]),
      b: credit([resource("b1", at(11, 15))]),
    });
    expect(rows.map((row) => [row.resource.packageCode, row.accountName])).toEqual([
      ["b1", "账号 B"],
      ["a1", "账号 A"],
    ]);
  });

  it("已用完的包不展示（与单账号口径一致）", () => {
    const rows = flattenAccountResources(ACCOUNTS, {
      a: credit([resource("full", at(12, 1), 0), resource("left", at(12, 2), 5)]),
      b: credit([resource("empty", at(11, 1), 0)]),
    });
    expect(rows.map((row) => row.resource.packageCode)).toEqual(["left"]);
  });

  it("长期包（无到期时间）落末尾", () => {
    const rows = flattenAccountResources(ACCOUNTS, {
      a: credit([resource("forever", null), resource("soon", at(11, 25))]),
      b: credit([]),
    });
    expect(rows.map((row) => row.resource.packageCode)).toEqual(["soon", "forever"]);
  });

  it("某账号没有数据（接口失败/未采集）不影响其它账号", () => {
    const rows = flattenAccountResources(ACCOUNTS, { a: credit([resource("a1", at(12, 1))]) });
    expect(rows).toHaveLength(1);
    expect(rows[0].accountName).toBe("账号 A");
  });

  it("最近的采集时间取各账号最大值", () => {
    expect(
      latestUpdatedAt(ACCOUNTS, { a: credit([], at(11, 30)), b: credit([], at(11, 29)) }),
    ).toBe(at(11, 30));
  });

  it("都没有采集时间时为 undefined（表头显示「最近采集 —」）", () => {
    expect(latestUpdatedAt(ACCOUNTS, { a: credit([]) })).toBeUndefined();
  });
});

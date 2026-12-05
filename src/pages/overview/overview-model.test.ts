import { describe, expect, it } from "vitest";

import type { AccountMeta, CreditExpiry } from "@/lib/types";
import type { CreditFailureState } from "@/stores/accounts";

import {
  accountFocusPath,
  buildOverviewRow,
  buildOverviewRows,
  EXPIRING_SOON_DAYS,
  type OverviewRow,
} from "./overview-model";
import {
  DEFAULT_OVERVIEW_SORT,
  filterOverviewRows,
  isAttentionRow,
  nextOverviewSort,
  OVERVIEW_FILTER_LABELS,
  overviewSummaryText,
  sortOverviewRows,
  summarizeOverview,
} from "./overview-sort";

const DAY = 86_400_000;
const NOW = 1_800_000_000_000;

/** 账号最小形状：只写用例关心的字段，其余按后端「字段缺失」处理。 */
function account(id: string, overrides: Partial<AccountMeta> = {}): AccountMeta {
  return {
    id,
    uid: `uid-${id}`,
    email: `${id}@example.com`,
    nickname: id,
    enterpriseName: null,
    expiresAt: null,
    refreshExpiresAt: null,
    refreshedAt: null,
    createdAt: null,
    needsRelogin: false,
    needsReloginReason: null,
    ...overrides,
  } as AccountMeta;
}

function credit(overrides: Partial<CreditExpiry> = {}): CreditExpiry {
  return {
    ok: true,
    totalRemaining: 1200,
    totalCapacity: 2000,
    resources: [],
    ...overrides,
  } as CreditExpiry;
}

function failure(overrides: Partial<CreditFailureState> = {}): CreditFailureState {
  return {
    kind: "network",
    message: "网络连接失败，正在自动重试",
    detail: "error sending request for url (https://example.invalid)",
    at: NOW - 60_000,
    attempts: 2,
    nextRetryAt: NOW + 120_000,
    ...overrides,
  };
}

function row(overrides: Partial<OverviewRow> = {}): OverviewRow {
  return {
    ...buildOverviewRow(account("base"), credit(), undefined, NOW),
    ...overrides,
  };
}

describe("到期分级文案", () => {
  it("≥7 天给「还剩 N 天」", () => {
    const built = buildOverviewRow(account("a", { expiresAt: NOW + 25 * DAY }), credit(), undefined, NOW);
    expect(built.expiryText).toBe("还剩 25 天");
    expect(built.expiringWithin7Days).toBe(false);
    expect(built.expired).toBe(false);
    expect(built.expiryTone).toBe("neutral");
  });

  it("2 天给「还剩 2 天」并进「7 天内到期」", () => {
    const built = buildOverviewRow(account("b", { expiresAt: NOW + 2 * DAY }), credit(), undefined, NOW);
    expect(built.expiryText).toBe("还剩 2 天");
    expect(built.expiringWithin7Days).toBe(true);
    // 阈值来自 keepalive_days（缺省 7 天）：剩余 2 天 < min(3, 7) → danger。
    expect(built.expiryTone).toBe("danger");
  });

  it("已过期给「已过期 2 天」，且不算「7 天内到期」", () => {
    const built = buildOverviewRow(account("c", { expiresAt: NOW - 2 * DAY }), credit(), undefined, NOW);
    expect(built.expiryText).toBe("已过期 2 天");
    expect(built.expired).toBe(true);
    expect(built.expiringWithin7Days).toBe(false);
    expect(built.expiryTone).toBe("danger");
  });

  it("7 天整的边界算临期（<= 7 天）", () => {
    const built = buildOverviewRow(
      account("d", { expiresAt: NOW + EXPIRING_SOON_DAYS * DAY }),
      credit(),
      undefined,
      NOW,
    );
    expect(built.expiringWithin7Days).toBe(true);
  });

  it("刷新凭据到期同样走「还剩 N 天」", () => {
    const built = buildOverviewRow(
      account("e", { refreshExpiresAt: NOW + 27 * DAY }),
      credit(),
      undefined,
      NOW,
    );
    expect(built.refreshExpiryText).toBe("还剩 27 天");
  });

  it("本工具上次刷新给相对时间", () => {
    const built = buildOverviewRow(
      account("f", { refreshedAt: NOW - (2 * DAY + 14 * 3_600_000) }),
      credit(),
      undefined,
      NOW,
    );
    expect(built.refreshedText).toBe("2 天 14 小时前");
  });
});

describe("缺失字段显示「—」", () => {
  it("到期 / 刷新 / 刷新凭据 / 创建时间 / 切号 全部缺失", () => {
    const built = buildOverviewRow(account("g"), undefined, undefined, NOW);
    expect(built.expiryText).toBe("—");
    expect(built.refreshExpiryText).toBe("—");
    expect(built.refreshedText).toBe("—");
    expect(built.createdText).toBe("—");
    expect(built.lastUsedText).toBe("—");
    expect(built.lastUsedClientText).toBeNull();
    expect(built.expiryAt).toBeNull();
    expect(built.failureRetryText).toBe("—");
  });

  it("积分未加载 / 签到未查 / 旅行未查 / 保活配置未读到 / 官方账号未判定 都是「—」", () => {
    const built = buildOverviewRow(account("h"), undefined, undefined, NOW);
    expect(built.creditTotalText).toBe("—");
    expect(built.creditPackageText).toBe("—");
    expect(built.creditUpdatedText).toBe("—");
    expect(built.creditStatusText).toBe("—");
    expect(built.checkinText).toBe("—");
    expect(built.checkedIn).toBeNull();
    expect(built.travelText).toBe("—");
    expect(built.keepaliveExcludedText).toBe("—");
    expect(built.keepaliveExcluded).toBeNull();
    expect(built.officialCurrentText).toBe("—");
    expect(built.credentialText).toBe("—");
  });

  it("保活配置已读到但账号不在名单里 → 「参与」", () => {
    const built = buildOverviewRow(account("i"), undefined, undefined, NOW, {
      keepaliveExcludedIds: new Set<string>(),
    });
    expect(built.keepaliveExcluded).toBe(false);
    expect(built.keepaliveExcludedText).toBe("参与");
  });

  it("保活排除名单命中 → 「已排除」", () => {
    const built = buildOverviewRow(account("j"), undefined, undefined, NOW, {
      keepaliveExcludedIds: new Set(["j"]),
    });
    expect(built.keepaliveExcluded).toBe(true);
    expect(built.keepaliveExcludedText).toBe("已排除");
  });
});

describe("排序方向", () => {
  const rows: OverviewRow[] = [
    row({ id: "b", name: "乙", expiryAt: NOW + 20 * DAY, lastUsedAt: NOW - 5 * DAY, creditRemainingValue: 100 }),
    row({ id: "a", name: "甲", expiryAt: NOW + 2 * DAY, lastUsedAt: NOW - DAY, creditRemainingValue: 900 }),
    row({ id: "c", name: "丙", expiryAt: null, lastUsedAt: null, creditRemainingValue: null }),
  ];

  it("到期剩余升序：越近越靠前，缺失恒排最后", () => {
    const sorted = sortOverviewRows(rows, { key: "expiry", dir: "asc" });
    expect(sorted.map((item) => item.id)).toEqual(["a", "b", "c"]);
  });

  it("到期剩余降序：缺失仍然排最后（不随方向翻转）", () => {
    const sorted = sortOverviewRows(rows, { key: "expiry", dir: "desc" });
    expect(sorted.map((item) => item.id)).toEqual(["b", "a", "c"]);
  });

  it("上次切号默认降序：最近的在最前", () => {
    const sorted = sortOverviewRows(rows, { key: "lastUsed", dir: "desc" });
    expect(sorted.map((item) => item.id)).toEqual(["a", "b", "c"]);
  });

  it("积分降序：多的在前，无数据的在后", () => {
    const sorted = sortOverviewRows(rows, { key: "credits", dir: "desc" });
    expect(sorted.map((item) => item.id)).toEqual(["a", "b", "c"]);
  });

  it("账号名按中文排序（升序 / 降序）", () => {
    // 拼音序：丙(bing) < 甲(jia) < 乙(yi)。
    expect(sortOverviewRows(rows, { key: "name", dir: "asc" }).map((item) => item.name)).toEqual([
      "丙",
      "甲",
      "乙",
    ]);
    expect(sortOverviewRows(rows, { key: "name", dir: "desc" }).map((item) => item.name)).toEqual([
      "乙",
      "甲",
      "丙",
    ]);
  });

  it("排序不改原数组", () => {
    const before = rows.map((item) => item.id);
    sortOverviewRows(rows, { key: "credits", dir: "asc" });
    expect(rows.map((item) => item.id)).toEqual(before);
  });

  it("点列头：非当前列切过去用默认方向，当前列翻转", () => {
    expect(nextOverviewSort(DEFAULT_OVERVIEW_SORT, "lastUsed")).toEqual({ key: "lastUsed", dir: "desc" });
    expect(nextOverviewSort({ key: "lastUsed", dir: "desc" }, "lastUsed")).toEqual({
      key: "lastUsed",
      dir: "asc",
    });
    expect(nextOverviewSort(DEFAULT_OVERVIEW_SORT, "expiry")).toEqual({ key: "expiry", dir: "desc" });
  });
});

describe("「需关注」判定与筛选", () => {
  const healthy = row({ id: "healthy" });
  const relogin = row({ id: "relogin", needsRelogin: true, reloginText: "需重登" });
  const expiring = row({ id: "expiring", expiringWithin7Days: true });
  const expired = row({ id: "expired", expired: true });
  const creditFailed = row({ id: "credit", creditFailed: true });

  it("需重登 / 临期 / 已过期 / 积分失败 都算需关注", () => {
    expect(isAttentionRow(healthy)).toBe(false);
    expect(isAttentionRow(relogin)).toBe(true);
    expect(isAttentionRow(expiring)).toBe(true);
    expect(isAttentionRow(expired)).toBe(true);
    expect(isAttentionRow(creditFailed)).toBe(true);
  });

  it("筛选：需关注只留四项，healthy 被滤掉", () => {
    const kept = filterOverviewRows([healthy, relogin, expiring, expired, creditFailed], "attention");
    expect(kept.map((item) => item.id)).toEqual(["relogin", "expiring", "expired", "credit"]);
  });

  it("筛选：国内版 / 国际版按账号档位切", () => {
    const cn = row({ id: "cn", variant: "cn" });
    const ai = row({ id: "ai", variant: "ai" });
    expect(filterOverviewRows([cn, ai], "cn").map((item) => item.id)).toEqual(["cn"]);
    expect(filterOverviewRows([cn, ai], "ai").map((item) => item.id)).toEqual(["ai"]);
    expect(filterOverviewRows([cn, ai], "all")).toHaveLength(2);
  });

  it("筛选标签与顺序固定", () => {
    expect(OVERVIEW_FILTER_LABELS.attention).toBe("需关注");
    expect(OVERVIEW_FILTER_LABELS.cn).toBe("国内版");
  });
});

describe("积分失败文案复用", () => {
  it("store 已归好档的记录直接上屏，不再二次分级", () => {
    const built = buildOverviewRow(account("k"), credit(), failure(), NOW);
    expect(built.creditStatusText).toBe("网络连接失败，正在自动重试");
    expect(built.creditFailed).toBe(true);
    expect(built.creditDanger).toBe(false);
    // 原始英文串只进 title，不上屏。
    expect(built.creditStatusTitle).toContain("error sending request");
    expect(built.failureAttempts).toBe(2);
    expect(built.failureRetryText).toMatch(/^下次 /);
  });

  it("凭据类失败标记 danger 且「不再自动重试」", () => {
    const built = buildOverviewRow(
      account("l"),
      credit(),
      failure({ kind: "unauthorized", message: "登录状态异常，需要重新登录", nextRetryAt: 0 }),
      NOW,
    );
    expect(built.creditStatusText).toBe("登录状态异常，需要重新登录");
    expect(built.creditDanger).toBe(true);
    expect(built.failureRetryText).toBe("不再自动重试");
  });

  it("只有原始错误串的旧形状走 classifyCreditFailure 分级", () => {
    const built = buildOverviewRow(
      account("m"),
      credit({ ok: false, error: "请求失败 (503)" }),
      undefined,
      NOW,
    );
    expect(built.creditStatusText).toBe("服务暂时不可用，稍后重试");
    expect(built.creditFailed).toBe(true);
  });

  it("积分成功时状态是「正常」且不算异常", () => {
    const built = buildOverviewRow(account("n"), credit(), undefined, NOW);
    expect(built.creditStatusText).toBe("正常");
    expect(built.creditFailed).toBe(false);
    expect(built.creditTotalText).toBe("1,200");
  });

  it("首次查询在途时说「查询中…」而不是「—」", () => {
    const built = buildOverviewRow(account("n2"), undefined, undefined, NOW, {
      creditLoadingMap: { n2: true },
    });
    expect(built.creditStatusText).toBe("查询中…");
    expect(built.creditFailed).toBe(false);
  });

  it("企业不限量显示「不限量」，包数量按剩余量统计", () => {
    const built = buildOverviewRow(
      account("o"),
      credit({
        unlimited: true,
        totalRemaining: null,
        resources: [
          { packageCode: "a", packageName: "A", total: 10, remaining: 5, used: 5, status: 1, expireAt: null, expired: false, expiringSoon: false },
          { packageCode: "b", packageName: "B", total: 10, remaining: 0, used: 10, status: 1, expireAt: null, expired: false, expiringSoon: false },
        ],
      }),
      undefined,
      NOW,
    );
    expect(built.creditTotalText).toBe("不限量");
    expect(built.creditPackageText).toBe("1");
  });
});

describe("汇总计数", () => {
  const rows: OverviewRow[] = [
    row({ id: "1" }),
    row({ id: "2", needsRelogin: true, reloginText: "已确认吊销" }),
    row({ id: "3", expiringWithin7Days: true }),
    row({ id: "4", expired: true }),
    row({ id: "5", creditFailed: true }),
  ];

  it("四项计数口径固定", () => {
    expect(summarizeOverview(rows)).toEqual({ total: 5, needsRelogin: 1, expiring7Days: 1, creditFailed: 1 });
  });

  it("已过期不计入「7 天内到期」", () => {
    expect(summarizeOverview([row({ id: "x", expired: true })]).expiring7Days).toBe(0);
  });

  it("汇总文案与需求逐字一致", () => {
    expect(overviewSummaryText({ total: 5, needsRelogin: 1, expiring7Days: 2, creditFailed: 3 })).toBe(
      "共 5 个账号 · 需重登 1 · 7 天内到期 2 · 积分异常 3",
    );
  });

  it("空库给全 0", () => {
    expect(overviewSummaryText(summarizeOverview([]))).toBe("共 0 个账号 · 需重登 0 · 7 天内到期 0 · 积分异常 0");
  });
});

describe("身份与使用时间线", () => {
  it("档位缺省按国内版，凭据类型逐档给中文", () => {
    expect(buildOverviewRow(account("p"), undefined, undefined, NOW).variantText).toBe("国内版");
    expect(
      buildOverviewRow(account("q", { variant: "ai" }), undefined, undefined, NOW).variantText,
    ).toBe("国际版");
    expect(
      buildOverviewRow(account("r", { credentialKind: "plain" }), undefined, undefined, NOW).credentialText,
    ).toBe("明文");
    expect(
      buildOverviewRow(account("s", { credentialKind: "envelope" }), undefined, undefined, NOW)
        .credentialText,
    ).toBe("客户端加密信封");
    expect(
      buildOverviewRow(account("t", { credentialKind: "missing" }), undefined, undefined, NOW)
        .credentialText,
    ).toBe("无凭据");
  });

  it("官方当前账号只在同档位时判定，跨档位显示「—」", () => {
    const cnAccount = account("u", { variant: "cn" });
    const aiAccount = account("v", { variant: "ai" });
    const context = { officialCurrent: { variant: "cn" as const, uid: "uid-u", email: null } };
    expect(buildOverviewRow(cnAccount, undefined, undefined, NOW, context).officialCurrentText).toBe("是");
    expect(buildOverviewRow(aiAccount, undefined, undefined, NOW, context).officialCurrentText).toBe("—");
    expect(
      buildOverviewRow(account("w"), undefined, undefined, NOW, { officialCurrent: null }).officialCurrentText,
    ).toBe("—");
  });

  it("需重登带原因摘要，已确认吊销单独成词", () => {
    const built = buildOverviewRow(
      account("x", { needsRelogin: true, needsReloginReason: "服务端返回 12153：登录已失效" }),
      undefined,
      undefined,
      NOW,
    );
    expect(built.reloginText).toBe("需重登");
    expect(built.reloginReason).toBe("服务端返回 12153：登录已失效");
    expect(
      buildOverviewRow(
        account("y", { needsRelogin: true, needsReloginConfirmed: true }),
        undefined,
        undefined,
        NOW,
      ).reloginText,
    ).toBe("已确认吊销");
  });

  it("签到 / 旅行 / 每日活跃", () => {
    const built = buildOverviewRow(account("z", { variant: "cn" }), undefined, undefined, NOW, {
      checkinMap: { z: true },
      travelMap: { z: { label: "traveling", rewardCredit: 5, locationName: "西湖", arriveAt: NOW + 3_600_000 } },
    });
    expect(built.checkinText).toBe("今日已签到");
    expect(built.checkedIn).toBe(true);
    expect(built.travelText).toBe("旅行中");
    expect(built.travelTitle).toContain("西湖");
    // 国内版账号不适用每日活跃（国际版才有这条路）。
    expect(built.dailyActivityText).toBe("不适用（国内版）");
    expect(built.dailyActivityRunnable).toBeNull();
  });

  it("国际版账号凭据可用时每日活跃「可跑」", () => {
    const built = buildOverviewRow(
      account("aa", { variant: "ai", credentialKind: "plain", expiresAt: NOW + 30 * DAY }),
      undefined,
      undefined,
      NOW,
    );
    expect(built.dailyActivityText).toBe("可跑");
    expect(built.dailyActivityRunnable).toBe(true);
  });

  it("上次切号带来源客户端", () => {
    const built = buildOverviewRow(
      account("ab", { lastUsedAt: NOW - 3 * 3_600_000, lastUsedClient: "vscode" }),
      undefined,
      undefined,
      NOW,
    );
    expect(built.lastUsedText).toBe("3 小时前");
    expect(built.lastUsedClientText).toBe("VS Code 插件");
  });
});

describe("buildOverviewRows 与跳转地址", () => {
  it("按账号库顺序逐行构造，并按 id 取积分 / 失败记录", () => {
    const accounts = [account("a1"), account("a2")];
    const rows = buildOverviewRows(
      accounts,
      {
        creditMap: { a1: credit({ totalRemaining: 7 }) },
        creditFailureMap: { a2: failure({ attempts: 3 }) },
      },
      NOW,
    );
    expect(rows.map((item) => item.id)).toEqual(["a1", "a2"]);
    expect(rows[0].creditTotalText).toBe("7");
    expect(rows[1].failureAttempts).toBe(3);
  });

  it("跳转地址带 focus 参数并做 URL 编码", () => {
    expect(accountFocusPath("abc")).toBe("/?focus=abc");
    expect(accountFocusPath("a b&c")).toBe("/?focus=a%20b%26c");
  });
});

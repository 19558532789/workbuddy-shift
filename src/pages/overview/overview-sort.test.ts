import { describe, expect, it } from "vitest";

import type { AccountMeta, CreditExpiry } from "@/lib/types";

import { buildOverviewRow, type OverviewRow } from "./overview-model";
import {
  DEFAULT_OVERVIEW_SORT,
  filterOverviewRows,
  groupOverviewRows,
  isAttentionRow,
  OVERVIEW_FILTER_LABELS,
  OVERVIEW_FILTERS,
  OVERVIEW_SORT_KEYS,
  OVERVIEW_SORT_LABELS,
  overviewPills,
  sortOverviewRows,
  summarizeOverview,
} from "./overview-sort";
import { OverviewSortPreference } from "./overview-prefs";
import { describeFrequency, describeRoundLine, formatAgeText, intervalTierLabel } from "./overview-round-bar";

const DAY = 86_400_000;
const NOW = 1_800_000_000_000;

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
    credentialKind: "plain",
    ...overrides,
  } as AccountMeta;
}

function credit(totalRemaining: number | null): CreditExpiry {
  return { ok: true, totalRemaining, totalCapacity: 2000, resources: [] } as CreditExpiry;
}

/** 直接构造一行（只写排序关心的字段，其余用真实构造器的缺省值）。 */
function row(id: string, overrides: Partial<OverviewRow> = {}, base: Partial<AccountMeta> = {}): OverviewRow {
  return { ...buildOverviewRow(account(id, base), credit(100), undefined, NOW), ...overrides };
}

describe("排序：6 种口径", () => {
  const rows: OverviewRow[] = [
    row("b", { name: "乙", expiryAt: NOW + 20 * DAY, lastActivityAt: NOW - 5 * DAY, creditValue: 100, createdAt: NOW - 9 * DAY }, { expiresAt: NOW + 20 * DAY }),
    row("a", { name: "甲", expiryAt: NOW + 2 * DAY, lastActivityAt: NOW - DAY, creditValue: 900, createdAt: NOW - DAY }, { expiresAt: NOW + 2 * DAY }),
    row("c", { name: "丙", expiryAt: null, lastActivityAt: null, creditValue: null, createdAt: null }),
  ];

  it("菜单顺序与文案固定（6 种）", () => {
    expect(OVERVIEW_SORT_KEYS).toEqual(["needsAction", "expiry", "recentActivity", "name", "credits", "recent"]);
    expect(OVERVIEW_SORT_LABELS.needsAction).toBe("需处理优先");
    expect(OVERVIEW_SORT_LABELS.expiry).toBe("到期最近");
    expect(OVERVIEW_SORT_LABELS.recentActivity).toBe("最近活动");
    expect(OVERVIEW_SORT_LABELS.credits).toBe("积分最高");
    expect(OVERVIEW_SORT_LABELS.recent).toBe("最近添加");
    expect(DEFAULT_OVERVIEW_SORT).toBe("needsAction");
  });

  it("到期最近：越近越前，缺失恒排最后", () => {
    expect(sortOverviewRows(rows, "expiry").map((item) => item.id)).toEqual(["a", "b", "c"]);
  });

  it("最近活动 / 积分最高 / 最近添加：降序且缺失恒排最后", () => {
    expect(sortOverviewRows(rows, "recentActivity").map((item) => item.id)).toEqual(["a", "b", "c"]);
    expect(sortOverviewRows(rows, "credits").map((item) => item.id)).toEqual(["a", "b", "c"]);
    expect(sortOverviewRows(rows, "recent").map((item) => item.id)).toEqual(["a", "b", "c"]);
  });

  it("账号名：中文拼音升序", () => {
    // 拼音序：丙(bing) < 甲(jia) < 乙(yi)。
    expect(sortOverviewRows(rows, "name").map((item) => item.name)).toEqual(["丙", "甲", "乙"]);
  });

  it("需处理优先：严重度降序，同级按到期升序，缺失排同级最后", () => {
    const healthy = row("h1", { severity: "normal", severityRank: 0, needsAction: false, expiryAt: NOW + 30 * DAY });
    const expiring = row("e1", { severity: "expiring", severityRank: 4, needsAction: true, expiryAt: NOW + 2 * DAY });
    const revoked = row("r1", { severity: "revoked", severityRank: 8, needsAction: true, expiryAt: null });
    const expired = row("x1", { severity: "expired", severityRank: 5, needsAction: true, expiryAt: NOW - DAY });
    const sorted = sortOverviewRows([healthy, expiring, revoked, expired], "needsAction");
    expect(sorted.map((item) => item.id)).toEqual(["r1", "x1", "e1", "h1"]);
  });

  it("排序不改原数组", () => {
    const before = rows.map((item) => item.id);
    sortOverviewRows(rows, "credits");
    expect(rows.map((item) => item.id)).toEqual(before);
  });
});

describe("筛选：4 个按钮", () => {
  const healthy = row("healthy", { severity: "normal", needsAction: false });
  const relogin = row("relogin", { severity: "relogin", needsAction: true });
  const creditIssue = row("credit", { severity: "credit", needsAction: true, creditFailed: true });
  const cn = row("cn", { variant: "cn", severity: "normal", needsAction: false });
  const ai = row("ai", { variant: "ai", severity: "normal", needsAction: false });

  it("标签与顺序固定（全部 / 只看要处理的 / 国内版 / 国际版）", () => {
    expect(OVERVIEW_FILTERS).toEqual(["all", "attention", "cn", "ai"]);
    expect(OVERVIEW_FILTER_LABELS.all).toBe("全部");
    expect(OVERVIEW_FILTER_LABELS.attention).toBe("只看要处理的");
    expect(OVERVIEW_FILTER_LABELS.cn).toBe("国内版");
    expect(OVERVIEW_FILTER_LABELS.ai).toBe("国际版");
  });

  it("「只看要处理的」保留所有非正常态（含积分异常）", () => {
    expect(isAttentionRow(healthy)).toBe(false);
    expect(filterOverviewRows([healthy, relogin, creditIssue], "attention").map((item) => item.id)).toEqual([
      "relogin",
      "credit",
    ]);
  });

  it("国内版 / 国际版按档位切；全部返回副本", () => {
    expect(filterOverviewRows([cn, ai], "cn").map((item) => item.id)).toEqual(["cn"]);
    expect(filterOverviewRows([cn, ai], "ai").map((item) => item.id)).toEqual(["ai"]);
    const all = filterOverviewRows([cn, ai], "all");
    expect(all).toHaveLength(2);
    expect(all).not.toBe([cn, ai]);
  });
});

describe("分组：需要处理 / 状态正常", () => {
  it("按 needsAction 拆两组，组内保持入参顺序", () => {
    const rows = [
      row("a", { severity: "revoked", needsAction: true }),
      row("b", { severity: "normal", needsAction: false }),
      row("c", { severity: "credit", needsAction: true }),
    ];
    const groups = groupOverviewRows(rows);
    expect(groups.attention.map((item) => item.id)).toEqual(["a", "c"]);
    expect(groups.normal.map((item) => item.id)).toEqual(["b"]);
  });
});

describe("汇总 pill：恒按全库", () => {
  const rows: OverviewRow[] = [
    row("1", { severity: "normal", needsAction: false }),
    row("2", { severity: "revoked", needsAction: true }),
    row("3", { severity: "expiring", needsAction: true, expiringWithin7Days: true }),
    row("4", { severity: "expired", needsAction: true }),
    row("5", { severity: "credit", needsAction: true, creditFailed: true }),
  ];

  it("四项计数口径固定", () => {
    expect(summarizeOverview(rows)).toEqual({
      total: 5,
      needsRelogin: 1,
      expiring7Days: 1,
      creditAbnormal: 1,
      needsAction: 4,
    });
  });

  it("已过期不计入「7 天内到期」", () => {
    expect(summarizeOverview([row("x", { severity: "expired", needsAction: true, expired: true })]).expiring7Days).toBe(0);
  });

  it("pill 顺序：需重登 → 7 天内 → 积分异常 → 共 N", () => {
    expect(overviewPills(summarizeOverview(rows)).map((pill) => pill.key)).toEqual([
      "relogin",
      "expiring",
      "credit",
      "total",
    ]);
  });

  it("全部正常时补一个正反馈 pill（N 个账号都正常）", () => {
    const pills = overviewPills(summarizeOverview([row("ok", { severity: "normal", needsAction: false })]));
    expect(pills.map((pill) => pill.key)).toEqual(["relogin", "expiring", "credit", "total", "healthy"]);
    expect(pills[pills.length - 1].tone).toBe("info");
  });

  it("空库给全 0 且不带正反馈 pill", () => {
    const summary = summarizeOverview([]);
    expect(summary).toEqual({ total: 0, needsRelogin: 0, expiring7Days: 0, creditAbnormal: 0, needsAction: 0 });
    expect(overviewPills(summary).map((pill) => pill.key)).not.toContain("healthy");
  });
});

describe("排序偏好持久化", () => {
  it("键名固定、损坏值回退缺省", () => {
    expect(OverviewSortPreference.key).toBe("workbuddy-shift.overview-sort");
    expect(OverviewSortPreference.fallback).toBe("needsAction");
    expect(OverviewSortPreference.parse("credits")).toBe("credits");
    expect(OverviewSortPreference.parse("nonsense")).toBeNull();
    expect(OverviewSortPreference.serialize("expiry")).toBe("expiry");
  });
});

describe("轮次条文案", () => {
  const state = (overrides: Partial<import("@/lib/types").KeepaliveStateSnapshot> = {}): import("@/lib/types").KeepaliveStateSnapshot => ({
    lastCycle: { startedAt: NOW - 300_000, finishedAt: NOW - 240_000, processed: 3, elapsedMs: 60_000, ageMs: 300_000 },
    retries: 0,
    runningInThisProcess: true,
    scanIntervalMs: 900_000,
    ...overrides,
  });

  const config = (overrides: Partial<import("@/lib/types").CheckinConfig> = {}): import("@/lib/types").CheckinConfig => ({
    enabled: true,
    checkin_start: "",
    checkin_end: "",
    keepalive_days: 7,
    keepalive_max_idle_hours: 12,
    keepalive_shard_days: 7,
    keepalive_only_when_due: false,
    lazy_refresh_hours: 12,
    ...overrides,
  });

  it("在跑：最近一轮 + 检查数 + 本轮续期数", () => {
    const line = describeRoundLine(state(), config(), 6);
    expect(line.headline).toBe("后台保活在跑");
    expect(line.details).toEqual(["最近一轮 5 分钟前", "检查 6 个", "本轮续期 3 个"]);
  });

  it("#24 轮次超过 2× 扫描间隔：红字「后台轮次已 N 小时未运行」", () => {
    const stale = state({
      lastCycle: { startedAt: NOW - 4 * 3_600_000, finishedAt: NOW - 4 * 3_600_000 + 60_000, processed: 0, elapsedMs: 60_000, ageMs: 4 * 3_600_000 },
    });
    const line = describeRoundLine(stale, config(), 6);
    expect(line.headline).toBe("后台轮次已 4 小时未运行");
    expect(line.headlineTone).toBe("danger");
  });

  it("保活关闭 / 暂无轮次 / 配置未读到 三种文案", () => {
    expect(describeRoundLine(state(), config({ keepalive_days: 0 }), 6).headline).toBe("后台保活已关闭");
    expect(describeRoundLine(null, config(), 6).headline).toBe("后台保活：暂无轮次记录");
    expect(describeRoundLine(null, null, 6).headline).toBe("后台保活配置读取中…");
  });

  it("另一进程运行时明确标注，不说「没在保活」", () => {
    const line = describeRoundLine(state({ runningInThisProcess: false }), config(), 2);
    expect(line.details).toContain("由另一进程运行");
  });

  it("频率行：扫描间隔 + 续期间隔（档位）", () => {
    expect(describeFrequency(state(), config())).toEqual({
      scan: "扫描 每 15 分钟",
      interval: "续期间隔 12 小时（标准档）",
    });
    expect(describeFrequency(state(), config({ keepalive_max_idle_hours: 4, keepalive_only_when_due: true })).interval).toBe(
      "续期间隔 4 小时（积极档） · 仅在临期时续期",
    );
    expect(describeFrequency(state(), config({ keepalive_max_idle_hours: 9 })).interval).toBe("续期间隔 9 小时（自定义）");
    expect(intervalTierLabel(72)).toBe("保守档");
  });

  it("ageMs → 相对短语；不足一分钟给「刚刚」", () => {
    expect(formatAgeText(30_000)).toBe("刚刚");
    expect(formatAgeText(5 * 60_000)).toBe("5 分钟前");
    expect(formatAgeText(3 * 3_600_000)).toBe("3 小时前");
    expect(formatAgeText(50 * 3_600_000)).toBe("2 天前");
  });
});

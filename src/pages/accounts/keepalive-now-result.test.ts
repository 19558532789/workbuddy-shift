import { describe, expect, it, vi } from "vitest";

import type { AccountMeta, KeepaliveAccountConclusion, KeepaliveNowSummary } from "@/lib/types";

import {
  EMPTY_KEEPALIVE_NOW_STATE,
  KEEPALIVE_CLICK_COOLDOWN_MS,
  keepaliveCooldownSeconds,
  keepaliveLockBusyText,
  keepaliveNowPanelModel,
  keepaliveRunningForText,
  runKeepaliveNowAttempt,
  type KeepaliveNowState,
} from "./keepalive-now-result";

const accounts = Array.from({ length: 12 }, (_, index) => ({
  id: `account-${index + 1}`,
  nickname: `账号 ${index + 1}`,
  uid: null,
  email: null,
  enterpriseName: null,
  expiresAt: null,
  refreshExpiresAt: null,
  refreshedAt: null,
  createdAt: null,
  needsRelogin: false,
  needsReloginReason: null,
} satisfies AccountMeta));

/** 10 成功 + 1 单账号凭据锁忙 + 1 需重登：覆盖三类徽标与「跳过」计数要扣掉需重登。 */
function mixedSummary(): KeepaliveNowSummary {
  const conclusions: KeepaliveAccountConclusion[] = accounts.slice(0, 10).map(
    (account, index) => ({
      account: index + 1,
      accountId: account.id,
      status: "processed",
      outcome: "refreshed",
    }),
  );
  conclusions.push(
    {
      account: 11,
      accountId: accounts[10].id,
      status: "skipped",
      reason: "lock_busy",
    },
    {
      account: 12,
      accountId: accounts[11].id,
      status: "skipped",
      reason: "revoked",
    },
  );
  return {
    checked: 12,
    successful: 10,
    skippedTotal: 2,
    skipped: { lock_busy: 1, revoked: 1 },
    needsRelogin: 1,
    failed: 0,
    elapsedMs: 200,
    accounts: conclusions,
  };
}

describe("keepaliveNowPanelModel", () => {
  it("逐账号给出一行结论，跳过计数扣掉需重登，账号名按库里的显示名解析", () => {
    const model = keepaliveNowPanelModel(mixedSummary(), [...accounts].reverse());

    expect(model.title).toBe("续期完成");
    expect(model.summary).toBe("成功 10 / 跳过 1 / 需重登 1");
    expect(model.warning).toBe(true);
    expect(model.counts).toEqual({ successful: 10, skipped: 1, needsRelogin: 1, failed: 0 });
    expect(model.rows).toHaveLength(12);
    expect(model.rows[10]).toEqual({
      key: "account-11",
      label: "账号 11",
      detail: "跳过（后台轮次正在处理该账号）",
      badge: "secondary",
      badgeLabel: "跳过",
    });
    expect(model.rows[11]).toEqual({
      key: "account-12",
      label: "账号 12",
      detail: "需重新登录（续期被上游拒绝）",
      badge: "danger",
      badgeLabel: "需重登",
    });
  });

  it("账号名查不到时退回「账号序号 N」，绝不出现空行", () => {
    const summary = mixedSummary();
    // 只给序号、不给 `accountId`：后端在账号已被删掉时也会这么回。
    summary.accounts = [{ account: 3, accountId: null, status: "skipped", reason: "envelope" }];
    summary.skippedTotal = 1;
    summary.needsRelogin = 0;
    summary.successful = 0;

    const model = keepaliveNowPanelModel(summary, []);

    expect(model.rows).toEqual([
      {
        key: "#3",
        label: "账号序号 3",
        detail: "跳过（加密信封无法自动续期）",
        badge: "secondary",
        badgeLabel: "跳过",
      },
    ]);
  });

  it("失败与「未落库」各占一档徽标：失败不计入跳过之外，persist_failed 提示未落库", () => {    const summary: KeepaliveNowSummary = {
      checked: 2,
      successful: 0,
      needsRelogin: 0,
      failed: 1,
      skippedTotal: 2,
      skipped: { persist_failed: 1, temp_failed: 1 },
      elapsedMs: 10,
      accounts: [
        { account: 1, accountId: "a", status: "skipped", reason: "persist_failed" },
        { account: 2, accountId: "b", status: "skipped", reason: "temp_failed" },
      ],
    };

    const model = keepaliveNowPanelModel(summary, []);

    // `skippedTotal` 含 failed：展示的「跳过」要扣掉，否则 2 条跳过 + 1 条失败 = 3 条结论。
    expect(model.counts).toEqual({ successful: 0, skipped: 1, needsRelogin: 0, failed: 1 });
    expect(model.summary).toBe("成功 0 / 跳过 1 / 需重登 0 / 失败 1");
    expect(model.rows.map((row) => row.badgeLabel)).toEqual(["未落库", "稍后重试"]);
    expect(model.rows.map((row) => row.badge)).toEqual(["warning", "warning"]);
  });
});

describe("作用范围标注（Q19）", () => {
  it("只续某个档位时写明是哪个档位，并标记 scoped", () => {
    const cn = keepaliveNowPanelModel({ ...mixedSummary(), variant: "cn" }, accounts);
    expect(cn.scoped).toBe(true);
    expect(cn.scope).toBe("国内版（只续该档位）");

    const ai = keepaliveNowPanelModel({ ...mixedSummary(), variant: "ai" }, accounts);
    expect(ai.scoped).toBe(true);
    expect(ai.scope).toBe("国际版（只续该档位）");
  });

  it("缺省（旧后端不回 variant）按全量展示，绝不能猜成某个档位", () => {
    const legacy = keepaliveNowPanelModel(mixedSummary(), accounts);
    expect(legacy.scoped).toBe(false);
    expect(legacy.scope).toBe("全部档位（账号库全量）");

    const nullable = keepaliveNowPanelModel({ ...mixedSummary(), variant: null }, accounts);
    expect(nullable.scoped).toBe(false);
    expect(nullable.scope).toBe("全部档位（账号库全量）");
  });
});

/** 收集 `publish` 的状态序列，模拟 React 的 `setState`。 */function recorder(initial: KeepaliveNowState) {
  let current = initial;
  const seen: KeepaliveNowState[] = [];
  const publish = (next: KeepaliveNowState) => {
    current = next;
    seen.push(next);
  };
  return {
    publish,
    seen,
    get current() {
      return current;
    },
  };
}

describe("runKeepaliveNowAttempt", () => {
  it("用户没在确认框点「开始」：一个请求都不发，也不发布任何状态", async () => {
    const runner = vi.fn(async () => mixedSummary());
    const rec = recorder(EMPTY_KEEPALIVE_NOW_STATE);

    await runKeepaliveNowAttempt({
      state: EMPTY_KEEPALIVE_NOW_STATE,
      confirmed: false,
      runner,
      publish: rec.publish,
    });

    expect(runner).not.toHaveBeenCalled();
    expect(rec.seen).toEqual([]);
  });

  it("已在进行中：连点不会发第二个请求", async () => {
    const runner = vi.fn(async () => mixedSummary());
    const running: KeepaliveNowState = { ...EMPTY_KEEPALIVE_NOW_STATE, running: true };
    const rec = recorder(running);

    await runKeepaliveNowAttempt({ state: running, confirmed: true, runner, publish: rec.publish });

    expect(runner).not.toHaveBeenCalled();
    expect(rec.seen).toEqual([]);
  });

  it("成功：先置 running，再写入结果并清掉上一轮的错误", async () => {
    const summary = mixedSummary();
    const rec = recorder({ running: false, result: null, error: "上一次的错误" });

    await runKeepaliveNowAttempt({
      state: rec.current,
      confirmed: true,
      runner: async () => summary,
      publish: rec.publish,
    });

    expect(rec.seen).toEqual([
      { running: true, result: null, error: null },
      { running: false, result: summary, error: null },
    ]);
  });

  it("失败：保留上一次的结果，只把原因写进 error —— 网络抖动不该抹掉用户正在核对的面板", async () => {
    const previous = mixedSummary();
    const state: KeepaliveNowState = { running: false, result: previous, error: null };
    const rec = recorder(state);

    await runKeepaliveNowAttempt({
      state,
      confirmed: true,
      runner: async () => {
        throw new Error("无法连接 workbuddy-shift 服务");
      },
      publish: rec.publish,
    });

    expect(rec.seen[0]).toEqual({ running: true, result: previous, error: null });
    expect(rec.seen[1]).toEqual({
      running: false,
      result: previous,
      error: "无法连接 workbuddy-shift 服务",
    });
  });
});

describe("整轮没开始的可读提示（Q7）", () => {
  /** 抢锁失败的一轮：没有任何账号结论（这一轮根本没开始）。 */
  function blockedSummary(extra: Partial<KeepaliveNowSummary>): KeepaliveNowSummary {
    return {
      checked: 0,
      successful: 0,
      skippedTotal: 0,
      skipped: {},
      needsRelogin: 0,
      failed: 0,
      elapsedMs: 0,
      accounts: [],
      ...extra,
    };
  }

  it("lock_busy：写清「后台轮次进行中，已运行 N 分钟」，绝不出现「无法取得保活锁」", () => {
    const model = keepaliveNowPanelModel(
      blockedSummary({
        reason: "lock_busy",
        runningSinceMs: 1_765_000_000_000,
        runningForMs: 4 * 60_000,
      }),
      accounts,
    );

    expect(model.blocked).toBe(true);
    expect(model.title).toBe("续期未开始");
    expect(model.summary).toBe("后台轮次进行中，已运行 4 分钟");
    // 中性色：等一会儿不是故障，用警示色会让人以为账号出事了。
    expect(model.warning).toBe(false);
    // **不逐账号列**跳过行：一个原因不是十几条结论。
    expect(model.rows).toEqual([]);
    expect(model.counts).toEqual({ successful: 0, skipped: 0, needsRelogin: 0, failed: 0 });
    // 清单口径：这个说法不许再出现。
    expect(model.summary).not.toContain("无法取得保活锁");
    expect(model.hint ?? "").not.toContain("无法取得保活锁");
    // 不承诺剩余时间：提示只给方向。
    expect(`${model.summary}${model.hint ?? ""}`).not.toMatch(/还剩|剩余|预计/);
  });

  it("拿不到开始时刻时只说「进行中」，不编一个已运行时长", () => {
    const model = keepaliveNowPanelModel(blockedSummary({ reason: "lock_busy" }), accounts);
    expect(model.summary).toBe("后台轮次进行中，请稍后再点一次");
  });

  it("整轮没开始时仍然交代本轮范围（没开始 ≠ 范围变了）", () => {
    const model = keepaliveNowPanelModel(
      blockedSummary({ reason: "lock_busy", variant: "ai" }),
      accounts,
    );
    expect(model.scoped).toBe(true);
    expect(model.scope).toBe("国际版（只续该档位）");
  });

  it("lock_unavailable 保留分支，但改成可排障的文案", () => {
    const model = keepaliveNowPanelModel(
      blockedSummary({ reason: "lock_unavailable", lockError: "拒绝访问 (os error 5)" }),
      accounts,
    );
    expect(model.blocked).toBe(true);
    expect(model.summary).toContain("保活锁文件不可用");
    expect(model.hint).toContain("拒绝访问 (os error 5)");
    expect(model.rows).toEqual([]);
  });

  it("成功的一轮不会被误判成「没开始」", () => {
    expect(keepaliveNowPanelModel(mixedSummary(), accounts).blocked).toBe(false);
  });
});

describe("已运行时长文案", () => {
  it("分钟向下取整，不足一分钟不虚报成 1 分钟", () => {
    expect(keepaliveRunningForText(0)).toBe("已运行不足 1 分钟");
    expect(keepaliveRunningForText(59_999)).toBe("已运行不足 1 分钟");
    expect(keepaliveRunningForText(60_000)).toBe("已运行 1 分钟");
    expect(keepaliveRunningForText(4 * 60_000 + 59_999)).toBe("已运行 4 分钟");
  });

  it("缺失或非法时长返回 null（调用方退化成「请稍后再点一次」）", () => {
    expect(keepaliveRunningForText(undefined)).toBeNull();
    expect(keepaliveRunningForText(null)).toBeNull();
    expect(keepaliveRunningForText(Number.NaN)).toBeNull();
    expect(keepaliveRunningForText(Number.POSITIVE_INFINITY)).toBeNull();
    expect(keepaliveRunningForText(-1)).toBeNull();
    expect(keepaliveLockBusyText(undefined)).toBe("后台轮次进行中，请稍后再点一次");
    expect(keepaliveLockBusyText(2 * 60_000)).toBe("后台轮次进行中，已运行 2 分钟");
  });
});

describe("按钮静默期（Q7）", () => {
  it("按秒向上取整，到期为 0", () => {
    expect(keepaliveCooldownSeconds(30_000, 0)).toBe(0); // 时钟还没就绪
    expect(keepaliveCooldownSeconds(30_000, 1_000)).toBe(29);
    expect(keepaliveCooldownSeconds(30_000, 29_999)).toBe(1);
    expect(keepaliveCooldownSeconds(30_000, 30_000)).toBe(0);
    expect(keepaliveCooldownSeconds(30_000, 60_000)).toBe(0);
  });

  it("静默期就是 30 秒（点一次置灰 30 秒，清单口径）", () => {
    expect(KEEPALIVE_CLICK_COOLDOWN_MS).toBe(30_000);
    expect(keepaliveCooldownSeconds(KEEPALIVE_CLICK_COOLDOWN_MS, 1)).toBe(30);
  });
});

describe("保活独立排除名单（Q5 尾巴）", () => {
  it("excluded 要说清是「名单」造成的，否则用户以为账号再也不会被保活", () => {
    const model = keepaliveNowPanelModel(
      {
        checked: 1,
        successful: 0,
        skippedTotal: 1,
        skipped: { excluded: 1 },
        needsRelogin: 0,
        failed: 0,
        elapsedMs: 5,
        accounts: [{ account: 1, accountId: "account-1", status: "skipped", reason: "excluded" }],
      },
      accounts,
    );

    expect(model.rows[0].detail).toBe("跳过（已在保活名单里被排除）");
    expect(model.rows[0].badge).toBe("secondary");
    expect(model.summary).toBe("成功 0 / 跳过 1 / 需重登 0");
  });
});

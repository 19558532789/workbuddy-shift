/**
 * 账号总览页（Q29，路由 `/overview`）。
 *
 * # 定位
 *
 * 左侧导航里的独立页面：**一张表覆盖全部账号**（不按档位过滤），四组只读指标
 * （续期与风险 / 限额与积分 / 使用时间线 / 身份与占用），可排序、可筛选。
 *
 * # 只读 + 跳转
 *
 * 本页**没有任何写操作**：不切号、不续期、不签到、不改备注。点一行只做一件事——
 * 跳到 `/`（账号管理）并带上 `?focus=<accountId>`，由账号页滚动到对应卡片。
 * 所有动作都留在账号页，避免在这里出现第二套写入口。
 *
 * # 数据来源
 *
 * - 账号库 / 积分 / 积分失败：`useAccountsStore`（与账号页同一份 store，不重复拉取）；
 * - 今日签到 / 今日旅行：`signals/fetch-maps` 的两个只读查询，**只查国内版账号**
 *   （国际版没有签到接口、没有成长中心）；
 * - 保活排除名单与 `keepalive_days`：`getAutoCheckinConfig`（只读配置）；
 * - 官方客户端当前登录账号：store 里的 `AppStatus.current`（按档位各一份，档位不匹配
 *   时显示「—」，不新增后端接口）。
 *
 * 派生值一律走 `overview-model.ts` 的纯函数；本文件只负责取数与摆放。
 */

import { useEffect, useMemo, useState } from "react";
import { Link, useNavigate } from "react-router-dom";

import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { useVisibleInterval } from "@/hooks/use-visible-interval";
import * as api from "@/lib/api";
import type { TravelStatus } from "@/lib/types";
import { accountVariant } from "@/lib/variant";
import { fetchTodayCheckinMap, fetchTravelMap } from "@/pages/accounts/signals/fetch-maps";
import { useAccountsStore } from "@/stores/accounts";

import { accountFocusPath, buildOverviewRows } from "./overview-model";
import {
  DEFAULT_OVERVIEW_SORT,
  filterOverviewRows,
  nextOverviewSort,
  OVERVIEW_FILTER_LABELS,
  OVERVIEW_FILTERS,
  overviewSummaryText,
  sortOverviewRows,
  summarizeOverview,
  type OverviewFilter,
  type OverviewSort,
  type OverviewSortKey,
} from "./overview-sort";
import { OverviewTable } from "./overview-table";

/** 相对时间（还剩几天 / 多久之前）每分钟推进一次：本页可能一直开着。 */
const CLOCK_TICK_MS = 60_000;

/** 保活配置的只读快照（`null` = 还没读到，相关列显示「—」）。 */
interface KeepaliveSnapshot {
  excluded: ReadonlySet<string>;
  days: number | null;
}

export default function OverviewPage() {
  const accounts = useAccountsStore((state) => state.accounts);
  const status = useAccountsStore((state) => state.status);
  const variant = useAccountsStore((state) => state.variant);
  const loading = useAccountsStore((state) => state.loading);
  const error = useAccountsStore((state) => state.error);
  const fetchAll = useAccountsStore((state) => state.fetchAll);
  const creditMap = useAccountsStore((state) => state.creditMap);
  const creditUpdatedAtMap = useAccountsStore((state) => state.creditUpdatedAtMap);
  const creditLoadingMap = useAccountsStore((state) => state.creditLoadingMap);
  const creditFailureMap = useAccountsStore((state) => state.creditFailureMap);
  const ensureCredits = useAccountsStore((state) => state.ensureCredits);

  /** 注入给纯函数的「现在」：所有相对时间都用它算，组件内不散落 `Date.now()`。 */
  const [now, setNow] = useState(() => Date.now());
  useVisibleInterval(() => setNow(Date.now()), CLOCK_TICK_MS);

  const [filter, setFilter] = useState<OverviewFilter>("all");
  const [sort, setSort] = useState<OverviewSort>(DEFAULT_OVERVIEW_SORT);
  const navigate = useNavigate();
  const [checkinMap, setCheckinMap] = useState<Record<string, boolean>>({});
  const [travelMap, setTravelMap] = useState<Record<string, TravelStatus>>({});
  const [keepalive, setKeepalive] = useState<KeepaliveSnapshot | null>(null);

  useEffect(() => {
    void fetchAll();
  }, [fetchAll]);

  const accountIds = useMemo(() => accounts.map((account) => account.id), [accounts]);
  // 与账号页同一条链路：只补「还没有积分数据」的账号，不重复打接口。
  useEffect(() => {
    if (accountIds.length === 0) return;
    void ensureCredits(accountIds);
  }, [accountIds, ensureCredits]);

  // 签到 / 旅行只有国内版有：国际版账号的这两列恒为「—」。
  const cnAccountIds = useMemo(
    () => accounts.filter((account) => accountVariant(account) === "cn").map((account) => account.id),
    [accounts],
  );

  useEffect(() => {
    if (cnAccountIds.length === 0) return;
    let cancelled = false;
    void fetchTodayCheckinMap(cnAccountIds, () => cancelled).then((next) => {
      if (!cancelled && Object.keys(next).length > 0) setCheckinMap((prev) => ({ ...prev, ...next }));
    });
    return () => {
      cancelled = true;
    };
  }, [cnAccountIds]);

  useEffect(() => {
    if (cnAccountIds.length === 0) return;
    let cancelled = false;
    void fetchTravelMap(cnAccountIds, () => cancelled).then((next) => {
      if (!cancelled && Object.keys(next).length > 0) setTravelMap((prev) => ({ ...prev, ...next }));
    });
    return () => {
      cancelled = true;
    };
  }, [cnAccountIds]);

  // 保活排除名单 + 续期阈值：读一次配置即可，读不到就整列显示「—」（不猜「参与」）。
  useEffect(() => {
    let cancelled = false;
    void api
      .getAutoCheckinConfig()
      .then((config) => {
        if (cancelled) return;
        setKeepalive({
          excluded: new Set(config.keepalive_excluded_account_ids ?? []),
          days: typeof config.keepalive_days === "number" ? config.keepalive_days : null,
        });
      })
      .catch(() => {
        /* 配置读取失败：保持 `null`，相关列显示「—」 */
      });
    return () => {
      cancelled = true;
    };
  }, []);

  /**
   * 官方客户端「当前登录账号」快照。
   *
   * `status` 是按**当前档位**取的，所以只对同档位账号有判定意义；跨档位账号显示「—」
   * （不为它新增后端接口）。
   */
  const officialCurrent = useMemo(
    () =>
      status
        ? { variant, uid: status.current?.uid ?? null, email: status.current?.email ?? null }
        : null,
    [status, variant],
  );

  const rows = useMemo(
    () =>
      buildOverviewRows(
        accounts,
        { creditMap, creditFailureMap },
        now,
        {
          creditUpdatedAtMap,
          creditLoadingMap,
          checkinMap,
          travelMap,
          keepaliveExcludedIds: keepalive?.excluded ?? null,
          keepaliveDays: keepalive?.days ?? null,
          officialCurrent,
        },
      ),
    [
      accounts,
      creditMap,
      creditFailureMap,
      creditUpdatedAtMap,
      creditLoadingMap,
      checkinMap,
      travelMap,
      keepalive,
      officialCurrent,
      now,
    ],
  );

  // 汇总行说的是**全库**：不受筛选影响，否则「共 N 个账号」会随筛选跳动。
  const summary = useMemo(() => summarizeOverview(rows), [rows]);
  const visibleRows = useMemo(
    () => sortOverviewRows(filterOverviewRows(rows, filter), sort),
    [rows, filter, sort],
  );

  const onSortChange = (key: OverviewSortKey) => setSort((prev) => nextOverviewSort(prev, key));

  const empty = accounts.length === 0 && !loading;

  return (
    // 总览表有 20 列：容器比账号页（1180）更宽，让四组在桌面宽度下尽量一次看全；
    // 窄屏由表格自身的 `overflow-x-auto` 承担横向滚动，页面本身不溢出。
    <div className="mx-auto w-full max-w-[1440px] px-4 py-8 sm:px-6 sm:py-9">
      <header className="mb-6">
        <h1 className="text-2xl font-semibold tracking-tight">账号总览</h1>
        <p className="mt-2 max-w-2xl text-sm leading-6 text-muted-foreground">
          一张表看全部账号：续期与风险、限额与积分、使用时间线、身份与占用。本页只读——
          点任意一行跳到「账号管理」并定位该账号，所有写操作都在那边完成。
        </p>
      </header>

      {error && (
        <Alert variant="destructive" className="mb-4">
          <AlertTitle>加载失败</AlertTitle>
          <AlertDescription>{error}</AlertDescription>
        </Alert>
      )}

      {empty ? (
        <div className="rounded-xl border border-dashed px-4 py-16 text-center text-sm text-muted-foreground">
          <p>账号库里还没有账号。</p>
          <p className="mt-2 text-xs leading-5">
            到
            <Link to="/" className="mx-1 text-primary underline-offset-2 hover:underline">
              账号管理
            </Link>
            用「OAuth 扫码添加」或「本机导入」接入账号后，这里会给出全部账号的四组指标。
          </p>
        </div>
      ) : (
        <>
          <div className="mb-4 flex flex-wrap items-center justify-between gap-x-4 gap-y-3">
            <p className="min-w-0 text-sm tabular-nums text-muted-foreground">
              {overviewSummaryText(summary)}
            </p>
            <div role="group" aria-label="筛选账号" className="flex flex-wrap items-center gap-1.5">
              {OVERVIEW_FILTERS.map((option) => (
                <Button
                  key={option}
                  type="button"
                  size="sm"
                  variant={filter === option ? "secondary" : "ghost"}
                  aria-pressed={filter === option}
                  className="h-7 px-2.5 text-xs"
                  onClick={() => setFilter(option)}
                >
                  {OVERVIEW_FILTER_LABELS[option]}
                </Button>
              ))}
            </div>
          </div>

          <OverviewTable
            rows={visibleRows}
            sort={sort}
            onSortChange={onSortChange}
            onSelect={(accountId) => {
              // 只跳转：滚动定位与高亮由账号页按 `?focus=` 处理。
              navigate(accountFocusPath(accountId));
            }}
            loading={loading}
          />

          <p className="mt-3 text-[11px] leading-5 text-muted-foreground">
            共 20 列，窗口较窄时表格区域可横向滚动（账号列固定在左侧）。「—」表示账号库里没有这个字段，
            或本页没有查询（今日签到 / 今日旅行只查国内版账号；官方当前账号只对当前档位有判定）。
            「需关注」= 需重登、已过期 / 7 天内到期、积分查询失败。
          </p>
        </>
      )}
    </div>
  );
}

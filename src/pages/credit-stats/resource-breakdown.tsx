import { useState } from "react";
import { CircleAlert, Loader2 } from "lucide-react";
import { creditResourceName } from "@/lib/credit-package-names";
import { type CreditBarTones, useCreditBarTones } from "@/lib/credit-bar-palette";
import { formatAmount, formatDateTime, formatFullDateTime, pad2 } from "@/lib/format";
import { cn } from "@/lib/utils";
import type {
  CreditExpiry,
  CreditResource,
} from "@/lib/types";

import { expiryClass } from "@/components/account-card/formatters";
import { TablePager, slicePage, useDetailPageSize } from "./table-pager";
import { sortResourcesByExpiry } from "./detail-filters";

/** `MM/DD HH:mm:ss`：获取与到期都要到秒，便于对齐「同一秒发放的包」和精确判断临期。 */
function shortMoment(value: number | null | undefined): string | null {
  if (!value) return null;
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return null;
  return `${pad2(date.getMonth() + 1)}/${pad2(date.getDate())} ${pad2(date.getHours())}:${pad2(date.getMinutes())}:${pad2(date.getSeconds())}`;
}

/** 到期时刻；没有或无法解析的到期时间即长期。 */
function expiryMoment(expireAt: number | null): string {
  return shortMoment(expireAt) ?? "长期";
}

/** 24 小时内到期：即将失效，用危险红顶格提醒（已过期的包不展示，所以红色专门留给这一档）。 */
const URGENT_WINDOW_MS = 24 * 60 * 60 * 1000;

/** 距到期是否已进入最后 24 小时（含已到期）。到期时间缺失 = 长期包，永远不算紧急。 */
export function isUrgentExpiry(resource: CreditResource, now: number): boolean {
  const expireAt = resource.expireAt;
  if (typeof expireAt !== "number" || !Number.isFinite(expireAt)) return false;
  return expireAt - now <= URGENT_WINDOW_MS;
}

/**
 * 迷你条的配色，三档，优先级从高到低：
 *
 * 1. **24 小时内到期 → 红**。已过期的包在列表里已经不展示（`remaining > 0` 过滤 +
 *    到期即视作不可用），所以红色这一档专门表示「再不用就没了」。
 * 2. **7 天内到期（临近但还有一天以上）→ 橙**，即后端的 `expiringSoon`。
 * 3. **其余一律正常色**（跟随设置里的主题蓝 / 绿橙红）。**未使用的包也用正常色**，
 *    不再有灰色档：灰色会被读成「已用完/不可用」，而这批包恰恰是完整可用的。
 */
function barTone(resource: CreditResource, tones: CreditBarTones, now: number): string {
  if (isUrgentExpiry(resource, now)) return tones.expired;
  if (resource.expiringSoon) return tones.expiringSoon;
  return tones.normal;
}

/**
 * 列宽交给 `<table>` 的 `colgroup` 统一计算，不再用 grid。
 *
 * 曾经用「每行一个独立 grid」的写法，`auto` 列在每一行里**各算各的宽度**：表头那行
 * 的「账号」只有两个字、数据行里账号名有五六个字，两行算出来的列位置不一样，
 * 整张表左右歪掉（2026-11-30 实证截图）。真表格由同一个表格上下文算列宽，
 * 表头与数据行天然对齐，行高也不会被 `MM/DD HH:mm:ss` 换行撑破。
 */

/**
 * `<table>` 的最小宽度：放不进卡片时横向滚动，而不是让 `colgroup` 的定宽列被压缩或裁掉。
 *
 * 各列定宽之和：单账号 176+100+104+56+116+84 = **636**；跨账号再加 104 = **740**。
 * 外层 `Card` 是 `overflow-hidden`（`account-details.tsx`），`<table>` 一旦比卡片宽，
 * 右侧「剩余 / 总量」「占比」会被直接裁掉（375px 宽下实证）。
 *
 * 取 640 / 744 略高于列宽之和：宁可早一点出现滚动条，也不要把半列内容裁掉——
 * 时分秒精度是本次改动的目的（同一天多个包要能按时分秒区分），不能为了塞进
 * 375px 退回到只显示 `MM/DD`。
 */
const MIN_TABLE_WIDTH = "min-w-[640px]";
const MIN_TABLE_WIDTH_WITH_ACCOUNT = "min-w-[744px]";

/** 一行待展示的资源包：`accountName` 只在跨账号混排时出现。 */
interface ResourceRow {
  resource: CreditResource;
  accountName?: string;
}

export function ResourceBreakdown({
  credit,
  loading,
  accountName,
}: {
  credit?: CreditExpiry;
  loading?: boolean;
  /** 跨账号混排时该包所属账号名；单一账号下传空，表格不出现「账号」列。 */
  accountName?: string;
}) {
  // hook 必须在任何提前 return 之前取：设置页改动后本表所有条形同步换色。
  const tones = useCreditBarTones();
  if (loading) {
    return (
      <div className="flex items-center gap-2 px-4 py-8 text-sm text-muted-foreground sm:px-5">
        <Loader2 className="size-4 animate-spin" />
        正在加载资源包…
      </div>
    );
  }
  if (!credit) {
    return <div className="px-4 py-8 text-center text-sm text-muted-foreground sm:px-5">尚未采集当前资源包。</div>;
  }
  if (!credit.ok) {
    return (
      <div className="flex items-start gap-2 px-4 py-8 text-sm text-destructive sm:px-5">
        <CircleAlert className="mt-0.5 size-4 shrink-0" />
        <span>{credit.error || "积分资源查询失败"}</span>
      </div>
    );
  }
  const allResources = credit.resources ?? [];
  if (allResources.length === 0) {
    return <div className="px-4 py-8 text-center text-sm text-muted-foreground sm:px-5">当前没有可展示的资源包。</div>;
  }
  // 已用完的资源包即使还没到期也不再占用明细列表（沿用既有口径）。
  const activeResources = allResources.filter((resource) => resource.remaining > 0);
  if (activeResources.length === 0) {
    return <div className="px-4 py-8 text-center text-sm text-muted-foreground sm:px-5">当前没有可用积分，已用完的资源包不展示。</div>;
  }
  // **不按页面顶部的统计范围筛选**（2026-11-30 用户实证）。
  //
  // 那个「统计范围」是给**请求用量**用的（按请求时间切片），套到资源包上会得到与
  // 「我想看剩余积分明细」相反的结果：近 7 天发的每日奖励积分早已用完，一筛就只剩
  // 昨天刚发、还没动过的那几个（100/100、已用 —），既看不到消耗也看不到其他积分包。
  // 资源包没有「时间段」语义——它的生命周期由获取日与到期日界定。
  //
  // 排序仍按到期时间升序：后端顺序没有时间语义，临期包需要优先露出。
  const rows: ResourceRow[] = sortResourcesByExpiry(activeResources).map((resource) => ({
    resource,
    accountName,
  }));
  return (
    <ResourceTable
      rows={rows}
      tones={tones}
      updatedAt={credit.updatedAt}
      showAccount={Boolean(accountName)}
    />
  );
}

/**
 * 资源包表格：单一账号与跨账号混排**共用同一套渲染**。
 *
 * 跨账号时多一列「账号」（`showAccount`），其余列与单账号完全一致——混排的价值就是
 * 让所有包按到期时间排成一条时间线，所以不能按账号分段（那样每段各自排序，
 * 「最快到期的包」就被埋在某一段里了）。
 */
export function ResourceTable({
  rows,
  tones,
  updatedAt,
  showAccount,
}: {
  rows: ResourceRow[];
  tones: CreditBarTones;
  /** 最新采集时间；跨账号混排时取各账号的最大值，由调用方算好传入。 */
  updatedAt?: number;
  showAccount: boolean;
}) {
  const [pageSize, setPageSize] = useDetailPageSize();
  // 页码在表格内自持：换账号 / 换 Tab 时表格会重新挂载，页码自然回到第 1 页。
  const [page, setPage] = useState(0);
  if (rows.length === 0) {
    return <div className="px-4 py-8 text-center text-sm text-muted-foreground sm:px-5">当前没有可展示的资源包。</div>;
  }
  const totalRemaining = rows.reduce((sum, row) => sum + row.resource.remaining, 0);
  // 「24 小时内到期」是相对当下判定的；渲染时取一次，避免每行各取一次时钟。
  const now = Date.now();
  // 合计剩余与「共 N 个」始终按**全部**资源包算，不是当前页：看的是账号的总盘子。
  const slice = slicePage(rows, page, pageSize);

  return (
    <div className="min-w-0">
      {/* 表头即结论：共几个包、还剩多少、什么时候采的 */}
      <div className="flex min-w-0 flex-wrap items-center justify-between gap-x-3 gap-y-1 border-b border-border/60 px-4 py-2 text-[11px] leading-5 text-muted-foreground sm:px-5">
        <span className="min-w-0">
          共 {rows.length} 个资源包 · 合计剩余{" "}
          <span className="font-medium tabular-nums text-foreground">{formatAmount(totalRemaining)}</span>
        </span>
        <span className="min-w-0 tabular-nums">
          {updatedAt ? `最近采集 ${formatDateTime(updatedAt)}` : "最近采集 —"}
        </span>
      </div>
      {/* 真表格：列宽由同一个表格统一计算，表头与数据行天然对齐。
          不能用「每行一个独立 grid」——`auto` 列在每行里各算各的，表头与数据行的
          列位置会错开（2026-11-30 实证截图：账号/获取/到期整列歪掉）。 */}
      {/* 窄屏：定宽列 + `whitespace-nowrap` 的时间列放不进卡片时横向滚动，
          不让 `overflow-hidden` 的卡片把右侧列裁掉（对齐 official-usage.tsx 的请求明细表）。
          上面那行「共 N 个资源包 · 合计剩余」在滚动区外，横滚时保持不动。 */}
      <div className="min-w-0 overflow-x-auto">
        {/*
          **必须 `table-fixed`**：`table-auto` 会按内容重新分配宽度，`colgroup` 里的定宽
          只是「建议值」——实测「资源包」「账号」两列被撑到 240~270px，而「获取」「到期」
          「已用」「剩余」「占比」全被压回内容最小宽，数值和条形挤成一串
          （2026-12-01 用户实证：改了两次列宽都没效果，就是因为还在 table-auto 下）。
          固定布局下 `col` 的 width 是权威值，列宽才可预期。
        */}
        <table
          className={cn(
            "w-full table-fixed border-collapse text-xs",
            showAccount ? MIN_TABLE_WIDTH_WITH_ACCOUNT : MIN_TABLE_WIDTH,
          )}
        >
          <colgroup>
            {/*
              名称列给固定宽（不是 `auto`）：卡片在 1080 宽窗口下有 1000px 以上可用，
              若让名称列吃剩余宽度，它会独占四百多像素，把右侧数字挤到角落。
              名称过长按 `truncate` 省略，完整内容在 `title` 上。
            */}
            <col className="w-[176px]" />
            {showAccount && <col className="w-[104px]" />}
            <col className="w-[100px]" />
            <col className="w-[104px]" />
            <col className="w-[56px]" />
            {/* 「剩余 / 总量」放得下四位数金额 + 「/ 100」 */}
            <col className="w-[116px]" />
            {/*
              「占比」比条形本身（`w-16` = 64px）宽，多出的部分用 `pl-4` 变成
              数值与条形之间的固定留白；两者曾一样宽、又都被 table-auto 压到 64px，
              读起来像「100/100▬▬」粘成一串。
            */}
            <col className="w-[84px]" />
          </colgroup>
          <thead>
            <tr className="border-b border-border/40 text-[10px] font-medium uppercase tracking-wide text-muted-foreground">
              <th scope="col" className="px-4 py-1 text-left font-medium sm:px-5">
                资源包
              </th>
              {showAccount && (
                <th scope="col" className="px-2 py-1 text-left font-medium">
                  账号
                </th>
              )}
              <th scope="col" className="px-0 py-1 text-right font-medium">
                获取
              </th>
              <th scope="col" className="px-0 py-1 text-right font-medium">
                到期
              </th>
              <th scope="col" className="px-0 py-1 text-right font-medium">
                已用
              </th>
              <th scope="col" className="px-0 py-1 text-right font-medium">
                剩余 / 总量
              </th>
              <th scope="col" className="pl-4 pr-0 py-1 text-right font-medium sm:pr-5">
                占比
              </th>
            </tr>
          </thead>
          <tbody className="divide-y divide-border/60">
            {slice.rows.map(({ resource, accountName: rowAccount }, index) => {
              const ratio =
                resource.total > 0
                  ? Math.min(100, Math.max(0, (resource.remaining / resource.total) * 100))
                  : 0;
              const unused = resource.used <= 0;
              const urgent = isUrgentExpiry(resource, now);
              const name = creditResourceName(resource, "未命名资源包");
              return (
                <tr
                  key={`${rowAccount ?? ""}-${resource.packageCode || resource.packageName || "resource"}-${index}`}
                  className="h-[34px]"
                >
                  <td className="truncate px-4 font-medium sm:px-5" title={name}>
                    {name}
                  </td>
                  {showAccount && (
                    <td className="truncate px-2 text-muted-foreground" title={rowAccount || "未命名账号"}>
                      {rowAccount || "—"}
                    </td>
                  )}
                  <td
                    className="whitespace-nowrap px-0 text-right tabular-nums"
                    title={formatFullDateTime(resource.startAt)}
                  >
                    {shortMoment(resource.startAt) ?? "未知"}
                  </td>
                  <td
                    className={cn(
                      "whitespace-nowrap px-0 text-right tabular-nums",
                      // 文字颜色与条形同一套三档：24h 内红、临期橙、其余维持次要色。
                      urgent ? "text-danger" : expiryClass(resource.expired, resource.expiringSoon),
                    )}
                    title={
                      urgent
                        ? `24 小时内到期：${formatFullDateTime(resource.expireAt)}`
                        : formatFullDateTime(resource.expireAt)
                    }
                  >
                    {expiryMoment(resource.expireAt)}
                  </td>
                  <td className="px-0 text-right tabular-nums text-muted-foreground">
                    {unused ? "—" : formatAmount(resource.used)}
                  </td>
                  <td className="px-0 text-right tabular-nums">
                    <span
                      className={cn(
                        "text-[15px] font-semibold leading-none",
                        unused ? "text-muted-foreground" : "text-foreground",
                      )}
                    >
                      {formatAmount(resource.remaining)}
                    </span>
                    <span className="ml-1 text-[11px] font-normal text-muted-foreground">
                      / {formatAmount(resource.total)}
                    </span>
                  </td>
                  {/*
                    `pl-4` 是数值与条形之间那段固定留白：只在「占比」这一侧加，
                    不用改列宽——上一次靠加宽列宽没生效，因为当时还是 `table-auto`，
                    列宽会被内容重新分配掉。
                  */}
                  <td className="pl-4 pr-0 text-right sm:pr-5">
                    <span
                      className="ml-auto inline-block h-1.5 w-16 overflow-hidden rounded-full bg-muted align-middle"
                      aria-hidden="true"
                      title={`${ratio.toFixed(0)}%`}
                    >
                      <span
                        className={cn("block h-full rounded-full", barTone(resource, tones, now))}
                        style={{ width: `${ratio}%` }}
                      />
                    </span>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      <TablePager
        total={rows.length}
        slice={slice}
        size={pageSize}
        onSizeChange={(size) => {
          setPageSize(size);
          // 换每页条数后回到第 1 页：否则从「第 5 页 / 10 条」切到「全部」会落在
          // 一堆中段数据上，用户以为排序变了。
          setPage(0);
        }}
        onPageChange={setPage}
      />
    </div>
  );
}

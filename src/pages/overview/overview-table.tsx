/**
 * 账号总览表（Q29）：四组列分组 + 可排序表头 + 分页。
 *
 * # 只读
 *
 * 整张表没有任何写操作：点一行只做**跳转**（到账号页并定位该账号），
 * 因此没有按钮、没有确认框，也不需要「操作中」状态。
 *
 * # 为什么列定义写成数据
 *
 * 20 列、四组，如果逐列手写 `<TableHead>` / `<TableCell>`，分组表头的 `colSpan` 与列数
 * 会各写一遍，加一列就要改两处（漏改就是错位）。这里把列定义成数组，`colSpan` 由
 * `columns.length` 算出来，加列只动一处。
 *
 * # 窄屏
 *
 * 表格外层是 `overflow-x-auto`（`ui/table.tsx` 的容器），375px 下**横向滚动**而不是撑破
 * 页面；账号列 sticky 在左侧，横向滚动时仍然知道自己在看谁。
 */

import { useMemo, useState, type ReactNode } from "react";
import { ArrowDown, ArrowUp, ArrowUpDown, Loader2 } from "lucide-react";
import { Link } from "react-router-dom";

import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { Badge } from "@/components/ui/badge";
import { cn } from "@/lib/utils";
import type { PersistedPreferenceOptions } from "@/lib/persisted-preference";
import { usePersistedPreferenceState } from "@/lib/persisted-preference";
import {
  slicePage,
  TablePager,
  type PageSize,
} from "@/pages/credit-stats/table-pager";
import type { StatusTone } from "@/components/account-info/renewal-status";

import { accountFocusPath, type OverviewRow } from "./overview-model";
import type { OverviewSort, OverviewSortKey } from "./overview-sort";

/** 到期强度 → 文字色（语义类，不写死颜色；深色/浅色主题都成立）。 */
const TONE_CLASS: Record<StatusTone, string> = {
  neutral: "text-foreground",
  warning: "text-warning",
  danger: "text-danger",
  success: "text-success",
};

/** 每页条数：默认 20 条（≥20 行不整页铺开），与积分明细页同一套分页组件。 */
const PAGE_SIZE_OPTIONS: readonly PageSize[] = [20, 50, 100, "all"];

/**
 * 每页条数偏好。
 *
 * 键与积分明细页**分开**：两页的「一次想看多少行」不是同一个意图（明细是日志，
 * 这里是账号清单），共用会让改一边影响另一边。
 */
const OverviewPageSizePreference: PersistedPreferenceOptions<PageSize> = {
  key: "workbuddy-shift.overview-page-size",
  fallback: 20,
  parse: (raw) => {
    if (raw === "all") return "all";
    const parsed = Number(raw);
    return (PAGE_SIZE_OPTIONS as readonly unknown[]).includes(parsed) ? (parsed as PageSize) : null;
  },
  serialize: (value) => String(value),
  eventName: "workbuddy-shift:overview-page-size-changed",
};

/** 一列的渲染定义。`sortKey` 有值即表示该列可排序。 */
interface OverviewColumn {
  key: string;
  label: string;
  sortKey?: OverviewSortKey;
  /** 单元格内容。 */
  render: (row: OverviewRow) => ReactNode;
  /** 表头补充说明（口径来源），进 `title`。 */
  hint?: string;
}

/** 一组列（表头第一行的分组标签）。 */
interface OverviewColumnGroup {
  title: string;
  columns: OverviewColumn[];
}

/** 截断的长文本单元格：完整值进 `title`，上屏最多 11 个字宽。 */
function Truncated({ text, title, className }: { text: string; title?: string | null; className?: string }) {
  return (
    <span className={cn("inline-block max-w-[11rem] truncate align-bottom", className)} title={title ?? undefined}>
      {text}
    </span>
  );
}

/** 纯文本单元格（带可选 tooltip）。 */
function TextCell({ text, title, className }: { text: string; title?: string | null; className?: string }) {
  return (
    <span className={className} title={title ?? undefined}>
      {text}
    </span>
  );
}

/**
 * 四组列定义（顺序即上屏顺序）。
 *
 * 每一列的 `hint` 写明数据来源，避免以后有人「顺手换个字段」把口径改掉。
 */
const COLUMN_GROUPS: readonly OverviewColumnGroup[] = [
  {
    title: "续期与风险",
    columns: [
      {
        key: "expiry",
        label: "到期剩余",
        sortKey: "expiry",
        hint: "登录凭据到期时间（AccountMeta.expiresAt），相对当前时刻",
        render: (row) => (
          <TextCell text={row.expiryText} title={row.expiryTitle} className={TONE_CLASS[row.expiryTone]} />
        ),
      },
      {
        key: "refreshed",
        label: "上次刷新",
        sortKey: "refreshed",
        hint: "本工具上次续期写回的时刻（AccountMeta.refreshedAt）",
        render: (row) => <TextCell text={row.refreshedText} title={row.refreshedTitle} />,
      },
      {
        key: "refreshExpiry",
        label: "刷新凭据到期",
        hint: "刷新凭据到期时间（AccountMeta.refreshExpiresAt）",
        render: (row) => <TextCell text={row.refreshExpiryText} title={row.refreshExpiryTitle} />,
      },
      {
        key: "relogin",
        label: "需重登",
        hint: "needsRelogin / needsReloginConfirmed + 后端给出的原因",
        render: (row) =>
          row.needsRelogin ? (
            <span className="inline-flex min-w-0 items-baseline gap-1.5">
              <Badge variant="danger" className="shrink-0">
                {row.reloginText}
              </Badge>
              {row.reloginReason ? (
                <Truncated text={row.reloginReason} title={row.reloginReason} className="max-w-[9rem] text-muted-foreground" />
              ) : null}
            </span>
          ) : (
            <span className="text-muted-foreground">正常</span>
          ),
      },
      {
        key: "failure",
        label: "失败 · 重试",
        hint: "积分查询的连续失败次数与下次自动重试时刻（store 的退避状态）",
        render: (row) =>
          row.failureAttempts === 0 ? (
            <span className="text-muted-foreground">—</span>
          ) : (
            <span className="inline-flex items-baseline gap-1.5">
              <span className="tabular-nums">{row.failureAttempts} 次</span>
              <span className="text-muted-foreground" title={row.failureRetryTitle ?? undefined}>
                {row.failureRetryText}
              </span>
            </span>
          ),
      },
      {
        key: "keepalive",
        label: "保活",
        hint: "是否在保活排除名单里（设置里的 keepalive_excluded_account_ids）",
        render: (row) =>
          row.keepaliveExcluded === null ? (
            <span className="text-muted-foreground">—</span>
          ) : row.keepaliveExcluded ? (
            <Badge variant="warning">已排除</Badge>
          ) : (
            <span className="text-muted-foreground">参与</span>
          ),
      },
    ],
  },
  {
    title: "限额与积分",
    columns: [
      {
        key: "credits",
        label: "积分总额",
        sortKey: "credits",
        hint: "最后一次成功查询到的剩余积分（CreditExpiry.totalRemaining）",
        render: (row) => <TextCell text={row.creditTotalText} className="tabular-nums" />,
      },
      {
        key: "packages",
        label: "积分包",
        hint: "还有剩余量的积分包数量（与账号卡片同一口径）",
        render: (row) => <TextCell text={row.creditPackageText} className="tabular-nums" />,
      },
      {
        key: "creditUpdated",
        label: "上次成功刷新",
        hint: "最近一次积分查询成功的时刻",
        render: (row) => <TextCell text={row.creditUpdatedText} />,
      },
      {
        key: "creditStatus",
        label: "积分状态",
        hint: "失败时给中文分级文案（classifyCreditFailure），不直接上屏英文错误串",
        render: (row) =>
          row.creditFailed ? (
            <TextCell
              text={row.creditStatusText}
              title={row.creditStatusTitle}
              className={row.creditDanger ? "text-danger" : "text-warning"}
            />
          ) : (
            <TextCell text={row.creditStatusText} className="text-muted-foreground" />
          ),
      },
    ],
  },
  {
    title: "使用时间线",
    columns: [
      {
        key: "lastUsed",
        label: "上次切号",
        sortKey: "lastUsed",
        hint: "本机最后一次把该账号切到某个客户端的时刻与来源端",
        render: (row) => (
          <span className="inline-flex items-baseline gap-1.5">
            <TextCell text={row.lastUsedText} title={row.lastUsedTitle} />
            {row.lastUsedClientText ? (
              <span className="text-muted-foreground">{row.lastUsedClientText}</span>
            ) : null}
          </span>
        ),
      },
      {
        key: "created",
        label: "创建时间",
        sortKey: "created",
        hint: "账号记录的创建时间（AccountMeta.createdAt）",
        render: (row) => <TextCell text={row.createdText} />,
      },
      {
        key: "checkin",
        label: "今日签到",
        hint: "今日签到状态（getCheckinStatus，仅国内版账号查询）",
        render: (row) =>
          row.checkedIn === true ? (
            <Badge variant="success">已签到</Badge>
          ) : row.checkedIn === false ? (
            <span className="text-muted-foreground">未签到</span>
          ) : (
            <span className="text-muted-foreground">—</span>
          ),
      },
      {
        key: "travel",
        label: "今日旅行",
        hint: "成长中心派猫猫旅行的今日状态（getTravelStatus，仅国内版）",
        render: (row) => <TextCell text={row.travelText} title={row.travelTitle} />,
      },
      {
        key: "dailyActivity",
        label: "每日活跃",
        hint: "每日活跃会话能否跑（accountSupportsDailyActivity 的展示层镜像）",
        render: (row) => (
          <TextCell
            text={row.dailyActivityText}
            title={row.dailyActivityTitle}
            className={row.dailyActivityRunnable === true ? "text-success" : "text-muted-foreground"}
          />
        ),
      },
    ],
  },
  {
    title: "身份与占用",
    columns: [
      {
        key: "variant",
        label: "档位",
        hint: "账号自身档位（AccountMeta.variant，缺省国内版）",
        render: (row) => <TextCell text={row.variantText} />,
      },
      {
        key: "credential",
        label: "凭据类型",
        hint: "AccountMeta.credentialKind：明文 / 客户端加密信封 / 无凭据",
        render: (row) => <TextCell text={row.credentialText} />,
      },
      {
        key: "official",
        label: "官方当前账号",
        hint: "是否为官方客户端当前登录账号；档位不匹配或状态未读到时显示「—」",
        render: (row) =>
          row.officialCurrentText === "是" ? (
            <Badge variant="default">是</Badge>
          ) : (
            <span className="text-muted-foreground">{row.officialCurrentText}</span>
          ),
      },
    ],
  },
];

/** 拍平后的列（第二行表头与单元格共用同一份顺序）。 */
const FLAT_COLUMNS: readonly OverviewColumn[] = COLUMN_GROUPS.flatMap((group) => group.columns);

/** 可排序列头按钮：当前列显示方向箭头，其余列给一个淡的「可排序」提示。 */
function SortHeader({
  label,
  sortKey,
  sort,
  onSortChange,
  hint,
}: {
  label: string;
  sortKey: OverviewSortKey;
  sort: OverviewSort;
  onSortChange: (key: OverviewSortKey) => void;
  hint?: string;
}) {
  const active = sort.key === sortKey;
  const Icon = active ? (sort.dir === "asc" ? ArrowUp : ArrowDown) : ArrowUpDown;
  return (
    <button
      type="button"
      onClick={() => onSortChange(sortKey)}
      title={hint}
      aria-label={`按${label}排序${active ? (sort.dir === "asc" ? "（升序）" : "（降序）") : ""}`}
      className={cn(
        "inline-flex cursor-pointer items-center gap-1 rounded-sm outline-none transition-colors hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50",
        active ? "text-foreground" : "text-muted-foreground",
      )}
    >
      {label}
      <Icon className={cn("size-3", active ? "opacity-100" : "opacity-40")} aria-hidden="true" />
    </button>
  );
}

export interface OverviewTableProps {
  rows: readonly OverviewRow[];
  sort: OverviewSort;
  onSortChange: (key: OverviewSortKey) => void;
  /** 点一行：跳转到账号页并定位该账号（只读，无写操作）。 */
  onSelect: (accountId: string) => void;
  /** 账号库是否还在加载（只影响空态文案，不阻塞表格）。 */
  loading?: boolean;
}

/**
 * 总览表本体。
 *
 * 空态分两种：账号库为空（还没接入任何账号）与「筛选后为空」——两者的下一步动作
 * 完全不同，不能共用一句「暂无数据」。
 */
export function OverviewTable({ rows, sort, onSortChange, onSelect, loading = false }: OverviewTableProps) {
  const [size, setSize] = usePersistedPreferenceState(OverviewPageSizePreference);
  const [page, setPage] = useState(0);
  const slice = useMemo(() => slicePage(rows, page, size), [rows, page, size]);

  if (rows.length === 0) {
    return (
      <div className="rounded-xl border border-dashed px-4 py-14 text-center text-sm text-muted-foreground">
        {loading ? (
          <span className="inline-flex items-center gap-2">
            <Loader2 className="size-4 animate-spin" aria-hidden="true" />
            正在加载账号…
          </span>
        ) : (
          "没有符合当前筛选条件的账号。切换上方筛选，或到「账号管理」添加账号。"
        )}
      </div>
    );
  }

  return (
    <div className="min-w-0 overflow-hidden rounded-xl border bg-card">
      <Table containerClassName="max-h-[calc(100vh-22rem)] overflow-y-auto">
        <TableHeader className="sticky top-0 z-20 bg-card">
          <TableRow className="hover:bg-transparent">
            {/* 账号列横跨两行表头：分组标签（续期与风险 / …）盖不住它。 */}
            <TableHead rowSpan={2} className="sticky left-0 z-30 bg-card px-2 align-bottom">
              <SortHeader label="账号" sortKey="name" sort={sort} onSortChange={onSortChange} hint="显示名（备注优先）" />
            </TableHead>
            {COLUMN_GROUPS.map((group) => (
              <TableHead
                key={group.title}
                colSpan={group.columns.length}
                className="border-l border-border/60 text-center text-[11px] font-medium text-muted-foreground"
              >
                {group.title}
              </TableHead>
            ))}
          </TableRow>
          <TableRow className="hover:bg-transparent">
            {FLAT_COLUMNS.map((column, index) => (
              <TableHead
                key={column.key}
                className={cn(
                  "bg-card px-2",
                  // 每组第一列画一条竖线，让四组的边界在密集列里也看得出来。
                  isGroupStart(index) && "border-l border-border/60",
                )}
              >
                {column.sortKey ? (
                  <SortHeader
                    label={column.label}
                    sortKey={column.sortKey}
                    sort={sort}
                    onSortChange={onSortChange}
                    hint={column.hint}
                  />
                ) : (
                  <span title={column.hint}>{column.label}</span>
                )}
              </TableHead>
            ))}
          </TableRow>
        </TableHeader>
        <TableBody>
          {slice.rows.map((row) => (
            <TableRow
              key={row.id}
              // 整行可点：鼠标用户点任意格子都跳转；键盘用户走账号列里的链接。
              onClick={() => onSelect(row.id)}
              className="group cursor-pointer"
            >
              <TableCell className="sticky left-0 z-10 bg-card px-2 group-hover:bg-muted/50">
                <div className="flex min-w-0 flex-col gap-0.5">
                  <span className="flex min-w-0 items-center gap-1.5">
                    <Link
                      to={accountFocusPath(row.id)}
                      onClick={(event) => event.stopPropagation()}
                      className="max-w-[12rem] truncate font-medium text-foreground underline-offset-2 outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring/50"
                    >
                      {row.name}
                    </Link>
                    {row.enterprise ? (
                      <Badge variant="secondary" className="shrink-0">
                        企业
                      </Badge>
                    ) : null}
                  </span>
                  <span className="max-w-[12rem] truncate text-[11px] text-muted-foreground">{row.identity}</span>
                </div>
              </TableCell>
              {FLAT_COLUMNS.map((column, index) => (
                <TableCell
                  key={column.key}
                  className={cn("px-2 align-top", isGroupStart(index) && "border-l border-border/60")}
                >
                  {column.render(row)}
                </TableCell>
              ))}
            </TableRow>
          ))}
        </TableBody>
      </Table>
      <TablePager
        total={rows.length}
        slice={slice}
        size={size}
        onSizeChange={(next) => {
          setSize(next);
          setPage(0);
        }}
        onPageChange={setPage}
      />
    </div>
  );
}

/** 该列是否是某一组的第一列（用来画分组竖线）。 */
function isGroupStart(flatIndex: number): boolean {
  let cursor = 0;
  for (const group of COLUMN_GROUPS) {
    if (cursor === flatIndex) return true;
    cursor += group.columns.length;
  }
  return false;
}

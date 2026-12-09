import { forwardRef, useCallback, useEffect, useImperativeHandle, useMemo, useRef, useState } from "react";
import { CheckCircle2, ChevronDown, History, Loader2, TriangleAlert } from "lucide-react";
import { toast } from "sonner";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { CardContent } from "@/components/ui/card";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { Switch } from "@/components/ui/switch";
import * as api from "@/lib/api";
import type {
  LegacyGroupClass,
  LegacyGroupPreview,
  LegacyLinkImportPreview,
  LegacyLinkImportReport,
  LegacyLinkImportStatus,
} from "@/lib/types";

import {
  LEGACY_CLASS_LABEL,
  LEGACY_CLASS_TONE,
  LEGACY_EXISTS_HINT,
  canApply,
  classCount,
  conflictSkipLabel,
  defaultExpandedClasses,
  groupPreviewByClass,
  groupsToImport,
  nonEmptyClasses,
  paginateGroups,
  reportSummaryLine,
} from "./legacy-import-state";
import { SettingsGroup } from "./rows";

/** 组内一行的「进度 x/y」：只有真的要写入进度的三类才有意义。 */
function progressSuffix(group: LegacyGroupPreview): string {
  if (group.class === "exists" || group.pairBases <= 0) return "";
  return ` · 进度 ${group.recoverableBaselines}/${group.pairBases}`;
}

/** 分组列表对外暴露的定位能力：展开指定分类并滚动到它的小节。 */
export interface LegacyPreviewGroupsHandle {
  locateClass: (groupClass: LegacyGroupClass) => void;
}

/**
 * 按分类分组的分组列表（Q14）。
 *
 * 分类顺序由 `LEGACY_CLASS_ORDER` 决定（先能导的，再跳过的，最后有损的）；每类一个可折叠
 * 小节，标题是「分类名 · N 组」，`exists` 另有固定说明。组内默认只渲染前 20 条 + 底部
 * 「显示全部 N 组」——「冲突 300 组」时同样不会把页面撑爆。
 *
 * 折叠状态由本组件自己持有：父级每次重新预览都会换 `key`，让它整体重挂载，
 * 于是折叠与「显示全部」都回到默认（否则用户看到旧折叠状态会以为结果没更新）。
 *
 * 「查看」按钮（汇总行）通过 ref 调 [`locateClass`]：先把目标分类展开，下一帧再滚动定位——
 * 折叠内容是动画展开的，同帧取元素高度定位会偏到小节标题之外。
 */
export const LegacyPreviewGroups = forwardRef<
  LegacyPreviewGroupsHandle,
  { groups: LegacyGroupPreview[] }
>(function LegacyPreviewGroups({ groups }, ref) {
  const buckets = useMemo(() => groupPreviewByClass(groups), [groups]);
  const [expanded, setExpanded] = useState<LegacyGroupClass[]>(() => defaultExpandedClasses(buckets));
  const [showAll, setShowAll] = useState<LegacyGroupClass[]>([]);
  const bucketEls = useRef(new Map<LegacyGroupClass, HTMLDivElement | null>());

  useImperativeHandle(ref, () => ({
    locateClass(groupClass) {
      setExpanded((previous) =>
        previous.includes(groupClass) ? previous : [...previous, groupClass],
      );
      requestAnimationFrame(() => {
        bucketEls.current.get(groupClass)?.scrollIntoView({ behavior: "smooth", block: "start" });
      });
    },
  }));

  function setClassExpanded(groupClass: LegacyGroupClass, next: boolean) {
    setExpanded((previous) => {
      const rest = previous.filter((item) => item !== groupClass);
      return next ? [...rest, groupClass] : rest;
    });
  }

  function expandAllRows(groupClass: LegacyGroupClass) {
    setShowAll((previous) => (previous.includes(groupClass) ? previous : [...previous, groupClass]));
  }

  return (
    <div className="border-t border-border/50">
      {buckets.map((bucket) => {
        const open = expanded.includes(bucket.class);
        const { visible, hidden } = paginateGroups(bucket.groups, showAll.includes(bucket.class));
        return (
          <div
            key={bucket.class}
            ref={(el) => {
              bucketEls.current.set(bucket.class, el);
            }}
            className="border-b border-border/50 last:border-b-0"
          >
          <Collapsible
            open={open}
            onOpenChange={(next) => setClassExpanded(bucket.class, next)}
          >
            <CollapsibleTrigger
              type="button"
              className="group flex w-full items-start gap-2 px-4 py-2.5 text-left hover:bg-foreground/[0.03] focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none sm:px-5"
            >
              <ChevronDown
                className="mt-0.5 size-3.5 shrink-0 text-muted-foreground transition-transform group-data-[state=closed]:-rotate-90"
                aria-hidden="true"
              />
              <span className="min-w-0 flex-1">
                <span
                  className={`block text-[13px] font-medium ${LEGACY_CLASS_TONE[bucket.class]}`}
                >
                  {bucket.label} · {bucket.groups.length} 组
                </span>
                {bucket.class === "exists" ? (
                  <span className="mt-0.5 block text-[11px] leading-5 text-muted-foreground">
                    {LEGACY_EXISTS_HINT}
                  </span>
                ) : null}
              </span>
            </CollapsibleTrigger>
            <CollapsibleContent>
              <ul className="divide-y divide-border/50 border-t border-border/40">
                {visible.map((group) => (
                  <li key={group.groupId} className="space-y-1 px-4 py-2.5 sm:px-5">
                    <div className="flex flex-wrap items-center gap-2">
                      <Badge
                        variant="secondary"
                        className="shrink-0 px-1.5 text-[10px] font-normal shadow-none"
                      >
                        {LEGACY_CLASS_LABEL[group.class]}
                      </Badge>
                      <span
                        className="min-w-0 flex-1 truncate font-mono text-[11px] text-muted-foreground"
                        title={group.groupId}
                      >
                        {group.groupId}
                      </span>
                      <span className="shrink-0 text-[11px] text-muted-foreground">
                        {group.members} 成员{progressSuffix(group)}
                      </span>
                    </div>
                    {/* 「已存在」的原因是固定文案，已经在组标题下说过一次，逐行重复没有信息量。 */}
                    {group.class === "exists" ? null : (
                      <div className="text-[11px] leading-5 text-muted-foreground">{group.reason}</div>
                    )}
                  </li>
                ))}
              </ul>
              {hidden > 0 ? (
                <div className="border-t border-border/40 px-4 py-2 sm:px-5">
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={() => expandAllRows(bucket.class)}
                    aria-label={`显示「${bucket.label}」的全部 ${bucket.groups.length} 组`}
                  >
                    显示全部 {bucket.groups.length} 组
                    <span className="ml-1.5 font-normal text-muted-foreground">
                      还有 {hidden} 组未显示
                    </span>
                  </Button>
                </div>
              ) : null}
            </CollapsibleContent>
          </Collapsible>
          </div>
        );
      })}
    </div>
  );
});

/**
 * 预览结果里"要用户做决定"的那一段：四类计数、本次会写入多少、确认/重新预览按钮、
 * 以及按类分组的组列表。
 *
 * 与取数（{@link LegacyImportContent}）分开，是因为这一段的输入全部来自 `preview`：
 * 拆开之后组件级渲染（用夹具预览载荷渲染成静态 HTML）也能覆盖到「本次会写入 N 组」
 * 与按钮，而不必先造出一份真实的上一代数据目录。
 */
export interface LegacyImportPreviewSectionProps {
  preview: LegacyLinkImportPreview;
  importUnrecoverable: boolean;
  applying: boolean;
  loading: boolean;
  /** 每次「重新预览」都要换一个值：分组列表据此重挂载，折叠状态回到默认。 */
  previewKey: number;
  onToggleUnrecoverable: (next: boolean) => void;
  onApply: () => void;
  onReload: () => void;
}

export function LegacyImportPreviewSection({
  preview,
  importUnrecoverable,
  applying,
  loading,
  previewKey,
  onToggleUnrecoverable,
  onApply,
  onReload,
}: LegacyImportPreviewSectionProps) {
  const summary = preview.summary;
  const canRun = canApply(summary, importUnrecoverable);
  const groupsRef = useRef<LegacyPreviewGroupsHandle | null>(null);
  const conflictLabel = conflictSkipLabel(summary);

  return (
    <>
      <ul className="divide-y divide-border/50">
        {nonEmptyClasses(summary).map((groupClass) => (
          <li
            key={groupClass}
            className="flex items-center justify-between gap-3 px-4 py-2.5 sm:px-5"
          >
            <span className={`text-[13px] ${LEGACY_CLASS_TONE[groupClass]}`}>
              {LEGACY_CLASS_LABEL[groupClass]}
            </span>
            <span className="shrink-0 text-[13px] tabular-nums text-muted-foreground">
              {classCount(summary, groupClass)} 组
            </span>
          </li>
        ))}
      </ul>

      <div className="space-y-2 border-t border-border/50 px-4 py-3 sm:px-5">
        <div className="flex flex-wrap items-center gap-2">
          <div className="text-[11px] leading-5 text-muted-foreground">
            本次会写入 {groupsToImport(summary, importUnrecoverable)} 组
            {summary.recoverableBaselines > 0
              ? ` · 恢复 ${summary.recoverableBaselines} 处同步进度`
              : ""}
            {summary.unrecoverableBaselines > 0
              ? ` · ${summary.unrecoverableBaselines} 处进度无法恢复`
              : ""}
            {conflictLabel ? ` · ${conflictLabel}` : ""}
          </div>
          {conflictLabel ? (
            <Button
              size="sm"
              variant="ghost"
              className="h-6 px-2 text-[11px]"
              onClick={() => groupsRef.current?.locateClass("conflict")}
              aria-label="展开并定位到冲突分组"
            >
              查看
            </Button>
          ) : null}
        </div>
        {summary.baselineUnrecoverable > 0 ? (
          <label className="flex items-start gap-2 text-[11px] leading-5 text-muted-foreground">
            <Switch
              checked={importUnrecoverable}
              onCheckedChange={onToggleUnrecoverable}
              aria-label="导入历史进度不可恢复的组"
            />
            <span>
              连「历史进度不可恢复」的组一起导入：成员关系会保留，但这些组需要重新
              同步一次才能继续接力。
            </span>
          </label>
        ) : null}
        <div className="flex flex-wrap items-center gap-2">
          <Button size="sm" disabled={!canRun || applying} onClick={onApply}>
            {applying ? <Loader2 className="mr-1.5 size-3.5 animate-spin" /> : null}
            确认导入
          </Button>
          <Button size="sm" variant="outline" disabled={loading || applying} onClick={onReload}>
            重新预览
          </Button>
        </div>
      </div>

      {preview.groups.length > 0 ? (
        <LegacyPreviewGroups key={previewKey} ref={groupsRef} groups={preview.groups} />
      ) : null}
    </>
  );
}

/**
 * 「从旧版导入关联」（issue #58）。
 *
 * 一次性入口，**不会**在启动时自动写入：
 * 1. 先看检测结果（有没有旧数据、多少组多少成员）；
 * 2. 点「重新预览」拿到四类分组与计数；
 * 3. 用户确认后才执行，执行完展示回执（导入组数 / 成员数 / 跳过数 / 不可恢复数）。
 *
 * 为什么把分类摊开给用户看，而不是只给一个「一键导入」：
 * 旧版与新版的正文归一化规则不同，同步进度能不能恢复取决于**成员正文能否证明**旧基线；
 * 「历史进度不可恢复」是有损的那一类，必须让用户在动手前知道，而不是事后从
 * 「怎么不同步了」里发现。
 */
export function LegacyImportContent() {
  const [status, setStatus] = useState<LegacyLinkImportStatus | null>(null);
  const [preview, setPreview] = useState<LegacyLinkImportPreview | null>(null);
  const [report, setReport] = useState<LegacyLinkImportReport | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);
  const [applying, setApplying] = useState(false);
  const [importUnrecoverable, setImportUnrecoverable] = useState(true);
  /**
   * 预览代次：每次拿到新的预览结果就 +1，作为分组列表的 `key`。
   *
   * 「重新预览」之后折叠状态与「显示全部」必须回到默认，否则用户看到旧折叠状态会以为
   * 结果没更新（清单 Q14 的明确要求）。用 key 重挂载而不是在列表里写重置 effect：
   * 后者的依赖（`preview` 对象身份）无法区分「同一份数据重渲染」与「重新预览」。
   */
  const [previewSeq, setPreviewSeq] = useState(0);

  const loadPreview = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      const next = await api.legacyLinkImportPreview();
      setPreview(next);
      setPreviewSeq((seq) => seq + 1);
    } catch (e) {
      setError(api.asError(e));
    } finally {
      setLoading(false);
    }
  }, []);

  const loadStatus = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      const next = await api.legacyLinkImportStatus();
      setStatus(next);
      if (next.found) {
        // 检测到就顺手算好分类：这一步是只读的，不需要额外确认。
        const classification = await api.legacyLinkImportPreview();
        setPreview(classification);
        setPreviewSeq((seq) => seq + 1);
      }
    } catch (e) {
      setError(api.asError(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadStatus();
  }, [loadStatus]);

  async function apply() {
    setApplying(true);
    setError("");
    try {
      const result = await api.legacyLinkImportApply({ importUnrecoverable });
      setReport(result);
      toast.success("已从旧版导入关联", { description: reportSummaryLine(result) });
      // 导入后重新预览一次：已导入的组应当变成「已存在」。
      await loadPreview();
    } catch (e) {
      const message = api.asError(e);
      setError(message);
      toast.error("导入没有完成", { description: message });
    } finally {
      setApplying(false);
    }
  }

  return (
    <SettingsGroup id="settings-legacy-import" title="从旧版导入关联">
      <CardContent className="space-y-0 p-0">
        <div className="border-b border-border/50 px-4 py-3 text-xs leading-5 text-muted-foreground sm:px-5">
          把旧版里记录的会话关联关系（哪些账号上的哪个会话属于同一组）搬过来。
          只导入关联与可验证的同步进度，不导入旧版账号凭据、操作日志或历史任务。
        </div>

        {loading && status === null ? (
          <div className="flex items-center gap-2 px-4 py-4 text-xs text-muted-foreground sm:px-5">
            <Loader2 className="size-3.5 animate-spin" aria-hidden />
            正在检测旧版数据…
          </div>
        ) : error ? (
          <div className="px-4 py-4 text-xs leading-5 text-amber-600 sm:px-5">
            检测旧版数据失败：{error}
          </div>
        ) : status === null || !status.found ? (
          <div className="flex items-center gap-2 px-4 py-4 text-xs text-muted-foreground sm:px-5">
            <CheckCircle2 className="size-3.5" aria-hidden />
            没有发现旧版关联记录，无需导入。
          </div>
        ) : (
          <>
            <div className="space-y-1 border-b border-border/50 px-4 py-3 sm:px-5">
              <div className="text-[13px] font-medium">
                发现旧版关联记录：{status.groups} 组 / {status.members} 个成员
              </div>
              <div className="text-[11px] leading-5 text-muted-foreground">
                {status.baselineFiles} 份配对同步进度
                {status.storeVersion === null ? "" : ` · 旧版格式版本 ${status.storeVersion}`}
              </div>
              {status.pendingImport ? (
                <div className="flex items-start gap-2 text-[11px] leading-5 text-amber-600">
                  <TriangleAlert className="mt-0.5 size-3.5 shrink-0" aria-hidden />
                  上次导入没有走完（基线已落盘、主表未提交）。可以再点一次「确认导入」补齐，
                  重复的组不会写两遍。
                </div>
              ) : null}
              {status.otherNamespaces.length > 0 ? (
                <div className="text-[11px] leading-5 text-muted-foreground">
                  {status.otherNamespaces
                    .map(
                      (namespace) =>
                        `${namespace.label} 里还有 ${namespace.readable ? `${namespace.groups} 组` : "一份读不通的旧记录"}`,
                    )
                    .join("；")}
                  。这些属于其它宿主，本轮不导入。
                </div>
              ) : null}
            </div>

            {preview ? (
              <LegacyImportPreviewSection
                preview={preview}
                importUnrecoverable={importUnrecoverable}
                applying={applying}
                loading={loading}
                previewKey={previewSeq}
                onToggleUnrecoverable={setImportUnrecoverable}
                onApply={() => void apply()}
                onReload={() => void loadPreview()}
              />
            ) : (
              <div className="px-4 py-4 text-xs text-muted-foreground sm:px-5">
                {loading ? "正在计算分类…" : "还没有分类结果，点「重新预览」重试。"}
              </div>
            )}

            {report ? (
              <div className="flex items-start gap-2 border-t border-border/50 px-4 py-3 text-[11px] leading-5 text-muted-foreground sm:px-5">
                <History className="mt-0.5 size-3.5 shrink-0" aria-hidden />
                <span>
                  上一次执行：{reportSummaryLine(report)}
                  {report.importedBaselines > 0
                    ? `；写入 ${report.importedBaselines} 份配对同步进度`
                    : ""}
                  。
                </span>
              </div>
            ) : null}
          </>
        )}
      </CardContent>
    </SettingsGroup>
  );
}

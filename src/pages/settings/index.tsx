import { useEffect, useMemo, useState, type ReactElement } from "react";

import * as api from "@/lib/api";
import { cn } from "@/lib/utils";
import { AboutCard } from "./about-card";
import { AppearanceContent } from "./appearance-card";
import { ArchiveSyncContent } from "./archive-sync-card";
import { AutoCheckinCard, CheckinConfigScope } from "./auto-checkin-card";
import { AutoRotateCard } from "./auto-rotate-card";
import { AutomationSyncCard } from "./automation-sync-card";
import { CompanionContent } from "./companion-card";
import { ClientPathsCard } from "./client-paths-card";
import { CredentialContent } from "./credential-card";
import { DiagnosticsContent } from "./diagnostics-card";
import { KeepaliveCard } from "./keepalive-card";
import { LegacyImportContent } from "./legacy-import-card";
import { PendingWritesContent } from "./pending-writes-card";
import { ErrorLogContent } from "./error-log-card";
import { NotificationHistoryContent } from "./notification-history-card";
import { PermissionCheckContent } from "./permission-check-card";
import { RateLimitCard } from "./rate-limit-card";
import { RenewalRoleCard } from "./renewal-role-card";
import { RequestRhythmCard } from "./request-rhythm-card";
import { SettingsResetAllCard } from "./restore-defaults";
import { SettingsBundleContent } from "./settings-bundle-card";
import { SettingsSearch } from "./settings-search";
import { SettingsSyncContent } from "./settings-sync-card";
import { SettingsToc } from "./settings-toc";
import { StartupContent } from "./startup-card";
import { SupportedToolsCard } from "./supported-tools-card";
import { TokenHistoryCard } from "./token-history-card";
import { UpdateContent } from "./update-card";
import { SettingsMergedCard } from "./rows";
import { filterSections, groupSettingsSections, visibleSettingsSections } from "./sections";

/**
 * 页面主体的列定义。
 *
 * 有节时才铺 `[200px_1fr]` 双栏（左目录 + 右正文）。搜索无命中时 `groups` 为空、
 * 目录不渲染，若仍留着 `200px` 的第一列，正文会被自动放进那 200px 里（T05 缺陷 A2：
 * 空态提示被折成三行）。所以空态整块退回单列，正文按 `max-w-3xl` 居中。
 */
export function settingsBodyClass(hasSections: boolean): string {
  return hasSections
    ? "min-w-0 xl:grid xl:grid-cols-[200px_minmax(0,1fr)] xl:items-start xl:gap-10"
    : "min-w-0";
}

/**
 * 深链的**行级落点**（R14 T03）：`#<节 id>` → 该节里要居中的那一行所属控件 id。
 *
 * 为什么需要行级落点：`/settings#settings-keepalive` 原本只把节标题滚到顶部
 * （`SettingsToc` 的节级落点），而总览页「改频率 →」想让人看到的是**续期间隔**这一行——
 * 卡片顶部到那一行之间还隔着「后台保活状态」三行 + 「保活频率」下拉，用户落地后仍要自己找。
 *
 * 现在只登记「续期间隔」一行（规格 T03 的唯一要求）。没有 hash、或 hash 指向其它锚点时
 * 这里**一次都不滚动**：节级落点仍归 `SettingsToc` 管，两者互不抢。
 */
const DEEP_LINK_ROW_TARGETS: Readonly<Record<string, string>> = {
  "settings-keepalive": "ka-keep-idle",
};

/** 行级高亮的时长（与账号页 `?focus=` 的高亮同款 2 秒）。 */
const DEEP_LINK_HIGHLIGHT_MS = 2_000;
/** 高亮用的类名：淡底 + 主色描边，2 秒后自动摘掉。 */
const DEEP_LINK_HIGHLIGHT_CLASS = "bg-primary-soft ring-1 ring-primary/30";
/** 目标行可能还没渲染（配置是异步读的）：这段时间内反复找，超时则安静放弃。 */
const DEEP_LINK_FIND_TIMEOUT_MS = 4_000;
/** 轮询间隔：配置加载通常在 200ms 内完成，80ms 足够细。 */
const DEEP_LINK_FIND_POLL_MS = 80;

/**
 * 设置页。
 *
 * 信息架构（T05）：
 * - **四组**（通用 / 账号与同步 / 自动化 / 桌面与维护），组内顺序由 `sections.ts` 的
 *   注册表决定——页面正文不再手写一串卡片，避免「目录顺序」与「页面顺序」两处漂移；
 * - **宽屏目录**：`xl` 以上 `[200px_1fr]` 双栏 + sticky 目录（`SettingsToc`），
 *   支持 `/settings#settings-startup` 深链；
 * - **搜索**：索引来自注册表的标题 + 行标题 + 同义词，不读 DOM。
 *
 * 环境可见性（演示模式 / WebUI / 桌面）只在 `sections.ts` 的 `availability` 写一次，
 * 渲染与目录过滤共用同一份结果，不会出现「目录里有、页面上没有」。
 */
export default function SettingsPage() {
  const [query, setQuery] = useState("");
  /** 导入设置包后 +1：用它给各卡片换 key，强制重新挂载并重读配置。 */
  const [reloadKey, setReloadKey] = useState(0);

  const allSections = useMemo(() => visibleSettingsSections(), []);
  const matched = useMemo(() => filterSections(allSections, query), [allSections, query]);
  const groups = useMemo(() => groupSettingsSections(matched), [matched]);

  /**
   * 注册表 id → 卡片。用 `Record` 而不是 switch：漏写一节时这里为 undefined，
   * `sections.test.ts` 会断言「每个注册节都有渲染器」，不会静默渲染出一片空白。
   *
   * 合并卡的键是合并后的节 id，值里按 `segments` 顺序拼出各段内容——
   * 段标题由 `SettingsMergedCard` 统一渲染，所以这里只给内容组件。
   */
  const renderers = useMemo<Record<string, () => ReactElement>>(
    () => ({
      "settings-tools": () => <SupportedToolsCard />,
      // issue #74 / T12：四类客户端的安装位置。行级锚点由卡片自己渲染
      // （`client-paths-<slot>`），账号页「打开失败 → 选择安装位置」直接落到那一行。
      "settings-client-paths": () => <ClientPathsCard />,
      "settings-account-sync": () => (
        <SettingsMergedCard
          id="settings-account-sync"
          title="切号与同步"
          sections={[
            { id: "settings-archive-sync", title: "", children: <ArchiveSyncContent /> },
            { id: "settings-sync", title: "", children: <SettingsSyncContent /> },
          ]}
        />
      ),
      "settings-automation-sync": () => <AutomationSyncCard />,
      // 凭据与权限合并：两者都在回答「能不能读到（并解密）账号数据」。
      "settings-credential-permission": () => (
        <SettingsMergedCard
          id="settings-credential-permission"
          title="凭据与权限"
          sections={[
            { id: "settings-credential", title: "", children: <CredentialContent /> },
            { id: "settings-permission", title: "", children: <PermissionCheckContent /> },
          ]}
        />
      ),
      // T08/T09/T10：本机是唯一续期主机还是只读副机（设备级角色，不是账号所有权）。
      "settings-renewal-role": () => <RenewalRoleCard />,
      "settings-auto-checkin": () => <AutoCheckinCard />,
      // 保活与续期：Q2 从「自动签到」卡拆出的独立卡。两张卡**必须**共用同一个
      // `CheckinConfigScope` 提供的 autosave（整份配置写回，两个实例会互相覆盖）。
      "settings-keepalive": () => <KeepaliveCard />,
      "settings-auto-rotate": () => <AutoRotateCard />,
      "settings-rate-limit": () => <RateLimitCard />,
      // R14 T24：五项「请求节奏」偏好独立成节（从「外观与交互」迁出，非合并卡）。
      "settings-request-rhythm": () => <RequestRhythmCard />,
      "settings-desktop-behavior": () => (
        <SettingsMergedCard
          id="settings-desktop-behavior"
          title="外观与交互"
          sections={[
            { id: "settings-appearance", title: "", children: <AppearanceContent /> },
            { id: "settings-companion", title: "", children: <CompanionContent /> },
            { id: "settings-startup", title: "", children: <StartupContent /> },
          ]}
        />
      ),
      "settings-logs": () => (
        <SettingsMergedCard
          id="settings-logs"
          title="日志与历史"
          sections={[
            { id: "settings-notifications", title: "", children: <NotificationHistoryContent /> },
            { id: "settings-error-log", title: "", children: <ErrorLogContent /> },
          ]}
        />
      ),
      "settings-token-history": () => <TokenHistoryCard />,
      // issue #58：旧版关联的一次性迁移入口（有损分类必须在动手前看清楚）。
      "settings-legacy-import": () => <LegacyImportContent />,
      // Q22 全局恢复：成功后 `reloadKey + 1` 重挂各配置卡（它们只在挂载时读一次配置）。
      "settings-reset-all": () => <SettingsResetAllCard onRestored={() => setReloadKey((current) => current + 1)} />,
      "settings-repair": () => (
        <SettingsMergedCard
          id="settings-repair"
          title="诊断与修复"
          sections={[
            { id: "settings-diagnostics", title: "", children: <DiagnosticsContent /> },
            { id: "settings-pending-writes", title: "", children: <PendingWritesContent /> },
          ]}
        />
      ),
      "settings-update-bundle": () => (
        <SettingsMergedCard
          id="settings-update-bundle"
          title="更新与设置包"
          sections={[
            { id: "settings-updates", title: "", children: <UpdateContent /> },
            {
              id: "settings-bundle",
              title: "",
              children: <SettingsBundleContent onImported={() => setReloadKey((current) => current + 1)} />,
            },
          ]}
        />
      ),
      "settings-about": () => <AboutCard />,
    }),
    [],
  );

  /** 网页版（非演示）缺少桌面专属能力：页头写一行说明，避免用户找不到入口以为是缺陷。 */
  const webuiLimited = api.isWebui() && !api.isDemoMode();

  /**
   * 深链的**行级**落点（T03）：把「续期间隔」滚到视口中间并高亮 2 秒，**不改任何配置**。
   *
   * 时序：`SettingsToc` 的节级深链先在同一帧把节标题滚到顶部（`scrollIntoView({block:'start'})`），
   * 本 effect 的 `requestAnimationFrame` 排在它之后，因此行级落点覆盖节级落点；等控件出现
   * （配置异步加载，卡片在此期间只渲染「加载配置中…」）后再滚，最多等 4 秒。
   *
   * 只在挂载时读一次 hash：之后用户点目录或手动滚动不该被拽回来。
   */
  useEffect(() => {
    if (typeof window === "undefined") return;
    const anchor = window.location.hash.replace(/^#/, "").split("?")[0];
    const controlId = DEEP_LINK_ROW_TARGETS[anchor];
    if (!controlId) return;

    let cancelled = false;
    let findTimer = 0;
    let highlightTimer = 0;
    const deadline = Date.now() + DEEP_LINK_FIND_TIMEOUT_MS;
    /** 设置行的外层容器：控件 → 控件包裹 → 行（`rows.tsx` 的 `SettingsRow`）。 */
    const findRow = (): HTMLElement | null => {
      const control = document.getElementById(controlId);
      return control?.closest<HTMLElement>("div.mx-4") ?? control?.parentElement ?? null;
    };

    const place = () => {
      if (cancelled) return;
      const row = findRow();
      if (!row) {
        if (Date.now() < deadline) findTimer = window.setTimeout(place, DEEP_LINK_FIND_POLL_MS);
        return;
      }
      row.scrollIntoView({ block: "center" });
      row.classList.add(...DEEP_LINK_HIGHLIGHT_CLASS.split(" "));
      row.setAttribute("data-settings-deeplink-highlight", "true");
      highlightTimer = window.setTimeout(() => {
        row.classList.remove(...DEEP_LINK_HIGHLIGHT_CLASS.split(" "));
        row.removeAttribute("data-settings-deeplink-highlight");
      }, DEEP_LINK_HIGHLIGHT_MS);
    };

    const frame = window.requestAnimationFrame(place);

    return () => {
      cancelled = true;
      window.cancelAnimationFrame(frame);
      window.clearTimeout(findTimer);
      window.clearTimeout(highlightTimer);
    };
  }, []);

  return (
    /*
     * `CheckinConfigScope`：「自动签到」与「保活与续期」两卡共用一份配置控制器。
     * 提升到页面主体而不是各自持有，是因为 `saveAutoCheckinConfig` 是整份配置写回，
     * 两个 autosave 实例各持旧快照会互相覆盖（详见 `auto-checkin-card.tsx` 的注释）。
     * 它只提供状态，不改变渲染结构——每张卡的锚点与顺序仍由注册表决定。
     */
    <CheckinConfigScope>
      <div className="mx-auto min-w-0 w-full max-w-5xl px-4 py-6 sm:px-6 sm:py-8">
        <header className="mb-8 flex flex-col gap-4 sm:mb-10 sm:flex-row sm:items-start sm:justify-between">
          <div className="min-w-0">
            <h1 className="text-2xl font-semibold tracking-tight">设置</h1>
            <p className="mt-2 text-sm leading-6 text-muted-foreground">
              自动化、账号同步、桌面行为与本机维护的配置都在这里。
            </p>
            {webuiLimited ? (
              <p className="mt-2 rounded-lg border border-border/60 bg-muted/30 px-3 py-2 text-xs leading-5 text-muted-foreground">
                会话悬浮窗、开机自启和自动更新由桌面端提供。服务进程常驻时，后台保活、自动签到、派猫猫旅行和自动轮换可无人值守运行。
              </p>
            ) : null}
          </div>
          <SettingsSearch
            value={query}
            onChange={setQuery}
            matched={matched.length}
            total={allSections.length}
          />
        </header>

        <div className={settingsBodyClass(groups.length > 0)}>
          {groups.length > 0 ? (
            <SettingsToc groups={groups} className="hidden xl:block" />
          ) : null}

          <div className={cn("min-w-0 max-w-3xl space-y-10", groups.length === 0 && "mx-auto")}>
            {groups.length === 0 ? (
              <div className="rounded-xl border border-border/60 bg-muted/25 px-4 py-6 text-center text-sm text-muted-foreground">
                没有匹配的设置项。换个词，或清空搜索查看全部。
              </div>
            ) : (
              groups.map(({ group, sections }) => (
                <section
                  key={group.id}
                  aria-labelledby={`settings-group-${group.id}`}
                  className="min-w-0 space-y-6"
                >
                  <h2
                    id={`settings-group-${group.id}`}
                    className="px-1 text-[11px] font-medium uppercase tracking-wide text-muted-foreground/70"
                  >
                    {group.title}
                  </h2>
                  <div className="space-y-9">
                    {sections.map((section) => {
                      const render = renderers[section.id];
                      if (!render) return null;
                      return (
                        <div key={`${section.id}-${reloadKey}`} className="min-w-0">
                          {render()}
                        </div>
                      );
                    })}
                  </div>
                </section>
              ))
            )}
          </div>
        </div>
      </div>
    </CheckinConfigScope>
  );
}

import { lazy, Suspense, useEffect, useState } from "react";
import { BrowserRouter, HashRouter, Navigate, NavLink, Outlet, Route, Routes } from "react-router-dom";
import { Database, LayoutGrid, Link2, Loader2, MessagesSquare, Settings, Sparkles, TriangleAlert, User, X } from "lucide-react";

import { cn } from "@/lib/utils";
import * as api from "@/lib/api";
// 路由级分包：统计页带图表库（recharts 约 380 KB），不该跟着首屏加载。
const AccountsPage = lazy(() => import("@/pages/accounts"));
// 账号总览（Q29）：一张表覆盖全部账号的四组只读指标，与账号页共用 store，单独分包。
const OverviewPage = lazy(() => import("@/pages/overview"));
const SessionsPage = lazy(() => import("@/pages/sessions"));
const CreditStatsPage = lazy(() => import("@/pages/credit-stats"));
const TokenStatsPage = lazy(() => import("@/pages/token-stats"));
const SettingsPage = lazy(() => import("@/pages/settings"));
const StoragePage = lazy(() => import("@/pages/storage"));
import { AppIconMark } from "@/components/product-marks";
import { LegacyImportNotice } from "@/components/legacy-import-notice";
import { UncleanExitBanner } from "@/components/unclean-exit-banner";
import { Badge } from "@/components/ui/badge";
import { Toaster } from "@/components/ui/sonner";
import { TooltipProvider } from "@/components/ui/tooltip";
import { UpdateCenter } from "@/components/app-shell/update-center";
import { UpdateHost } from "@/components/update-host";
import { demoModeEnabled, pagesDemoHostingEnabled } from "@/lib/demo-mode";
import { useSessionsNavEnabled } from "@/lib/nav-prefs";
import {
  degradedNoticeMessage,
  dismissDegradedNotice,
  isDegradedNoticeDismissed,
  readWebviewSupport,
  shouldShowDegradedNotice,
  webviewVersionToken,
} from "@/lib/webview-support";
import { useCreditAutoRefresh } from "@/hooks/use-credit-auto-refresh";
import { useNavigateSettingsFromTray } from "@/hooks/use-navigate-settings";
import { useRotateDeferredNotice } from "@/hooks/use-rotate-deferred-notice";
import { useStatsWarmup } from "@/hooks/use-stats-warmup";
import { useStorageWarmup } from "@/hooks/use-storage-warmup";
import { useWorkbuddyStatusRefresh } from "@/hooks/use-workbuddy-status-refresh";
import { useAccountsStore } from "@/stores/accounts";

/**
 * 侧栏导航项的选中态：主色淡底 + 主色文字，图标单独走 `--primary`。
 * 6 个 NavLink 共用一份定义，避免「只改第一个」的漂移；不要再用 `bg-foreground/[0.06]` 灰块。
 */
function sidebarNavItemClass(isActive: boolean): string {
  return cn(
    // `max-sm:*`（<640px，只可能出现在手机浏览器的 WebUI 里；桌面窗口最小 720px）：
    // 侧栏收成 56px 图标栏，导航项居中、去掉左右内边距，文案由 `sr-only` 保留可访问性。
    "flex items-center gap-2.5 rounded-lg px-3 py-2.5 text-sm outline-none transition-colors focus-visible:ring-2 focus-visible:ring-sidebar-ring/50 max-sm:justify-center max-sm:px-0",
    isActive
      ? "bg-primary-soft font-medium text-primary-soft-foreground [&>svg]:text-primary"
      : "text-muted-foreground hover:bg-primary-soft/60 hover:text-foreground",
  );
}

/**
 * R5-17：WebKit 能力「能用但不完整」（`degraded`，15.4–16.3 缺 `color-mix()` / `@property`）
 * 时在应用顶部渲染一条**可关闭**的提醒条。
 *
 * - `ok`（例如 Windows 的 WebView2）返回 `null`：既有布局零变化，启动无任何提示；
 * - `blocked` 由 `index.html` 的整页提示 + `main.tsx` 的不挂载兜住，这里不再参与；
 * - 关闭状态写 localStorage，键含检测到的 WebKit 版本（见清单 §2.2）：升级 Safari 后
 *   版本变化会再提示一次，不写死一个全局「已关闭」。
 * - 提醒条用项目自身样式（15.4+ 样式正常），不需要内联。
 */
function WebviewDegradedNotice({ insetForTitleBar }: { insetForTitleBar: boolean }) {
  const versionToken =
    typeof navigator === "undefined" ? "unknown" : webviewVersionToken(navigator.userAgent);
  const [visible, setVisible] = useState(() => {
    if (typeof window === "undefined") return false;
    if (!shouldShowDegradedNotice(readWebviewSupport())) return false;
    return !isDegradedNoticeDismissed(versionToken);
  });

  if (!visible) return null;

  return (
    <div
      data-webview-degraded="true"
      role="status"
      // macOS 统一标题栏时顶部 32px 是固定拖拽区（fixed z-50），提醒条下移避免被盖住。
      className={cn(
        "flex shrink-0 items-start gap-2 border-b border-warning-border bg-warning-soft px-4 py-1.5 text-[11px] leading-5 text-warning",
        insetForTitleBar && "mt-8",
      )}
    >
      <TriangleAlert className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
      <p className="min-w-0 flex-1">{degradedNoticeMessage(navigator.userAgent)}</p>
      <button
        type="button"
        aria-label="关闭此提醒"
        className="-mr-1 shrink-0 rounded-md p-1 text-warning transition-colors hover:bg-foreground/[0.06] focus-visible:ring-2 focus-visible:ring-warning-border focus-visible:outline-none"
        onClick={() => {
          dismissDegradedNotice(versionToken);
          setVisible(false);
        }}
      >
        <X className="size-3.5" aria-hidden="true" />
      </button>
    </div>
  );
}

function Layout() {
  const running = useAccountsStore((s) => s.status?.running);
  const hasUnifiedTitleBar =
    api.isDesktop() && typeof navigator !== "undefined" && navigator.userAgent.includes("Macintosh");
  const sessionsNavEnabled = useSessionsNavEnabled();
  /** 沙箱信息：`null` = 加载中（不渲染角标，避免先闪出再消失）。 */
  const [devEnv, setDevEnv] = useState<{ sandboxed: boolean; home: string; realHome: string } | null>(
    null,
  );
  useCreditAutoRefresh();
  useWorkbuddyStatusRefresh();
  useRotateDeferredNotice();
  // 启动预热：空闲时先把账号 / 积分 / Token 统计备好，进统计页直接渲染（一次会话只跑一次）。
  useStatsWarmup();
  // 存储总览预热排在统计之后（统计优先），只预热总览；会话资产由存储页按需加载。
  useStorageWarmup();

  // 沙箱角标只查一次：环境变量在进程生命周期内不变，无需轮询。
  useEffect(() => {
    let cancelled = false;
    api
      .getDevEnvironment()
      .then((info) => {
        if (!cancelled) setDevEnv(info);
      })
      .catch(() => {
        // 兜底同 api 层的降级：读不到就按非沙箱渲染，不影响主界面。
        if (!cancelled) setDevEnv({ sandboxed: false, home: "", realHome: "" });
      });
    return () => {
      cancelled = true;
    };
  }, []);

  return (
    // R5-17：外层改成纵向容器，只为在 App 顶部放一条降级提醒条。
    // 提醒条在 `ok` 档位返回 null，此时外层只剩一个 flex-1 子元素，高度与布局与原来完全一致。
    <div className="flex h-screen min-h-0 flex-col overflow-hidden bg-background">
      <WebviewDegradedNotice insetForTitleBar={hasUnifiedTitleBar} />
      {/* 旧版关联数据的一次性提示（issue #58）：只读检测、可「稍后再看」，绝不自动写入。 */}
      <LegacyImportNotice insetForTitleBar={hasUnifiedTitleBar} />
      {/* 上次异常退出横幅（ISS-06）：订阅启动事件，可关闭；不自动重放写入。 */}
      <UncleanExitBanner insetForTitleBar={hasUnifiedTitleBar} />
      <div className="flex min-h-0 flex-1 overflow-hidden">
        {hasUnifiedTitleBar ? (
          <div
            data-tauri-drag-region
            className="fixed inset-x-0 top-0 z-50 h-8"
            aria-hidden="true"
          />
        ) : null}
        <aside
          className={cn(
            "flex min-h-0 w-[220px] shrink-0 flex-col border-r border-sidebar-border bg-sidebar px-3 pb-4",
            /*
              窄屏（<640px，手机浏览器里的 WebUI）：220px 固定侧栏会把内容区压到 155px，
              账号页工具栏与续期面板无论怎么改都会横向溢出（实测 375px 视口下内容区
              `155px`、续期/刷新按钮右边界 396/445 全部跑到视口外）。这里收成 56px 图标栏，
              内容区回到 319px，工具栏与面板才谈得上「不溢出」。
              桌面窗口 `minWidth: 720`，永远落在 `sm` 以上，外观零变化。
            */
            "max-sm:w-14 max-sm:px-1.5",
            hasUnifiedTitleBar ? "pt-20" : "pt-4",
          )}
        >
          <div className="flex items-center gap-2.5 px-1 pb-5 max-sm:justify-center max-sm:px-0">
            <AppIconMark size={36} className="drop-shadow-sm" />
            <div className="min-w-0 max-sm:hidden">
              <div className="flex items-center gap-1.5">
                <div
                  className="truncate text-[15px] leading-5 tracking-[-0.02em] text-sidebar-foreground/90"
                  style={{
                    fontFamily: '"Bricolage Grotesque Variable", "SF Pro Display", ui-sans-serif, sans-serif',
                    fontWeight: 640,
                  }}
                >
                  WorkBuddy Shift
                </div>
                {/* dev 构建被 WB_SHIFT_HOME 重定向时标记沙箱：数据全部来自沙箱副本，
                    必须和正式版一眼可分。警告赭黄刻意避开「演示模式」的绿色。 */}
                {devEnv?.sandboxed && (
                  <Badge
                    variant="secondary"
                    title={`开发沙箱：${devEnv.home}（真实数据：${devEnv.realHome}）`}
                    className="h-5 shrink-0 border border-warning-border bg-warning-soft px-1.5 text-[10px] text-warning shadow-none"
                  >
                    沙箱
                  </Badge>
                )}
              </div>
              {demoModeEnabled && (
                <Badge variant="secondary" className="mt-1 h-5 border-0 px-1.5 text-[10px] text-sidebar-foreground/60 shadow-none">
                  演示模式
                </Badge>
              )}
            </div>
          </div>
          <nav className="flex min-h-0 flex-1 flex-col gap-0.5" aria-label="主导航">
            <NavLink
              to="/"
              end
              title="账号管理"
              className={({ isActive }) => sidebarNavItemClass(isActive)}
            >
              <User className="size-4" />
              <span className="max-sm:sr-only">账号管理</span>
            </NavLink>
            {/*
              账号总览（Q29）：紧跟在「账号管理」之后——两者是同一份账号库的两种视图
              （卡片逐张看 / 表格横向比），放在一起才符合「先账号、再总览」的扫读顺序。
            */}
            <NavLink
              to="/overview"
              title="账号总览"
              className={({ isActive }) => sidebarNavItemClass(isActive)}
            >
              <LayoutGrid className="size-4" />
              <span className="max-sm:sr-only">账号总览</span>
            </NavLink>
            {sessionsNavEnabled && (
              <NavLink
                to="/sessions"
                title="关联会话"
                className={({ isActive }) =>
                  cn(
                    "flex items-center gap-2.5 rounded-lg px-3 py-2.5 text-sm outline-none transition-colors focus-visible:ring-2 focus-visible:ring-sidebar-ring/50 max-sm:justify-center max-sm:px-0",
                    isActive
                      ? "bg-foreground/[0.06] font-medium text-foreground"
                      : "text-muted-foreground hover:bg-foreground/[0.04] hover:text-foreground",
                  )
                }
              >
                <Link2 className="size-4" />
                <span className="max-sm:sr-only">关联会话</span>
              </NavLink>
            )}
            <NavLink to="/token-stats" title="Token 统计" className={({ isActive }) => sidebarNavItemClass(isActive)}><MessagesSquare className="size-4" /><span className="max-sm:sr-only">Token 统计</span></NavLink>
            <NavLink
              to="/credit-stats"
              title="积分统计"
              className={({ isActive }) => sidebarNavItemClass(isActive)}
            >
              <Sparkles className="size-4" />
              <span className="max-sm:sr-only">积分统计</span>
            </NavLink>
            <NavLink
              to="/storage"
              title="存储管理"
              className={({ isActive }) => sidebarNavItemClass(isActive)}
            >
              <Database className="size-4" />
              <span className="max-sm:sr-only">存储管理</span>
            </NavLink>
            <NavLink
              to="/settings"
              title="设置"
              className={({ isActive }) => sidebarNavItemClass(isActive)}
            >
              <Settings className="size-4" />
              <span className="max-sm:sr-only">设置</span>
            </NavLink>
          </nav>
          {api.isWebui() && !demoModeEnabled ? null : <UpdateCenter running={running} />}
        </aside>
        <main
          className={cn(
            "min-w-0 flex-1 overflow-y-auto bg-background overscroll-contain",
            hasUnifiedTitleBar && "pt-16 [&>div]:pt-4",
          )}
        >
          <Outlet />
        </main>
        {/* 更新宿主：右下角「发现新版本」卡片 + 全局更新弹窗（与托盘同一状态机）。 */}
        <UpdateHost />
      </div>
    </div>
  );
}

/**
 * 托盘「跳到设置某一节」的**根部常驻挂载点**（R10-04）。
 *
 * 放在 `Router` 内部、`Routes` 之外：它只订阅事件，不渲染任何界面，所以任何路由下
 * 都挂载着、也不会因换页被卸载。`useNavigate` 又必须是 `Router` 的后代，因此不能挪到
 * `App` 的返回值外层。
 */
function TrayNavigationHost() {
  useNavigateSettingsFromTray();
  return null;
}

/** 路由分包后的占位：只占内容区，侧边栏与顶栏保持不动。 */
function RouteFallback() {
  return (
    <div className="flex h-64 items-center justify-center text-muted-foreground" role="status" aria-live="polite">
      <Loader2 className="size-5 animate-spin" />
      <span className="sr-only">加载中</span>
    </div>
  );
}

export default function App() {
  const Router = pagesDemoHostingEnabled ? HashRouter : BrowserRouter;

  return (
    <TooltipProvider delayDuration={250}>
      <Router>
        {/* 托盘 → 设置节：与路由并列的常驻监听，任何页面都能收到。 */}
        <TrayNavigationHost />
        <Suspense fallback={<RouteFallback />}>
          <Routes>
          <Route element={<Layout />}>
            <Route path="/" element={<AccountsPage />} />
            <Route path="/overview" element={<OverviewPage />} />
            <Route path="/sessions" element={<SessionsPage />} />
            <Route path="/credit-stats" element={<CreditStatsPage />} />
            <Route path="/token-stats" element={<TokenStatsPage />} />
            <Route path="/storage" element={<StoragePage />} />
            <Route path="/settings" element={<SettingsPage />} />
            <Route path="*" element={<Navigate to="/" replace />} />
          </Route>
          </Routes>
        </Suspense>
        <Toaster />
      </Router>
    </TooltipProvider>
  );
}

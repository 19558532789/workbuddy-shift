import { ArrowUp, Loader2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";

import { StatusDot } from "@/components/product-marks";
import { openUpdateDialog } from "@/components/update-host";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import * as api from "@/lib/api";
import { demoModeEnabled } from "@/lib/demo-mode";
import {
  createUpdateCheckController,
  type UpdateCheckController,
  type UpdateCheckOutcome,
} from "@/lib/update";
import { useUpdateState } from "@/hooks/use-update-state";
import { useAccountsStore } from "@/stores/accounts";

import { CompanionDemoFooter } from "./companion-demo-footer";
import { CompanionFooter } from "./companion-footer";

export function UpdateCenter({ running }: { running: boolean | undefined }) {
  const version = useAccountsStore((s) => s.status?.version);
  const snapshot = useUpdateState();
  // 浏览器（webui）装不了桌面更新包：点了只会弹「浏览器 webui 模式不能直接安装桌面更新包」
  // （见 lib/api/update.ts 的 UPDATE_UNSUPPORTED_MESSAGE）。因此这一态下版本号保持纯文本，
  // 位置与字号不变，只去掉点击入口。
  const webui = api.isWebui();
  const showCompanion = api.isDesktop() && !demoModeEnabled;
  // 演示模式只提供只读演示浮层，不渲染正式版的悬浮窗开关。
  const showCompanionDemo = demoModeEnabled;

  // 阶段由 Rust 更新服务经 `update-state` 推送（托盘同源），前端不再轮询检查。
  // 已知目标版本时，检查中 / 失败也要保留入口，与托盘「升级到 vX / 点击重试」对齐。
  const hasKnownTarget = Boolean(snapshot.latest);
  const hasUpdate =
    snapshot.phase === "available" ||
    snapshot.phase === "downloading" ||
    snapshot.phase === "readyToRestart" ||
    (hasKnownTarget && (snapshot.phase === "error" || snapshot.phase === "checking"));
  const updateHint =
    snapshot.phase === "downloading"
      ? snapshot.percent === null
        ? "正在下载更新…"
        : `正在下载更新 ${snapshot.percent}%`
      : snapshot.phase === "readyToRestart"
        ? "重启以完成升级"
        : snapshot.phase === "error"
          ? "更新失败，点击重试"
          : snapshot.phase === "checking"
            ? "正在检查…"
            : "更新";

  /**
   * 手动检查更新（点版本号触发）的占用状态。
   *
   * 此前只有**已经发现新版本**时才出现箭头按钮，没更新时版本号是纯文本——用户想主动
   * 确认「是不是最新版」没有任何入口，只能去设置页翻（2026-12-01 用户反馈）。
   *
   * 请求去重与「超时兜底」都在 {@link createUpdateCheckController} 里：Rust 迟迟不推结果时，
   * 版本号不能永久禁用 + 一直转圈（20s 后解除占用并给一句可读提示）。
   */
  const [checkBusy, setCheckBusy] = useState(false);
  const controllerRef = useRef<UpdateCheckController | null>(null);
  /** 结论里要报「当前 vX」：控制器只在挂载时创建一次，不能闭包住首帧的版本号。 */
  const versionRef = useRef(version);
  versionRef.current = version;

  useEffect(() => {
    const controller = createUpdateCheckController({
      // 复用与设置页同一个后端命令：`checkUpdate(force = true)` 走「强制重查、不读缓存」。
      // 结果由 Rust 经 `update-state` 推给本组件（它自己不改本地快照）。
      check: () => api.checkUpdate(undefined, true),
      onBusyChange: setCheckBusy,
      onOutcome: (outcome: UpdateCheckOutcome) => {
        switch (outcome.kind) {
          case "hasUpdate":
            // 新版本信息由 Rust 事件推给 useUpdateState，这里只负责把用户带进升级流程。
            openUpdateDialog();
            return;
          case "upToDate":
            toast.success("已是最新版本", {
              description: `当前 v${versionRef.current || "?"}`,
            });
            return;
          case "busy":
            // BUSY 是「有任务在跑」而非失败：用 info，不吓用户（与设置页同一判据）。
            toast.info("检查更新失败", { description: outcome.description });
            return;
          case "timeout":
            // 兜底提示：请求可能仍在后台跑，Rust 跑完仍会推送真实阶段。
            toast.warning("检查更新超时", { description: outcome.description });
            return;
          case "failed":
            toast.error("检查更新失败", {
              description: outcome.description ?? api.asError(outcome.error),
            });
            return;
        }
      },
    });
    controllerRef.current = controller;
    return () => {
      // 卸载必须清掉兜底定时器，否则回调会在组件消失后 setState。
      controller.dispose();
      controllerRef.current = null;
    };
  }, []);

  /**
   * 后端「检查中」也计入占用（与托盘同一真相源），但它的结束信号完全靠后端推送：
   * 交给控制器统一兜底，避免后端卡住时版本号永久禁用。
   */
  useEffect(() => {
    controllerRef.current?.reportExternalChecking(snapshot.phase === "checking");
  }, [snapshot.phase]);

  /** 点版本号：已有新版本 / 正在下载时直接进升级弹窗，否则发起一次强制检查。 */
  function checkNow(): void {
    if (hasUpdate) {
      openUpdateDialog();
      return;
    }
    controllerRef.current?.run();
  }

  const versionText = `v${version || "?"}`;
  const versionTitle = checkBusy
    ? "正在检查更新…"
    : hasUpdate
      ? updateHint
      : "点击检查更新";

  return (
    <section className="mt-auto border-t border-sidebar-border px-2 pt-3 text-xs">
      <div className="flex items-center gap-2 text-[13px] text-sidebar-foreground">
        {showCompanion ? <CompanionFooter /> : showCompanionDemo ? <CompanionDemoFooter /> : (
          <>
            <StatusDot on={Boolean(running)} />
            <span className="min-w-0 flex-1 truncate">WorkBuddy</span>
          </>
        )}
        <div className="ml-auto flex shrink-0 items-center gap-1.5">
          {webui ? (
            <span className="text-sidebar-foreground/50">{versionText}</span>
          ) : (
            /*
              版本号本身就是检查更新的入口：`-mx-1 px-1` 把点击热区横向补到文字外缘，
              不改变视觉位置，但避免「必须精确点到数字上」。
            */
            <button
              type="button"
              onClick={checkNow}
              disabled={checkBusy}
              aria-label={versionTitle}
              title={versionTitle}
              className="-mx-1 cursor-pointer rounded px-1 text-sidebar-foreground/50 transition-colors hover:bg-sidebar-accent/60 hover:text-sidebar-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sidebar-ring disabled:cursor-default disabled:hover:bg-transparent disabled:hover:text-sidebar-foreground/50"
            >
              {checkBusy ? (
                <span className="inline-flex items-center gap-1">
                  <Loader2 className="size-3 animate-spin" aria-hidden="true" />
                  {versionText}
                </span>
              ) : (
                versionText
              )}
            </button>
          )}
          {hasUpdate && (
            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  type="button"
                  size="icon"
                  className="size-5 rounded-full p-0"
                  aria-label={updateHint}
                  onClick={() => openUpdateDialog()}
                >
                  {snapshot.phase === "downloading" ? (
                    <Loader2 className="size-3 animate-spin" strokeWidth={2.5} aria-hidden="true" />
                  ) : (
                    <ArrowUp className="size-3" strokeWidth={2.5} aria-hidden="true" />
                  )}
                </Button>
              </TooltipTrigger>
              <TooltipContent side="top">{updateHint}</TooltipContent>
            </Tooltip>
          )}
        </div>
      </div>
    </section>
  );
}

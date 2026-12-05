import type { ReactNode } from "react";

import {
  CodeBuddyAiIdeMark,
  CodeBuddyCnIdeMark,
  CodeBuddyMark,
  JetbrainsMark,
  VscodeExtMark,
  WorkBuddyAiMark,
  WorkBuddyMark,
} from "@/components/product-marks";
import { useSupportedTools, workbuddyEntryEnabled } from "@/lib/supported-tools";
import type { AppStatus, OpenClientKind, WbVariant } from "@/lib/types";
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from "@/components/ui/tooltip";
import { variantAppName, variantCodebuddyIdeName, variantUsesIntlCodebuddyIde } from "@/lib/variant";
import type { ClientStatusSnapshot } from "@/stores/accounts";
import { workbuddyStatusInstalled } from "./hooks/use-client-open";

interface ToolStatusMarksProps {
  variant: WbVariant;
  enabledTools: ReturnType<typeof useSupportedTools>;
  status: AppStatus | null;
  clientStatus: ClientStatusSnapshot;
  workbuddyCurrentName: string;
  /** 点击已安装的客户端：运行中聚焦到前台、未运行启动、CLI 打开终端。 */
  onOpenClient: (kind: OpenClientKind) => void;
  /** 正在打开 / 聚焦的图标集合；每个图标只按自己是否在集合里禁用，其余仍可点。 */
  openingKinds: ReadonlySet<OpenClientKind>;
  /** 点击未安装的客户端：只重新探测，不启动。 */
  onRefreshClient: (kind: OpenClientKind) => void;
}

interface StatusButtonProps {
  active: boolean;
  opening: boolean;
  disabled: boolean;
  label: string;
  onActivate: () => void;
  children: ReactNode;
}

/**
 * 单个可点击状态图标：保留原 `group` + 绝对定位 tooltip 结构，把 `span` 换成 `button`。
 *
 * 任务书要求「busy 时只禁用当前图标，不整块灰」：`disabled` 只由**自己**是否在
 * `openingKinds` 里决定；`opening` 只让当前图标变淡（`opacity-60`），不改变布局。
 */
function StatusButton({ active, opening, disabled, label, onActivate, children }: StatusButtonProps) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <button
          type="button"
          aria-label={label}
          disabled={disabled}
          onClick={onActivate}
          className="inline-flex cursor-pointer rounded-[22%] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background disabled:cursor-not-allowed"
        >
          <span
            className={[
              "inline-flex rounded-[22%] p-[2px]",
              active ? "bg-primary/70 shadow-sm shadow-primary/15" : "bg-muted-foreground/30",
              opening ? "opacity-60" : "",
            ]
              .filter(Boolean)
              .join(" ")}
          >
            {children}
          </span>
        </button>
      </TooltipTrigger>
      <TooltipContent side="bottom" className="max-w-[22rem]">
        {label}
      </TooltipContent>
    </Tooltip>
  );
}

/**
 * 点击路由：已安装 → 打开 / 聚焦；未安装 → 只重新探测（不启动）。
 *
 * 抽成纯函数，便于在无 DOM 的 Vitest 环境里直接断言回调走向（见 `tool-status.test.tsx`）。
 */
export function activateClient(
  kind: OpenClientKind,
  installed: boolean,
  handlers: {
    onOpenClient: (kind: OpenClientKind) => void;
    onRefreshClient: (kind: OpenClientKind) => void;
  },
): void {
  if (installed) handlers.onOpenClient(kind);
  else handlers.onRefreshClient(kind);
}

/**
 * 页头右侧的五个工具状态标记：图标 + hover 卡片（是否运行 / 当前账号）。
 *
 * 前三个（WorkBuddy、CodeBuddy IDE、CodeBuddy CLI）可点击操作：运行中聚焦、未运行启动、
 * 未安装只重新检测（R9-10）。VS Code / JetBrains 保持只读 `span`，不可点击。
 *
 * WorkBuddy 那一枚按当前档位取开关（国内版 / 国际版是独立开关，见
 * `workbuddyEntryEnabled`）；其余四枚按客户端取。
 */
export function ToolStatusMarks({
  variant,
  enabledTools,
  status,
  clientStatus,
  workbuddyCurrentName,
  onOpenClient,
  openingKinds,
  onRefreshClient,
}: ToolStatusMarksProps) {
  const { codebuddyCli, codebuddyCnIde, vscodeExt, jetbrains } = clientStatus;
  const appName = variantAppName(variant);
  const ideName = variantCodebuddyIdeName(variant);

  const codebuddyCurrentName = codebuddyCli?.configured
    ? codebuddyCli.activeAccountName || "未检测到"
    : "尚未接入";
  const cnIdeCurrentName = codebuddyCnIde?.installed
    ? codebuddyCnIde.activeAccountName || "未检测到"
    : "未安装";
  const vscodeExtCurrentName = vscodeExt?.installed
    ? vscodeExt.activeAccountName || "未检测到"
    : "未接入";
  const jetbrainsCurrentName = jetbrains?.installed
    ? jetbrains.activeAccountName || "未检测到"
    : "未接入";

  // 「是否安装」判定：WorkBuddy 优先用后端新加的 `installed`（一次 stat，issue #73 / T14），
  // 旧后端不返回该字段时回退到「appPath 非空」；IDE 用 installed，CLI 也用 installed
  // （缺省 undefined → 视为未检测到，只重检不启动）。
  const workbuddyInstalled = workbuddyStatusInstalled(status);
  const workbuddyRunning = Boolean(status?.running);
  const ideInstalled = Boolean(codebuddyCnIde?.installed);
  const ideRunning = Boolean(codebuddyCnIde?.running);
  const cliInstalled = codebuddyCli?.installed === true;
  const cliConfigured = Boolean(codebuddyCli?.configured);

  const workbuddyLabel = !workbuddyInstalled
    ? `未检测到 ${appName} · 点击重新检测`
    : workbuddyRunning
      ? `${appName}：运行中 · 点击切换到前台 · 当前账号：${workbuddyCurrentName}`
      : `${appName}：未运行 · 点击打开 · 当前账号：${workbuddyCurrentName}`;

  const ideLabel = !ideInstalled
    ? `未检测到 ${ideName} · 点击重新检测`
    : ideRunning
      ? `${ideName}：运行中 · 点击切换到前台 · 当前账号：${cnIdeCurrentName}`
      : `${ideName}：未运行 · 点击打开 · 当前账号：${cnIdeCurrentName}`;

  const cliLabel = !cliInstalled
    ? "未检测到 CodeBuddy CLI · 点击重新检测"
    : `CodeBuddy CLI：${cliConfigured ? "已接入" : "未接入"} · 点击打开终端 · 当前账号：${codebuddyCurrentName}`;

  /** 未安装只重新探测；已安装才真正打开 / 聚焦。 */
  const activate = (kind: OpenClientKind, installed: boolean) =>
    activateClient(kind, installed, { onOpenClient, onRefreshClient });

  return (
    <TooltipProvider delayDuration={400}>
      <div className="flex shrink-0 items-center gap-4 pt-1">
        <div className="flex items-center gap-2.5">
        {workbuddyEntryEnabled(enabledTools, variant) && (
          <StatusButton
            active={workbuddyRunning}
            opening={openingKinds.has("workbuddy")}
            disabled={openingKinds.has("workbuddy")}
            label={workbuddyLabel}
            onActivate={() => activate("workbuddy", workbuddyInstalled)}
          >
            {variant === "ai" ? <WorkBuddyAiMark size={28} /> : <WorkBuddyMark size={28} />}
          </StatusButton>
        )}
        {enabledTools.codebuddyIde && (
          <StatusButton
            active={ideInstalled}
            opening={openingKinds.has("codebuddy-ide")}
            disabled={openingKinds.has("codebuddy-ide")}
            label={ideLabel}
            onActivate={() => activate("codebuddy-ide", ideInstalled)}
          >
            {variantUsesIntlCodebuddyIde(variant) ? (
              <CodeBuddyAiIdeMark size={28} />
            ) : (
              <CodeBuddyCnIdeMark size={28} />
            )}
          </StatusButton>
        )}
        {enabledTools.vscodeExt && (
          <Tooltip>
            <TooltipTrigger asChild>
              <span
                tabIndex={0}
                aria-label={`VS Code CodeBuddy 插件：${!vscodeExt?.installed ? "未检测到 VS Code" : !vscodeExt.extensionInstalled ? "未安装插件" : vscodeExt.running ? "运行中" : "已接入"} · 当前账号：${vscodeExtCurrentName}`}
                className={
                  vscodeExt?.installed && vscodeExt?.extensionInstalled
                    ? "inline-flex cursor-default rounded-[22%] bg-primary/70 p-[2px] shadow-sm shadow-primary/15"
                    : "inline-flex cursor-default rounded-[22%] bg-muted-foreground/30 p-[2px]"
                }
              >
                <VscodeExtMark size={28} />
              </span>
            </TooltipTrigger>
            <TooltipContent side="bottom" className="max-w-[22rem]">
              VS Code CodeBuddy 插件：{!vscodeExt?.installed ? "未检测到 VS Code" : !vscodeExt.extensionInstalled ? "未安装插件" : vscodeExt.running ? "运行中" : "已接入"} · 当前账号：{vscodeExtCurrentName}
            </TooltipContent>
          </Tooltip>
        )}
        {enabledTools.jetbrains && (
          <Tooltip>
            <TooltipTrigger asChild>
              <span
                tabIndex={0}
                aria-label={`JetBrains IDE 插件：${!jetbrains?.installed ? "未检测到 JetBrains IDE" : !jetbrains.pluginInstalled ? "未安装插件" : jetbrains.running ? "运行中" : "已接入"} · 当前账号：${jetbrainsCurrentName}`}
                className={
                  jetbrains?.installed && jetbrains?.pluginInstalled
                    ? "inline-flex cursor-default rounded-[22%] bg-primary/70 p-[2px] shadow-sm shadow-primary/15"
                    : "inline-flex cursor-default rounded-[22%] bg-muted-foreground/30 p-[2px]"
                }
              >
                <JetbrainsMark size={28} />
              </span>
            </TooltipTrigger>
            <TooltipContent side="bottom" className="max-w-[22rem]">
              JetBrains IDE 插件：{!jetbrains?.installed ? "未检测到 JetBrains IDE" : !jetbrains.pluginInstalled ? "未安装插件" : jetbrains.running ? "运行中" : "已接入"} · 当前账号：{jetbrainsCurrentName}
            </TooltipContent>
          </Tooltip>
        )}
        {enabledTools.codebuddyCli && (
          <StatusButton
            active={cliConfigured}
            opening={openingKinds.has("codebuddy-cli")}
            disabled={openingKinds.has("codebuddy-cli")}
            label={cliLabel}
            onActivate={() => activate("codebuddy-cli", cliInstalled)}
          >
            <CodeBuddyMark size={28} />
          </StatusButton>
        )}
        </div>
      </div>
    </TooltipProvider>
  );
}

import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import type { AppStatus, OpenClientKind } from "@/lib/types";
import type { ToolId } from "@/lib/supported-tools";
import type { ClientStatusSnapshot } from "@/stores/accounts";

import { ToolStatusMarks, activateClient } from "./tool-status";

/**
 * 页头三个可点击状态图标（R9-10）。
 *
 * 走 `renderToStaticMarkup`（与 `account-card.test.ts` / `status-chips.test.ts` 同一范式，
 * 不引入 jsdom / testing-library）：node 环境下能断言按钮结构、disabled 与只读 span，
 * 点击回调走向由纯函数 `activateClient` 直接断言。
 */

const ALL_TOOLS_ON: Record<ToolId, boolean> = {
  workbuddy: true,
  workbuddyAi: true,
  codebuddyIde: true,
  codebuddyCli: true,
  vscodeExt: true,
  jetbrains: true,
};

const STATUS_RUNNING: AppStatus = {
  running: true,
  authFile: "/tmp/auth.info",
  current: { uid: "u-1", nickname: "本机账号", email: "user@example.com" },
  appPath: "/Applications/WorkBuddy.app",
  version: "0.0.0",
  variant: "cn",
};

function clientStatus(overrides: Partial<ClientStatusSnapshot> = {}): ClientStatusSnapshot {
  return {
    codebuddyCli: {
      configured: true,
      installed: true,
      settingsPresent: true,
      helperPresent: true,
      helperSupportsAccountIds: true,
      activeIndex: 0,
      activeAccountId: "cli-1",
      activeAccountName: "CLI 账号",
      accountCount: 1,
      statePath: "/tmp/codebuddy-state.json",
    },
    codebuddyCnIde: {
      installed: true,
      running: true,
      dataDir: null,
      dbPath: null,
      dbExists: false,
      appPath: "/Applications/CodeBuddy.app",
      activeAccountId: null,
      activeAccountName: null,
    },
    vscodeExt: {
      installed: true,
      extensionInstalled: true,
      running: true,
      loggedIn: true,
      dataDir: null,
      dbPath: null,
      dbExists: false,
      activeAccountId: null,
      activeAccountName: null,
    },
    jetbrains: {
      installed: true,
      pluginInstalled: true,
      running: true,
      loggedIn: true,
      configRoots: [],
      targets: [],
      activeAccountId: null,
      activeAccountName: null,
    },
    ...overrides,
  };
}

function render(overrides: {
  openingKinds?: ReadonlySet<OpenClientKind>;
  status?: AppStatus;
  clientStatus?: ClientStatusSnapshot;
} = {}): string {
  return renderToStaticMarkup(
    createElement(ToolStatusMarks, {
      variant: "cn",
      enabledTools: ALL_TOOLS_ON,
      status: overrides.status ?? STATUS_RUNNING,
      clientStatus: overrides.clientStatus ?? clientStatus(),
      workbuddyCurrentName: "本机账号",
      onOpenClient: () => {},
      onRefreshClient: () => {},
      openingKinds: overrides.openingKinds ?? new Set<OpenClientKind>(),
    }),
  );
}

describe("activateClient", () => {
  it("已安装点击 → onOpenClient，不触发 onRefreshClient（运行中聚焦 / 未运行启动由后端决定）", () => {
    const onOpenClient = vi.fn();
    const onRefreshClient = vi.fn();
    activateClient("workbuddy", true, { onOpenClient, onRefreshClient });
    expect(onOpenClient).toHaveBeenCalledWith("workbuddy");
    expect(onRefreshClient).not.toHaveBeenCalled();
  });

  it("未安装点击 → onRefreshClient，不触发 onOpenClient", () => {
    const onOpenClient = vi.fn();
    const onRefreshClient = vi.fn();
    activateClient("codebuddy-cli", false, { onOpenClient, onRefreshClient });
    expect(onRefreshClient).toHaveBeenCalledWith("codebuddy-cli");
    expect(onOpenClient).not.toHaveBeenCalled();
  });
});

describe("ToolStatusMarks", () => {
  it("三个可点击图标是 button；VS Code / JetBrains 仍是只读 span（无 button role）", () => {
    const markup = render();
    const buttonCount = (markup.match(/<button/g) ?? []).length;
    expect(buttonCount).toBe(3);
    // VS Code / JetBrains 的 hover 文案仍渲染在只读 span 里。
    expect(markup).toContain("VS Code CodeBuddy 插件");
    expect(markup).toContain("JetBrains IDE 插件");
  });

  it("busy 只禁用当前图标：打开 WorkBuddy 时 IDE / CLI 仍可点", () => {
    const busyMarkup = render({ openingKinds: new Set<OpenClientKind>(["workbuddy"]) });
    expect((busyMarkup.match(/<button/g) ?? []).length).toBe(3);
    // 只有 WorkBuddy 那一个 disabled，其余两个仍可点（任务书：不整块灰）。
    expect((busyMarkup.match(/disabled=""/g) ?? []).length).toBe(1);
    expect(busyMarkup).toMatch(/<button[^>]*aria-label="WorkBuddy[^"]*"[^>]*disabled=""/);

    const idleMarkup = render({ openingKinds: new Set<OpenClientKind>() });
    expect((idleMarkup.match(/disabled=""/g) ?? []).length).toBe(0);

    // 两个图标同时打开时，也只有这两个被禁用。
    const bothMarkup = render({
      openingKinds: new Set<OpenClientKind>(["workbuddy", "codebuddy-cli"]),
    });
    expect((bothMarkup.match(/disabled=""/g) ?? []).length).toBe(2);
  });

  it("WorkBuddy 运行中 aria-label 写「运行中 · 点击切换到前台」", () => {
    const markup = render();
    expect(markup).toContain("点击切换到前台");
  });

  it("可点击图标不再渲染原生 title（避免与自定义气泡重复），aria-label 仍是完整文案", () => {
    const markup = render();
    // 整棵标记里不允许出现原生 title 属性；提示只由自定义气泡 + aria-label 承担。
    expect(markup).not.toMatch(/\stitle=/);
    expect(markup).toContain('aria-label="WorkBuddy：运行中 · 点击切换到前台 · 当前账号：本机账号"');
  });

  it("CLI 未安装 aria-label 写「未检测到 CodeBuddy CLI · 点击重新检测」", () => {
    const markup = render({
      clientStatus: clientStatus({
        codebuddyCli: {
          configured: false,
          installed: false,
          settingsPresent: false,
          helperPresent: false,
          helperSupportsAccountIds: false,
          activeIndex: null,
          activeAccountId: null,
          activeAccountName: null,
          accountCount: 0,
          statePath: "/tmp/codebuddy-state.json",
        },
      }),
    });
    expect(markup).toContain("未检测到 CodeBuddy CLI · 点击重新检测");
  });
});

import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { UpdateSnapshot } from "@/lib/types";

import { UpdateCenter } from "./update-center";

/**
 * 侧栏版本号入口（#52 + 边界补丁）。
 *
 * 沿用仓库既有范式：`renderToStaticMarkup` + 结构断言，不引入 jsdom / testing-library。
 * 交互逻辑（去重、超时兜底）在 `@/lib/update` 的控制器里，由 `update.test.ts` 用真实实现
 * 与假定时器断言；这里只锁「什么态下入口存在」。
 */

const env = vi.hoisted(() => ({
  webui: false,
  openUpdateDialog: vi.fn(),
  checkUpdate: vi.fn(),
}));

const IDLE_SNAPSHOT: UpdateSnapshot = {
  phase: "idle",
  latest: null,
  percent: null,
  message: null,
  notes: null,
  publishedAt: null,
  checkedAt: null,
  busyKind: null,
  busySince: null,
  manualInstallRequired: false,
};

vi.mock("@/lib/api", () => ({
  isWebui: () => env.webui,
  isDesktop: () => !env.webui,
  checkUpdate: () => env.checkUpdate(),
  asError: (error: unknown) => String(error),
}));

vi.mock("@/hooks/use-update-state", () => ({
  useUpdateState: () => IDLE_SNAPSHOT,
}));

vi.mock("@/stores/accounts", () => ({
  useAccountsStore: (selector: (state: { status: { version: string } }) => unknown) =>
    selector({ status: { version: "1.2.3" } }),
}));

vi.mock("@/components/update-host", () => ({
  openUpdateDialog: () => env.openUpdateDialog(),
}));

// 侧栏两个浮层入口与本次改动无关，且会拉进下拉菜单 / Tauri 相关依赖，这里只替换成占位。
vi.mock("./companion-footer", () => ({ CompanionFooter: () => null }));
vi.mock("./companion-demo-footer", () => ({ CompanionDemoFooter: () => null }));

function render(): string {
  return renderToStaticMarkup(createElement(UpdateCenter, { running: true }));
}

/** 取出包含指定文案的 `<button>` 开始标签（同一范式见 storage/selection-bar.test.tsx）。 */
function buttonTagOf(markup: string, text: string): string {
  const textIndex = markup.indexOf(text);
  expect(textIndex).toBeGreaterThan(-1);
  const openIndex = markup.lastIndexOf("<button", textIndex);
  const closeIndex = markup.indexOf(">", openIndex);
  return markup.slice(openIndex, closeIndex + 1);
}

describe("UpdateCenter 版本号入口", () => {
  beforeEach(() => {
    env.webui = false;
    env.openUpdateDialog.mockClear();
    env.checkUpdate.mockClear();
  });

  it("桌面端：版本号是可点击的检查更新入口", () => {
    const markup = render();
    expect(markup).toContain("v1.2.3");
    expect(markup).toContain("<button");
    expect(buttonTagOf(markup, "v1.2.3")).toContain('aria-label="点击检查更新"');
    // 没有新版本时不出现升级箭头，避免两个入口抢同一个动作。
    expect(markup).not.toContain('aria-label="更新"');
  });

  it("WebUI 模式：入口不存在，版本号退回纯文本", () => {
    env.webui = true;
    const markup = render();
    expect(markup).toContain("v1.2.3");
    expect(markup).not.toContain("<button");
    expect(markup).not.toContain('aria-label="点击检查更新"');
  });
});

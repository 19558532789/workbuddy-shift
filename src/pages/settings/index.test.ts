import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import SettingsPage, { settingsBodyClass } from "./index";
import { visibleSettingsSections } from "./sections";

/**
 * 设置页最小渲染冒烟（与账号页同一个套路，`renderToStaticMarkup`，不引 jsdom）。
 *
 * 两件事必须在改动结构时被守住：
 * 1. 首屏不因新增/重排卡片崩溃（effects 不执行，所以不会发起真实请求）；
 * 2. **注册表里的每一节都真的渲染出了自己的锚点**——目录与深链都靠 `id` 定位，
 *    漏挂一张卡不会报错，只会让 `/settings#settings-xxx` 跳到一个不存在的节点。
 */
describe("设置页", () => {
  it("渲染全部可见节，并保留它们的锚点 id（含合并卡里的段锚点）", () => {
    const html = renderToStaticMarkup(createElement(SettingsPage));

    expect(html).toContain("设置");
    for (const section of visibleSettingsSections()) {
      expect(html, `缺少锚点 ${section.id}`).toContain(`id="${section.id}"`);
      expect(html, `缺少标题 ${section.title}`).toContain(section.title);
      // 合并卡：段锚点也要真的挂在 DOM 上，否则旧深链（#settings-error-log）跳到空处。
      for (const segment of section.segments ?? []) {
        expect(html, `缺少段锚点 ${segment.id}`).toContain(`id="${segment.id}"`);
      }
    }
  });

  it("五组标题按固定顺序出现在首屏", () => {
    const html = renderToStaticMarkup(createElement(SettingsPage));
    const order = ["通用", "账号与同步", "自动化", "数据与日志", "更新与关于"].map((title) =>
      html.indexOf(`>${title}<`),
    );
    for (const index of order) expect(index).toBeGreaterThan(-1);
    expect([...order].sort((a, b) => a - b)).toEqual(order);
  });

  it("合并卡只有一个节标题，卡内不再有段小标题（层级从三层降为两层）", () => {
    const html = renderToStaticMarkup(createElement(SettingsPage));
    // 「日志与历史」是合并后的节标题（h2）。
    expect(html).toContain('<h2 id="settings-logs"');
    // 段锚点仍在 DOM 上（旧深链照常工作），但**不再渲染 h3 小标题**。
    for (const id of ["settings-notifications", "settings-error-log"]) {
      expect(html, `缺少段锚点 ${id}`).toContain(`id="${id}"`);
      expect(html, `${id} 不应再有 h3 小标题`).not.toContain(`<h3 id="${id}"`);
    }
    // 合并前它们是各自独立的 h2 节标题；若又出现说明合并没生效。
    expect(html).not.toContain('<h2 id="settings-error-log"');
  });

  /**
   * 「外观」不再是独立的 h2 节，而是「外观与交互」合并卡里的第一段。
   *
   * 曾经两张卡并存且中间夹着「支持工具」，用户看到「第一个是外观、后面又有外观与交互」。
   * 现在锁住：旧锚点仍在但只作为段存在；三段顺序固定。
   */
  it("「外观」并入「外观与交互」：旧锚点降为段锚点，三段顺序固定", () => {
    const html = renderToStaticMarkup(createElement(SettingsPage));
    expect(html).toContain('<h2 id="settings-desktop-behavior"');
    expect(html).toContain('id="settings-appearance"');
    // 合并前它是独立的 h2；若还在说明两张卡又分开了。
    expect(html).not.toContain('<h2 id="settings-appearance"');
    // 段落顺序：主题与显示 → 会话悬浮窗 → 启动设置（都不再有 h3 标题）。
    const order = ["settings-appearance", "settings-companion", "settings-startup"].map((id) =>
      html.indexOf(`id="${id}"`),
    );
    for (const index of order) expect(index).toBeGreaterThan(-1);
    expect([...order].sort((a, b) => a - b)).toEqual(order);
  });

  it("合并卡内部不再出现段小标题（只有组标题与卡片标题两层）", () => {
    const html = renderToStaticMarkup(createElement(SettingsPage));
    // 逐个合并卡的段验证：锚点在、h3 不在。
    // 不写成「全页无 h3」——个别卡片内容区自己会用 h3 做小节（如限额监听的诊断信息）。
    for (const section of visibleSettingsSections()) {
      for (const segment of section.segments ?? []) {
        expect(html, `缺少段锚点 ${segment.id}`).toContain(`id="${segment.id}"`);
        expect(html, `${segment.id} 不应再有段小标题`).not.toContain(`<h3 id="${segment.id}"`);
      }
    }
  });
});

/**
 * 搜索空态布局（T05 缺陷 A2）：无命中时目录不渲染，若仍留着 200px 的第一列，
 * 正文会被自动塞进那 200px 里（`after-search-kaiji.png`：提示折成三行）。
 */
describe("设置页主体列定义", () => {
  it("有节时是 200px 目录 + 正文的两栏", () => {
    const className = settingsBodyClass(true);
    expect(className).toContain("xl:grid-cols-[200px_minmax(0,1fr)]");
  });

  it("搜索无命中时退回单列，不留 200px 的第一列", () => {
    const className = settingsBodyClass(false);
    expect(className).not.toContain("200px");
    expect(className).not.toContain("grid-cols");
    expect(className).not.toContain("xl:grid");
  });
});

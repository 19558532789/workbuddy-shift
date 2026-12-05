import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";

import SettingsPage, { settingsBodyClass } from "./index";
import { SETTINGS_SECTIONS, visibleSettingsSections } from "./sections";

/**
 * 宿主环境桩：`isDesktop` / `isWebui` / `isDemoMode` / `desktopPlatform` 四个判定
 * 决定「哪些卡渲染、卡里出现哪些按钮」，所以渲染门禁必须能在四种环境下各跑一遍。
 *
 * 只覆盖这四个纯判定函数，其余 API 一律走真实实现：门禁要验的是**文案是否渲染**，
 * 把整个 `@/lib/api` 换成空壳会让卡片走进与真实运行不同的分支（例如误判演示模式）。
 */
const HOST = {
  demo: false,
  desktop: true,
  platform: "macos" as "macos" | "windows" | "unknown",
};

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isDemoMode: () => HOST.demo,
    isDesktop: () => HOST.desktop,
    isWebui: () => !HOST.desktop,
    desktopPlatform: () => HOST.platform,
  };
});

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

/**
 * 四个宿主形态：桌面 macOS / 桌面 Windows / WebUI / 演示页。
 *
 * 平台差异会改变**按钮集合**（macOS 有「打开完全磁盘访问 / 打开 App 管理 / 在 Finder 中显示」，
 * Windows 只有「在资源管理器中显示认证文件」），演示模式会整卡消失，WebUI 少掉桌面专属卡。
 * 四种环境都过一遍，「索引与渲染一致」才不是只在开发机某一种形态下成立。
 */
const HOST_MATRIX = [
  { name: "desktop(macos)", demo: false, desktop: true, platform: "macos" },
  { name: "desktop(windows)", demo: false, desktop: true, platform: "windows" },
  { name: "webui", demo: false, desktop: false, platform: "unknown" },
  { name: "demo", demo: true, desktop: true, platform: "macos" },
] as const;

function applyHost(environment: (typeof HOST_MATRIX)[number]): void {
  HOST.demo = environment.demo;
  HOST.desktop = environment.desktop;
  HOST.platform = environment.platform;
}

/** 去掉标签与实体的纯文本（`<!-- -->` 这类 React 分隔注释也一并去掉）。 */
function visibleText(html: string): string {
  return html
    .replace(/<[^>]*>/g, " ")
    .replace(/&quot;/g, '"')
    .replace(/&#x27;/g, "'")
    .replace(/&amp;/g, "&")
    .replace(/\s+/g, " ");
}

/**
 * 截出某一节的卡片 HTML。
 *
 * 每张卡的根 `<section>` 都带 `aria-labelledby="<节 id>"`（`SettingsGroup` 统一渲染），
 * 因此从该属性到**下一个**同类属性之间的片段就是这张卡（合并卡的段没有这个属性，
 * 自然算在父节里）。
 */
function cardMarkup(html: string, id: string): string {
  const anchor = `aria-labelledby="${id}"`;
  const start = html.indexOf(anchor);
  if (start < 0) return "";
  const next = html.indexOf('aria-labelledby="', start + anchor.length);
  return html.slice(start, next < 0 ? html.length : next);
}

/**
 * 需要「配置加载完」才渲染的行：SSR（`renderToStaticMarkup`）不执行 effects，
 * 这些卡首帧只有「加载配置中…」或折叠状态的触发行，因此拿不到这些文字。
 *
 * 这份清单是**显式豁免**而不是跳过整节：清单里的每一条都必须仍然是该节的 `rows`
 * （「豁免清单没有过期条目」用例锁定），新增行若既没渲染也没登记，门禁立刻失败。
 *
 * 只有三类会落在这里：
 * 1. 整卡等配置（自动签到 / 保活与续期 / 自动轮换）；
 * 2. 折叠面板里的行（参数行在 Radix 折叠态下不挂载）；
 * 3. 等凭据配置的「凭据与权限」三行。
 *
 * # 按 AGENTS.md 第 9 节登记的例外（四件事）
 *
 * 1. **理由**：本仓库 `src/` 的测试跑在 node 环境、没有 jsdom/happy-dom，
 *    `renderToStaticMarkup` 不会执行 `useEffect`，所以「配置加载后才渲染的行」在首帧
 *    标记里物理上不存在。不改这条判定就只能是「要么整节跳过门禁、要么给工程加 DOM 依赖」。
 * 2. **影响**：最坏情况是这 21 行（自动签到 4 / 保活 7 / 自动轮换 7 / 凭据 3）的
 *    「索引 vs 渲染」只由 `sections` 与卡片源码的对应关系保证，而不是渲染门禁；这 4 张卡
 *    改文案漏改索引时门禁不会响。代价被两条反向用例收窄：豁免项必须仍在该节 `rows` 里
 *    （删了行没删豁免 → 失败），且未登记的「看不见的行」→ 失败。改动只影响前端测试判定，
 *    不影响任何运行时行为与稳定契约。
 * 3. **后续计划**：`src/` 引入 happy-dom（或 @testing-library/react）后，改为真实挂载 +
 *    `await` 首屏加载再断言，然后**整表删除**（空表时连同这个常量一起删）。触发条件：
 *    下一次需要给 `src/` 加组件测试依赖时一并处理。
 * 4. **登记位置**：本注释（唯一落点）。`rows` / `keywords` 的分工口径写在同一目录的
 *    `sections.ts` 文件头，两处口径必须一致。
 */
const LOADED_LATER_ROWS: Record<string, string[]> = {
  "settings-auto-checkin": ["启用自动签到", "签到时间段", "参与自动签到的账号", "签到日志"],
  // Q1/Q5 之后这张卡有 7 行：档位、续期间隔、仅临期开关、保活阈值、分摊天数、惰性刷新、
  // 参与保活的账号。它们与签到卡同源（同一个 `CheckinConfigScope` 的 autosave），
  // 首帧同样是「加载配置中…」，所以整卡行都必须在这里登记。
  "settings-keepalive": [
    "保活频率",
    "续期间隔",
    "仅在临期时续期",
    "保活阈值",
    "分摊天数",
    "惰性刷新",
    "参与保活的账号",
  ],
  "settings-auto-rotate": [
    "启用自动轮换",
    "检查间隔",
    "切换冷却",
    "到期差异阈值",
    "到期紧迫阈值",
    "最小剩余积分",
    "轮换日志",
  ],
  "settings-credential-permission": ["只读查询使用本机凭据", "写操作使用本机凭据", "本机客户端解密能力"],
};

describe("搜索索引与渲染文案一致（防漂移门禁）", () => {
  afterEach(() => {
    applyHost(HOST_MATRIX[0]);
  });

  for (const environment of HOST_MATRIX) {
    /**
     * 核心门禁：**每条 `rows` 都必须是该卡渲染文本的子串**。
     *
     * 这条规则以前只写在 `sections.ts` 的注释里，于是漂移了 14 处（「同步预览」「预览分类」
     * 「稍后再看」…）：用户按索引里的词搜索，命中的卡片里根本找不到那一行，甚至 0 命中，
     * 看起来就像设置项被删了。现在改成可执行断言。
     */
    it(`${environment.name}：每个可见节的 rows 都能在该卡渲染文本里找到`, () => {
      applyHost(environment);
      const html = renderToStaticMarkup(createElement(SettingsPage));
      const sections = visibleSettingsSections();
      expect(sections.length).toBeGreaterThan(0);

      for (const section of sections) {
        const markup = cardMarkup(html, section.id);
        expect(markup, `页面里没有 ${section.id} 这张卡`).not.toBe("");
        const text = visibleText(markup);

        const deferred = LOADED_LATER_ROWS[section.id] ?? [];
        for (const row of section.rows) {
          if (deferred.includes(row)) continue;
          expect(
            text.includes(row),
            `${section.id} 的 rows 里有「${row}」，但卡片渲染文本里找不到（索引与页面文案漂移）`,
          ).toBe(true);
        }
      }
    });
  }

  it("「加载后才渲染」的豁免清单没有过期条目", () => {
    for (const [id, rows] of Object.entries(LOADED_LATER_ROWS)) {
      const section = SETTINGS_SECTIONS.find((entry) => entry.id === id);
      expect(section, `豁免清单里的 ${id} 不是注册表里的节`).toBeTruthy();
      for (const row of rows) {
        expect(section?.rows, `豁免清单里的「${row}」已不在 ${id} 的 rows 里（清单过期）`).toContain(row);
      }
    }
  });

  /**
   * 演示模式：`not-demo` 的节整卡不渲染，也不能出现在目录 / 搜索里（两者读同一份
   * `sectionVisible`）。这里交叉验证「渲染出来的卡」与「可见性判定」完全一致。
   */
  it("演示模式下 not-demo 的节整卡消失，always / desktop-or-demo 的节仍在", () => {
    applyHost(HOST_MATRIX[3]);
    const html = renderToStaticMarkup(createElement(SettingsPage));
    const ids = visibleSettingsSections().map((section) => section.id);

    for (const section of SETTINGS_SECTIONS) {
      const shown = html.includes(`aria-labelledby="${section.id}"`);
      expect(shown, `${section.id}（${section.availability}）的渲染与可见性不一致`).toBe(
        ids.includes(section.id),
      );
    }
    // 签到 / 保活 / 诊断与修复在演示模式下没有后端，必须消失。
    for (const id of ["settings-auto-checkin", "settings-keepalive", "settings-repair"]) {
      expect(ids, `${id} 不该在演示模式出现`).not.toContain(id);
    }
  });

  /**
   * R14 T24：五项「请求节奏」偏好只出现在「请求节奏」卡里。
   *
   * `rows` 门禁只保证「索引里的行渲染出来了」，却不保证「旧卡里没有第二份」——
   * 迁移最典型的遗留就是旧卡忘了删：同一设置两个入口，改一个另一个看着不变。
   * WebUI 下「外观与交互」是 `desktop-or-demo`（整卡不渲染），所以这条必须在
   * **桌面环境**下截卡比对，且只比对行标题（描述文案里提到「紧急窗口」是正常的）。
   */
  it("请求节奏五项只在请求节奏卡里，外观与交互卡一个都没有（桌面环境）", () => {
    applyHost(HOST_MATRIX[0]);
    const html = renderToStaticMarkup(createElement(SettingsPage));
    const rhythm = cardMarkup(html, "settings-request-rhythm");
    const appearance = cardMarkup(html, "settings-desktop-behavior");
    expect(appearance, "桌面环境下外观卡没渲染").not.toBe("");
    for (const row of ["积分刷新间隔", "批量刷新并发数", "批量刷新抖动区间", "会话每页", "紧急窗口"]) {
      // 行标题渲染成 `<label>X</label>` / `<div>X</div>`：用「>X<」精确匹配标题节点，
      // 避免描述文案（如「紧急窗口内到期固定红色」）被误判成第二个入口。
      expect(rhythm, `请求节奏卡缺少行标题「${row}」`).toContain(`>${row}<`);
      expect(appearance, `外观与交互卡不该再有行标题「${row}」`).not.toContain(`>${row}<`);
    }
  });

  /**
   * `rows` 里不能再混按钮文案（Q3 收紧的语义）。
   *
   * 按钮随平台与状态出现（macOS 才有的「打开 App 管理」、装好 hook 才有的「卸载 hook」），
   * 把它们当行标题会让「行标题 = 渲染文字」这条规则无法自动校验——上一轮 14 处漂移里有
   * 4 处正是这种情况（「同步预览」「查看与结束」「预览分类」「稍后再看」）。
   */
  it("rows 里不含按钮文案，按钮一律走 keywords", () => {
    const buttons = [
      "清空",
      "检查更新",
      "确认导入",
      "重新预览",
      "预览分类",
      "稍后再看",
      "结束这次写入",
      "查看与结束",
      "打开日志位置",
      "悬浮窗设置",
      "同步预览",
      "预览诊断包",
      "导出诊断包",
      "检测权限",
      "打开完全磁盘访问",
      "打开 App 管理",
      "在 Finder 中显示",
      "诊断信息（日志探针）",
    ];
    for (const section of SETTINGS_SECTIONS) {
      for (const row of section.rows) {
        expect(buttons, `${section.id} 的 rows 里混进了按钮文案「${row}」`).not.toContain(row);
      }
      // 段里的 rows 同样受约束（段行标题必须是父节 rows 的子集）。
      for (const segment of section.segments ?? []) {
        for (const row of segment.rows) expect(buttons).not.toContain(row);
      }
    }
  });
});

import { describe, expect, it } from "vitest";

import {
  SETTINGS_GROUPS,
  SETTINGS_SECTIONS,
  filterSections,
  groupSettingsSections,
  visibleSettingsSections,
} from "./sections";

/**
 * 全部可跳转的锚点 id：顶层节 id + 合并卡里的段 id。
 *
 * 合并（2026-11-30）后，被合并的小卡片不再出现在顶层，但它们的 id 作为段锚点
 * 仍然存在——旧深链（`/settings#settings-error-log`）跳到段标题上，用户看到的仍是
 * 同一张卡里对应的那一块。因此下面的历史清单必须按「顶层 + 段」合并后检查，
 * 只看顶层会误判成「锚点被删了」。
 */
function allAnchorIds(): string[] {
  const ids: string[] = [];
  for (const section of SETTINGS_SECTIONS) {
    ids.push(section.id);
    for (const segment of section.segments ?? []) ids.push(segment.id);
  }
  return ids;
}

/**
 * 历史锚点：这些 id 曾被文档、深链（`/settings#settings-startup`）与截图证据引用，
 * 改名等于让旧链接静默失效。新增节只能追加，不能重命名或删除已发布的 id；
 * 合并只能把它挪进 `segments`，不能丢。
 */
const LEGACY_SECTION_IDS = [
  "settings-appearance",
  "settings-tools",
  "settings-archive-sync",
  "settings-sync",
  "settings-bundle",
  "settings-about",
  "settings-automation-sync",
  "settings-permission",
  "settings-auto-checkin",
  "settings-auto-rotate",
  "settings-rate-limit",
  "settings-companion",
  "settings-startup",
  "settings-notifications",
  "settings-error-log",
  "settings-updates",
  "settings-token-history",
  "settings-diagnostics",
  "settings-credential",
  "settings-pending-writes",
];

describe("设置页节注册表", () => {
  it("保留全部历史锚点 id（含合并卡里的段锚点）", () => {
    const ids = new Set(allAnchorIds());
    for (const id of LEGACY_SECTION_IDS) expect(ids.has(id), `缺少锚点 ${id}`).toBe(true);
  });

  it("锚点 id 全局唯一（顶层与段之间也不能重名）", () => {
    const ids = allAnchorIds();
    expect(new Set(ids).size).toBe(ids.length);
  });

  it("每个节的 id 唯一，且分组都是固定组之一", () => {
    const ids = SETTINGS_SECTIONS.map((section) => section.id);
    expect(new Set(ids).size).toBe(ids.length);
    const groupIds = new Set(SETTINGS_GROUPS.map((group) => group.id));
    for (const section of SETTINGS_SECTIONS) expect(groupIds.has(section.group)).toBe(true);
  });

  it("分组顺序固定：通用 → 账号与同步 → 自动化 → 数据与日志 → 更新与关于", () => {
    expect(SETTINGS_GROUPS.map((group) => group.title)).toEqual([
      "通用",
      "账号与同步",
      "自动化",
      "数据与日志",
      "更新与关于",
    ]);
    // 渲染顺序 = 注册表顺序：分组结果里各组的首次出现顺序必须与 SETTINGS_GROUPS 一致。
    const order = groupSettingsSections(SETTINGS_SECTIONS).map((entry) => entry.group.id);
    expect(order).toEqual(SETTINGS_GROUPS.map((group) => group.id));
  });

  it("搜索「开机」「令牌」「签到」都能命中对应卡片，清空后恢复全部", () => {
    const sections = SETTINGS_SECTIONS;

    // 「开机」是被合并进「外观与交互」的段行标题，命中应落在合并卡上。
    const boot = filterSections(sections, "开机").map((section) => section.id);
    expect(boot).toContain("settings-desktop-behavior");

    // 「令牌」反映的是保活/续期这件事（Q2 拆卡后归「保活与续期」）：
    // 断言意图是「用户按这个概念搜索要落在**讲这件事**的那张卡上」，
    // 不是「必须命中签到卡」。
    const token = filterSections(sections, "令牌").map((section) => section.id);
    expect(token).toContain("settings-keepalive");
    expect(token).not.toContain("settings-auto-checkin");

    const checkin = filterSections(sections, "签到").map((section) => section.id);
    expect(checkin).toContain("settings-auto-checkin");
    // 搜「签到」不该冒出保活卡：两张卡已经解耦，同时命中会被读成「还是一件事」。
    expect(checkin).not.toContain("settings-keepalive");

    // 清空（含纯空白）搜索 = 全部恢复。
    expect(filterSections(sections, "")).toHaveLength(sections.length);
    expect(filterSections(sections, "   ")).toHaveLength(sections.length);
  });

  it("搜索按标题、行标题与同义词匹配，且大小写不敏感", () => {
    const ids = (query: string) => filterSections(SETTINGS_SECTIONS, query).map((s) => s.id);
    // 节标题
    expect(ids("限额监听")).toContain("settings-rate-limit");
    // 行标题（「更新代理地址」在合并后的「更新与设置包」里）
    expect(ids("更新代理地址")).toEqual(["settings-update-bundle"]);
    // 同义词 / 英文词
    expect(ids("license")).toEqual(["settings-about"]);
    expect(ids("GITHUB")).toContain("settings-update-bundle");
    // 不存在的词 → 空结果（页面据此显示空态）
    expect(ids("这个词不该命中任何设置")).toEqual([]);
  });

  /**
   * 合并前每个节的 `title` → 合并后承接它的节 id。
   *
   * 这些名字是用户在旧界面上看到、会照着输入的名字。合并（2026-12-01）把它们从
   * `title` 上摘掉了，但**搜索必须仍能命中**：否则用户输入自己刚见过的词，页面回
   * 「没有匹配的设置项」，看起来就像那一项被删了（实测有 8 个旧名字完全搜不到）。
   * 因此旧名字一律补进合并卡的 `keywords`，由这条用例锁死。
   */
  const OLD_TITLES: Array<[string, string]> = [
    ["外观", "settings-desktop-behavior"],
    ["支持工具", "settings-tools"],
    ["切号时同步归档", "settings-account-sync"],
    ["设置跨账号同步", "settings-account-sync"],
    ["定时任务", "settings-automation-sync"],
    ["权限检测", "settings-credential-permission"],
    ["凭据", "settings-credential-permission"],
    ["自动签到", "settings-auto-checkin"],
    ["CodeBuddy CLI 自动轮换", "settings-auto-rotate"],
    ["限额监听", "settings-rate-limit"],
    ["会话悬浮窗", "settings-desktop-behavior"],
    ["启动设置", "settings-desktop-behavior"],
    ["通知历史", "settings-logs"],
    ["错误日志", "settings-logs"],
    ["已删除会话的统计", "settings-token-history"],
    ["诊断包", "settings-repair"],
    ["未完成的写入", "settings-repair"],
    ["自动更新", "settings-update-bundle"],
    ["设置包", "settings-update-bundle"],
    ["关于", "settings-about"],
  ];

  it("合并前的旧卡名仍能搜到承接它的合并卡（不是空结果）", () => {
    for (const [oldTitle, expectedId] of OLD_TITLES) {
      const hits = filterSections(SETTINGS_SECTIONS, oldTitle).map((section) => section.id);
      expect(hits, `搜索旧卡名「${oldTitle}」得到空结果`).not.toEqual([]);
      expect(hits, `搜索旧卡名「${oldTitle}」未命中 ${expectedId}`).toContain(expectedId);
    }
  });

  it("按环境过滤后仍然包含目录会用到的全部卡片（node 环境视作桌面端）", () => {
    const visible = visibleSettingsSections().map((section) => section.id);
    // node 环境 isDesktop() 为 true、isDemoMode() 为 false → 除「桌面专属」外全部可见。
    expect(visible).toContain("settings-desktop-behavior");
    expect(visible).toContain("settings-update-bundle");
    expect(visible).toContain("settings-about");
  });

  it("「诊断与修复」可被「诊断 / 导出 / 日志 / 反馈 / issue / 排障」搜到", () => {
    const ids = (query: string) => filterSections(SETTINGS_SECTIONS, query).map((s) => s.id);
    for (const query of ["诊断", "导出", "日志", "反馈", "issue", "排障", "未完成", "卡住"]) {
      expect(ids(query), `关键词「${query}」应命中诊断与修复`).toContain("settings-repair");
    }
    // 合并了「未完成的写入」（演示模式没有后端），可见性取更严的那一个。
    const section = SETTINGS_SECTIONS.find((entry) => entry.id === "settings-repair");
    expect(section?.availability).toBe("not-demo");
    // 这张卡全是动作（预览诊断包 / 导出诊断包 / 修复同步记录 / 结束这次写入 都是按钮），
    // Q3 收紧 `rows` 语义后不再有行标题，因此是空数组；搜索改由 keywords 承担。
    expect(section?.rows).toEqual([]);
    for (const button of ["预览诊断包", "导出诊断包", "结束这次写入", "修复同步记录", "查看与结束"]) {
      expect(section?.keywords, `按钮「${button}」应进 keywords`).toContain(button);
    }
  });

  /**
   * 层级精简：合并卡内部**不再出现小标题**（2026-12-01 用户反馈「小标题和分类都很杂乱」）。
   *
   * 此前一张卡里可能有「组 → 卡 → 段」三层标题，而段标题往往只是父标题的复述
   * （「更新与设置包」下面是「自动更新」「设置包」）。现在段标题一律为空，卡内改用
   * 细分隔线分区；段 `id` 与 `rows` 仍保留——前者让旧深链照常定位，后者让搜索仍能命中。
   *
   * 段 `rows` 允许为空（Q3 收紧后）：段里的内容全是按钮时（「诊断与修复」「从旧版导入
   * 关联」，以及「凭据与权限」的权限段），按钮按分工进了父节的 `keywords`，
   * 段本身没有行标题可登记。有行标题的段仍然必须逐条出现在父节 `rows` 里。
   */
  it("合并卡的段不显示小标题，段行标题仍完整保留在父节 rows 里", () => {
    for (const section of SETTINGS_SECTIONS) {
      for (const segment of section.segments ?? []) {
        expect(segment.title, `${segment.id} 不应再有段小标题`).toBe("");
        // 行标题不能因为去掉小标题而丢：搜索靠它命中（为空的段见上面的说明）。
        for (const row of segment.rows) {
          expect(section.rows, `${section.id} 缺少段行标题「${row}」`).toContain(row);
        }
      }
    }
    // 全部分段里至少要有一部分真的带行标题，否则这条用例会退化成恒真。
    const rowsInSegments = SETTINGS_SECTIONS.flatMap((section) =>
      (section.segments ?? []).flatMap((segment) => segment.rows),
    );
    expect(rowsInSegments.length).toBeGreaterThan(15);
  });

  it("合并卡的段 id 与父节 id 不重复，且作为锚点仍可深链", () => {
    for (const section of SETTINGS_SECTIONS) {
      for (const segment of section.segments ?? []) {
        expect(segment.id).not.toBe(section.id);
        // 段 id 必须也进锚点集合（旧深链 `#settings-error-log` 的落点）。
        expect(allAnchorIds()).toContain(segment.id);
      }
    }
  });

  /**
   * 外观相关的内容必须收在同一张卡里（2026-12-01 用户实证）。
   *
   * 曾经「外观」与「外观与交互」是两张独立卡片，中间还夹着「支持工具」——同一个
   * 「外观」概念被拆成两处，用户看到「第一个是外观、后面又有外观与交互」，以为分组乱了。
   * 现在合并成一张「外观与交互」，三段：主题与显示 / 会话悬浮窗 / 启动设置。
   */
  it("外观相关内容收在同一张卡里，不再分散成两张", () => {
    const titles = SETTINGS_SECTIONS.map((section) => section.title);
    expect(titles).not.toContain("外观");
    // 「外观」这个旧 id 只能作为合并卡里的**段**存在。
    const appearance = SETTINGS_SECTIONS.find((section) => section.id === "settings-desktop-behavior");
    expect(appearance?.title).toBe("外观与交互");
    expect(appearance?.segments?.map((segment) => segment.id)).toEqual([
      "settings-appearance",
      "settings-companion",
      "settings-startup",
    ]);
  });

  it("外观段与悬浮窗同卡后，可见性取更严的桌面专属（网页版不出现点不动的开关）", () => {
    const section = SETTINGS_SECTIONS.find((entry) => entry.id === "settings-desktop-behavior");
    // 「外观」本身是 `always`，但悬浮窗/开机启动是桌面专属，合并后整卡按更严的走。
    expect(section?.availability).toBe("desktop-or-demo");
  });

  /**
   * 「权限检测」与「凭据」合并：「能不能解密账号数据」和「能不能读到账号文件」是同一个
   * 问题的两半。此前它们分在「账号与同步」与「数据与日志」两组，排查时要跨组翻。
   */
  it("凭据与权限合并成一张卡，两个旧 id 都保留为段锚点", () => {
    const titles = SETTINGS_SECTIONS.map((section) => section.title);
    expect(titles).not.toContain("凭据");
    expect(titles).not.toContain("权限检测");
    const merged = SETTINGS_SECTIONS.find((entry) => entry.id === "settings-credential-permission");
    expect(merged?.title).toBe("凭据与权限");
    expect(merged?.group).toBe("account");
    expect(merged?.segments?.map((segment) => segment.id)).toEqual([
      "settings-credential",
      "settings-permission",
    ]);
  });

  it("「支持工具」归入账号与同步（它控制账号页的档位开关）", () => {
    const section = SETTINGS_SECTIONS.find((entry) => entry.id === "settings-tools");
    expect(section?.group).toBe("account");
  });

  /**
   * Q2（2026-12-05）：保活与签到解耦，从「自动签到」卡里拆出「保活与续期」。
   *
   * 拆的理由是事实层面的：`keepalive_user_disabled` 只看 `keepalive_days`、**不看**
   * `enabled`，所以「关掉自动签到」本来就不停保活；两条并列在一张卡里，用户会以为
   * 签到开关是保活总开关，而保活停掉的代价是掉登录。这里锁住拆卡后的四条约束。
   */
  it("保活与续期是独立一节：位置紧随签到、可见性与签到一致、id 为追加", () => {
    const ids = SETTINGS_SECTIONS.map((section) => section.id);
    const keepaliveIndex = ids.indexOf("settings-keepalive");
    expect(keepaliveIndex, "缺少 settings-keepalive 节").toBeGreaterThan(-1);
    // 紧随「自动签到」之后：用户在签到卡里找不到保活参数时会顺着往下看。
    expect(ids[keepaliveIndex - 1]).toBe("settings-auto-checkin");

    const keepalive = SETTINGS_SECTIONS[keepaliveIndex];
    expect(keepalive.title).toBe("保活与续期");
    expect(keepalive.group).toBe("automation");
    // 与签到卡一致：读写真实账号配置，演示模式没有后端。
    expect(keepalive.availability).toBe("not-demo");
    // 行标题必须与「保活与续期」卡渲染的行逐字一致、顺序也一致（渲染门禁在 index.test.ts）。
    // Q1 补齐了主旋钮（保活频率 / 仅在临期时续期 / 分摊天数），Q5 加了参与保活的名单。
    expect(keepalive.rows).toEqual([
      "保活频率",
      "续期间隔",
      "仅在临期时续期",
      "保活阈值",
      "分摊天数",
      "惰性刷新",
      "参与保活的账号",
    ]);
    // 已发布的深链 id 一个都不能改名：签到卡还在，保活卡是**追加**。
    expect(ids).toContain("settings-auto-checkin");
  });

  it("搜「续期」「间隔」「频率」「保活」只命中「保活与续期」一张卡", () => {
    const ids = (query: string) => filterSections(SETTINGS_SECTIONS, query).map((s) => s.id);
    for (const query of ["续期", "自动续期", "续期间隔", "间隔", "频率", "保活", "闲置", "分摊", "refresh", "keepalive"]) {
      expect(ids(query), `关键词「${query}」应命中保活卡`).toContain("settings-keepalive");
      expect(ids(query), `关键词「${query}」不该命中签到卡`).not.toContain("settings-auto-checkin");
    }
    // 用户搜「续期」后要能在卡里看到「续期间隔」这一行（Q2 的直接症状是
    // 「匹配 0 项」；修好之后至少要能搜到卡、并在卡里看到对应的行）。
    const keepalive = SETTINGS_SECTIONS.find((section) => section.id === "settings-keepalive");
    expect(keepalive?.rows).toContain("续期间隔");
  });

  it("签到卡不再索引保活相关词（否则同一个词会命中两张卡）", () => {
    const checkin = SETTINGS_SECTIONS.find((section) => section.id === "settings-auto-checkin");
    expect(checkin?.keywords).toEqual(expect.arrayContaining(["签到", "旅行", "派猫猫", "积分"]));
    for (const word of ["保活", "令牌", "刷新"]) {
      expect(checkin?.keywords, `签到卡不该再索引「${word}」`).not.toContain(word);
      // 行标题同样不该留着保活的三行（它们已经搬走）。
      expect(checkin?.rows, `签到卡不该再有「${word}」相关行`).not.toContain(word);
    }
    // 派猫猫旅行的行标题实际渲染成「启用自动旅行」，旧名只能留在 keywords 里兜底。
    expect(checkin?.rows).not.toContain("派猫猫旅行");
    expect(checkin?.keywords).toContain("派猫猫旅行");
  });

  /**
   * Q3：注册表与真实渲染文案系统性漂移的 14 处 + 3 个漏登按钮。
   *
   * 这张表就是问题清单里的对照表：左边是用户**会输入**的词（旧索引词 / 页面实际文案 /
   * 按钮文案），右边是它该命中的卡片。每一条在修之前都是 0 命中——用户搜自己刚在页面上
   * 看到的字，得到「没有匹配的设置项」，看起来就像那一项被删了。
   *
   * `rows` 与渲染文案的「逐字一致」由 `index.test.ts` 的渲染门禁守；这里守的是
   * 「这些词仍然能被搜到」（行标题改了、按钮挪进 keywords 之后不能让搜索退化）。
   */
  const DRIFT_WORDS: Array<[string, string]> = [
    // 表格第 1–3 行：支持工具按档位拆成两行、两个客户端的真实标题更长。
    ["WorkBuddy 国际版", "settings-tools"],
    ["WorkBuddy 国内版", "settings-tools"],
    ["VS Code 插件", "settings-tools"],
    ["JetBrains 插件", "settings-tools"],
    // 第 4 行：行标题是按钮「预览差异」，旧索引写的是「同步预览」。
    ["同步预览", "settings-account-sync"],
    ["预览差异", "settings-account-sync"],
    // 第 5–8 行：凭据三行改名 + 「认证文件路径」只有路径值没有标题。
    ["只读解密", "settings-credential-permission"],
    ["写操作解密", "settings-credential-permission"],
    ["平台探测状态", "settings-credential-permission"],
    ["认证文件路径", "settings-credential-permission"],
    // 第 9 行：Q2 拆卡后归「保活与续期」，行标题是「续期间隔」。
    ["续期间隔", "settings-keepalive"],
    // 第 10 行：行标题实际是「启用自动旅行」。
    ["派猫猫旅行", "settings-auto-checkin"],
    // 第 11 行：按钮实际叫「结束这次写入」。
    ["查看与结束", "settings-repair"],
    // 第 12–13 行：检测是自动发起的（页面上是「发现旧版关联记录：N 组」），
    // 预览按钮实际叫「重新预览」。
    ["检测旧版关联记录", "settings-legacy-import"],
    ["预览分类", "settings-legacy-import"],
    ["重新预览", "settings-legacy-import"],
    // 另发现：3 个之前完全没登记的按钮。
    ["打开 App 管理", "settings-credential-permission"],
    ["在 Finder 中显示", "settings-credential-permission"],
    ["在资源管理器中显示认证文件", "settings-credential-permission"],
  ];

  it("Q3 的 14 处失效词与 3 个漏登按钮都能命中对应卡片", () => {
    for (const [word, expectedId] of DRIFT_WORDS) {
      const hits = filterSections(SETTINGS_SECTIONS, word).map((section) => section.id);
      expect(hits, `搜索「${word}」得到空结果`).not.toEqual([]);
      expect(hits, `搜索「${word}」未命中 ${expectedId}`).toContain(expectedId);
    }
  });

  it("「稍后再看」这个页面上从未存在的按钮已从索引里删除", () => {
    // 清单第 14 行：页面从来没有这个按钮、注释也没有对应功能，直接删，不新增按钮。
    // 整份注册表（含 keywords）都不该再出现它。
    const allWords = SETTINGS_SECTIONS.flatMap((section) => [
      section.title,
      ...section.rows,
      ...section.keywords,
    ]);
    expect(allWords).not.toContain("稍后再看");
    expect(filterSections(SETTINGS_SECTIONS, "稍后再看")).toHaveLength(0);
  });

  /**
   * Q21 的四项参数：三个前端偏好必须搜得到（用户根本不知道它们可配）。
   *
   * R14 T22（2026-12-06）修正：第四项 `active_guard_minutes` 已从 UI 下线，
   * 它的行标题与口语词也一并从注册表移除——注册表里留着一个页面上不存在的行，
   * 正是 Q3 治过的「搜得到卡、找不到那一行」漂移。这里改为**反向**断言：
   * 搜索这个词必须 0 命中（用户不会看到一个点了没用的入口）。
   */
  it("Q21 的三项前端偏好都能搜到；已下线的活跃守卫搜索 0 命中", () => {
    const ids = (query: string) => filterSections(SETTINGS_SECTIONS, query).map((s) => s.id);

    for (const query of ["积分刷新间隔", "刷新间隔", "会话每页", "每页", "紧急窗口", "紧急"]) {
      expect(ids(query), `关键词「${query}」应命中外观卡`).toContain("settings-desktop-behavior");
    }

    // T22：行标题与口语词都撤了，搜索不该再命中任何一张卡。
    expect(ids("客户端活跃守卫")).toEqual([]);
    expect(ids("客户端活跃")).toEqual([]);
    expect(ids("active_guard_minutes")).toEqual([]);

    // 行标题必须真的登记在 `rows`（不是只靠 keywords 兜底）：`index.test.ts` 的渲染门禁
    // 会逐条比对「rows 是否出现在卡片渲染文本里」，这里锁住注册表这一侧。
    const rotate = SETTINGS_SECTIONS.find((section) => section.id === "settings-auto-rotate");
    expect(rotate?.rows).not.toContain("客户端活跃守卫");
    const appearance = SETTINGS_SECTIONS.find((section) => section.id === "settings-desktop-behavior");
    for (const row of ["紧急窗口", "积分刷新间隔", "会话每页"]) {
      expect(appearance?.rows, `外观卡缺少行「${row}」`).toContain(row);
      // 段行标题必须是父节 rows 的子集（`settings.test` 的段规则）。
      const segment = appearance?.segments?.find((entry) => entry.id === "settings-appearance");
      expect(segment?.rows, `外观段缺少行「${row}」`).toContain(row);
    }
  });

  /**
   * Q20：批量刷新的并发数与抖动也是**外观卡里的两行**（紧随「积分刷新间隔」）。
   *
   * 为什么必须同卡：它与刷新间隔是同一件事的三个面（多久刷一次 → 一次刷几个 → 相邻两个
   * 之间隔多久）。分开放会让用户以为「刷新并发」是另一个功能，而它其实是那个间隔的补丁。
   * 行标题必须逐字进 `rows`（渲染门禁在 `index.test.ts` 逐条比对），搜索词进 `keywords`。
   */
  it("Q20 并发/抖动两行在「外观与交互」卡里，且「并发/抖动/频率」能搜到", () => {
    const ids = (query: string) => filterSections(SETTINGS_SECTIONS, query).map((s) => s.id);
    for (const query of ["批量刷新", "并发", "并发数", "抖动", "抖动区间", "频率", "背靠背"]) {
      expect(ids(query), `关键词「${query}」应命中外观卡`).toContain("settings-desktop-behavior");
    }

    const appearance = SETTINGS_SECTIONS.find((section) => section.id === "settings-desktop-behavior");
    const segment = appearance?.segments?.find((entry) => entry.id === "settings-appearance");
    for (const row of ["批量刷新并发数", "批量刷新抖动区间"]) {
      expect(appearance?.rows, `外观卡缺少行「${row}」`).toContain(row);
      expect(segment?.rows, `外观段缺少行「${row}」`).toContain(row);
    }
    // 顺序与卡片渲染一致：紧跟「积分刷新间隔」。
    const refreshAt = appearance?.rows.indexOf("积分刷新间隔") ?? -1;
    expect(appearance?.rows.slice(refreshAt + 1, refreshAt + 3)).toEqual([
      "批量刷新并发数",
      "批量刷新抖动区间",
    ]);
  });

  /**
   * Q22：全局恢复是**追加的独立节**（`settings-reset-all`）。
   *
   * 三条约束：分组在「数据与日志」（低频、破坏性维护动作）、演示模式不渲染（会写真实配置）、
   * 整卡全是动作所以 `rows` 为空数组、搜索靠标题与 keywords 命中。
   */
  it("Q22「恢复所有设置」是追加的独立节，落在数据与日志组、演示模式不渲染", () => {
    const ids = SETTINGS_SECTIONS.map((section) => section.id);
    expect(ids).toContain("settings-reset-all");

    const section = SETTINGS_SECTIONS.find((entry) => entry.id === "settings-reset-all");
    expect(section?.title).toBe("恢复所有设置");
    expect(section?.group).toBe("data");
    expect(section?.availability).toBe("not-demo");
    // 全是动作（唯一的行入口是「恢复所有设置」按钮 + 确认框），按 Q3 的分工不进 rows。
    expect(section?.rows).toEqual([]);

    const hits = (query: string) => filterSections(SETTINGS_SECTIONS, query).map((s) => s.id);
    expect(hits("恢复所有设置")).toContain("settings-reset-all");
    expect(hits("恢复出厂")).toContain("settings-reset-all");
    expect(hits("重置")).toContain("settings-reset-all");
    // 范围词也能命中它：用户会直接搜某一项来确认「它会不会被重置」。
    expect(hits("紧凑模式")).toContain("settings-reset-all");
    expect(hits("会话每页")).toContain("settings-reset-all");
  });
});

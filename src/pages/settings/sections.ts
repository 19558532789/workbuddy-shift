/**
 * 设置页的**静态节注册表**：分组、标题、搜索关键词、环境可见性。
 *
 * 为什么要注册表而不是扫 DOM：目录与搜索都要知道「这一节叫什么、有哪些行」。
 * 用 `document.body.innerText` 之类的 DOM 文本当索引会跟着渲染状态漂移
 * （折叠内容读不到、加载失败时标题缺失、演示模式少一张卡就整节消失），
 * 也无法在渲染前决定「要不要出现在目录里」。这里写死一份，页面渲染与目录/搜索
 * 都读同一份数据，改标题只改一处。
 *
 * `id` 是**稳定契约**：已有深链（`/settings#settings-startup`）与文档都引用它，
 * 改名等于让旧链接失效，所以新增节只能追加，不能重命名已发布的 id。
 *
 * # `rows` / `keywords` 的分工（Q3，2026-12-05 收紧）
 *
 * - `rows`：**稳定存在、有行标题的设置行**（开关 / 数字输入 / 选择器 / 路径展示行 /
 *   折叠行标题），文字必须与卡片渲染的标题**逐字一致**。`index.test.ts` 有渲染门禁：
 *   每个可见节的每条 `rows` 都必须是该卡渲染文本的子串，四种环境各跑一遍。
 * - `keywords`：同义词、字段名、英文词，**以及全部按钮文案**。按钮（清空 / 检查更新 /
 *   确认导入 / 重新预览 / 结束这次写入 / 打开日志位置 / 悬浮窗设置 …）不进 `rows`：
 *   它们随平台与状态出现，进 `rows` 会让「行标题 = 渲染文字」这条规则无法自动校验。
 *
 * 收紧前有 14 处 `rows` 在页面上根本不存在（「同步预览」「预览分类」「稍后再看」等），
 * 用户按索引里的词搜索会 0 命中，进而以为设置项被删了。
 */

import * as api from "@/lib/api";
import { CLIENT_PATH_ROWS } from "@/lib/client-paths";
import { SUPPORTED_TOOLS } from "@/lib/supported-tools";

/**
 * 五个固定分组；顺序即渲染顺序与目录顺序。
 *
 * 2026-11-30 重排：原先 4 组里「桌面与维护」塞了 11 张卡片，是全页最长的一段，
 * 与只有 2 张的「通用」并排时观感失衡。现在按「日常配置 → 低频维护 → 版本信息」三段式：
 * - 「通用」吸收会话悬浮窗与启动设置（都是这个应用在本机怎么表现）；
 * - 「数据与日志」装本机留了什么、出问题怎么查；
 * - 「更新与关于」固定压轴——用户习惯在这两个位置找版本与检查更新。
 */
export type SettingsGroupId = "general" | "account" | "automation" | "data" | "system";

export interface SettingsGroupSpec {
  id: SettingsGroupId;
  title: string;
}

/**
 * 五个分组，按「日常配置 → 自动化 → 低频维护 → 版本信息」排序。
 *
 * 2026-12-01 再次收口（用户反馈「小标题和分类都很杂乱」）：
 * - **取消所有段小标题**。此前一张卡里最多有三层标题（组 → 卡 → 段），而段标题往往
 *   只是父标题的复述（「更新与设置包」下面是「自动更新」「设置包」）。合并卡内部改用
 *   细分隔线分区，不再插 `<h3>`，层级从三层降为两层。
 * - 「支持工具」从「通用」挪到「账号与同步」：它控制的是账号页的档位开关，
 *   与账号的关系比与主题/悬浮窗更近。
 * - 「权限检测」与「凭据」合并为「凭据与权限」：两者都在回答「能不能读到/解密账号数据」。
 */
export const SETTINGS_GROUPS: SettingsGroupSpec[] = [
  // 通用：这个应用"长什么样"。不含账号相关内容。
  { id: "general", title: "通用" },
  // 账号与同步：支持哪些客户端、切号、定时任务、凭据与权限。
  { id: "account", title: "账号与同步" },
  { id: "automation", title: "自动化" },
  // 「数据与日志」是本机留了什么、出问题怎么查，属低频维护动作，排在日常配置之后。
  { id: "data", title: "数据与日志" },
  // 「更新」与「关于」固定压轴：用户习惯在这两个位置找版本信息与检查更新。
  { id: "system", title: "更新与关于" },
];

/**
 * 环境可见性：
 * - `always`：所有形态都渲染；
 * - `not-demo`：演示模式不渲染（会触发写操作 / 需要真实账号的卡）；
 * - `desktop-not-demo`：只有桌面正式版渲染（会话悬浮窗）；
 * - `desktop-or-demo`：桌面版与演示页渲染，WebUI 不渲染（开机自启、自动更新）。
 *
 * 四个值与 `index.tsx` 里原有的一串三元判断逐条对应；现在只在这里写一次，
 * 目录、搜索与正文都按同一份结果过滤，不会出现「目录里有、页面上没有」。
 */
export type SettingsAvailability = "always" | "not-demo" | "desktop-not-demo" | "desktop-or-demo";

/**
 * 合并卡里的一段。
 *
 * `id` 是**被合并前那一节的旧 id**：它既是这段的小标题锚点，也让旧深链
 * （`/settings#settings-error-log`）继续能跳到这张卡里对应的那一段。
 * 旧 id 因此不能删，只能在合并时挪到这里。
 */
export interface SettingsSegmentSpec {
  id: string;
  title: string;
  /** 该段的行标题（搜索与旧 id 定位都用它）。 */
  rows: string[];
}

export interface SettingsSectionSpec {
  /** 锚点 id（`SettingsGroup` 的 `id` 与 `#hash` 深链都用它）。 */
  id: string;
  title: string;
  group: SettingsGroupId;
  /** 卡片内的行标题：搜索命中它们就等于命中这一节（与标题同权）。 */
  rows: string[];
  /** 同义词 / 字段名 / 英文词，补足用户可能输入但行标题里没有的词（如「令牌」）。 */
  keywords: string[];
  availability: SettingsAvailability;
  /**
   * 合并卡的分段。有它时正文由 `SettingsMergedCard` 渲染（一张卡多段、段标题在卡内），
   * 没有时是普通单段卡片。段里的旧 id 同样参与深链跳转。
   */
  segments?: SettingsSegmentSpec[];
}

/**
 * 全部节（含当前环境下不该渲染的）。顺序即页面渲染顺序。
 *
 * 行标题必须与卡片里实际渲染的控件文字一致，否则搜索会「搜不到眼前这一行」。
 */
export const SETTINGS_SECTIONS: SettingsSectionSpec[] = [
  {
    // 「支持工具」控制的是**账号页的档位开关**（启用哪些客户端维度），与账号的关系比
    // 与主题/悬浮窗更近；从「通用」挪到这里，也让「通用」只剩真正的外观类设置。
    //
    // `rows` 直接由 `SUPPORTED_TOOLS` 派生（Q3）：这张卡的每一行就是 `SUPPORTED_TOOLS`
    // 的一项，两处各写一份标题必然漂移——漂移后的症状是「搜『WorkBuddy 国际版』0 命中」
    // （WorkBuddy 早已按档位拆成国内版 / 国际版两行，注册表却还写着「WorkBuddy」）。
    // 派生之后新增 / 改名客户端只需要改 `SUPPORTED_TOOLS` 一处。
    id: "settings-tools",
    title: "支持工具",
    group: "account",
    rows: SUPPORTED_TOOLS.map((tool) => tool.label),
    keywords: [
      "工具", "客户端", "入口", "隐藏", "灰度", "插件",
      // 旧索引词与用户口语：搜索必须仍能命中（Q3 表格第 1–3 行）。
      "WorkBuddy", "VS Code 插件", "JetBrains 插件", "国际化", "国际版", "国内版",
      "codebuddy", "vscode", "jetbrains", "intellij", "android studio",
    ],
    availability: "always",
  },
  {
    // issue #74 / T12：四类客户端的安装位置（手动指定 + 恢复自动检测）。
    //
    // 为什么排「支持工具」之后、`account` 组：两者都是「这个客户端在本机怎么用」——
    // 上面那张卡管「用不用」，这张管「程序在哪」。`rows` 同样由行表派生
    // （`CLIENT_PATH_ROWS`），卡片与索引不会各自写一份标签。
    //
    // `not-demo`：演示页没有后端，写盘与探测都不可用；整张卡不出现比「全是禁用按钮」清楚。
    id: "settings-client-paths",
    title: "客户端路径",
    group: "account",
    rows: CLIENT_PATH_ROWS.map((row) => row.label),
    keywords: [
      "客户端路径", "安装位置", "安装目录", "路径", "程序位置", "找不到客户端",
      "绿色版", "便携版", "自定义目录", "手动指定", "自动检测",
      // 按钮文案按分工进 keywords（出错时用户会照按钮名搜）。
      "选择文件", "选择文件夹", "恢复自动检测", "仍要使用",
      "workbuddy", "codebuddy", "exe", "app",
    ],
    availability: "not-demo",
  },
  {
    // 合并卡：原先「切号时同步归档」与「设置跨账号同步」是两张卡，都讲「切号时同步什么」，
    // 拆开看反而要来回比对。合起来后两个旧 id 都保留为段锚点。
    id: "settings-account-sync",
    title: "切号与同步",
    group: "account",
    rows: [
      "切换账号时默认勾选归档同步",
      "启用设置同步",
      "切号时自动同步",
    ],
    keywords: [
      // 前两个是全称（旧卡名）：合并后它们不再是 `title`，用户按记忆里的名字搜
      // （「设置跨账号同步」「切号时同步归档」）必须仍能命中这张合并卡。
      "切号时同步归档", "设置跨账号同步",
      "切号", "同步", "归档", "会话", "默认勾选", "设置", "跨账号", "主题",
      "工作区", "scoped", "备份", "还原",
      // 按钮文案进 keywords（Q3）：页面上是「预览差异」「备份与还原」，不是旧索引里的
      // 「同步预览」。实际文案与旧词都要能命中。
      "同步预览", "预览差异", "预览", "差异", "备份与还原", "刷新备份",
    ],
    availability: "not-demo",
    segments: [
      {
        id: "settings-archive-sync",
        title: "",
        rows: ["切换账号时默认勾选归档同步"],
      },
      {
        id: "settings-sync",
        title: "",
        rows: ["启用设置同步", "切号时自动同步"],
      },
    ],
  },
  {
    id: "settings-automation-sync",
    title: "定时任务",
    group: "account",
    rows: ["切号时同步 WorkBuddy 定时任务"],
    keywords: ["定时任务", "自动化", "任务", "切号", "任务搬运", "暂停"],
    availability: "not-demo",
  },
  {
    // 合并卡：「只读/写解密开关」与「认证文件路径 + 权限检测」都在回答同一个问题
    // ——**能不能读到（并解密）账号数据**。此前它们分散在「账号与同步」和「数据与日志」
    // 两组里，排查「切号后读不到积分」时要跨组翻（2026-12-01 用户反馈分类杂乱）。
    //
    // 可见性取更严的 `always`（两者都是 always，合并后不变）。
    id: "settings-credential-permission",
    title: "凭据与权限",
    group: "account",
    // 行标题必须是卡片真实渲染的文案（Q3 表格第 5–8 行）：页面上是
    // 「只读查询使用本机凭据」「写操作使用本机凭据」「本机客户端解密能力」，
    // 不是索引里原来写的「只读解密 / 写操作解密 / 平台探测状态」。
    //
    // 「认证文件路径」不进 `rows`：那张卡只渲染**路径值本身**，没有行标题，
    // 任何 `rows` 文字都不可能出现在渲染结果里（渲染门禁会立刻发现）。它连同三个
    // 桌面按钮一起进 `keywords`，搜索命中不受影响。
    rows: ["只读查询使用本机凭据", "写操作使用本机凭据", "本机客户端解密能力"],
    keywords: [
      // 旧卡名（合并前是独立节的 `title`）：按名字搜仍要命中这张合并卡。
      "权限检测",
      "凭据",
      "解密",
      "加密",
      "信封",
      "只读",
      "签到",
      "积分",
      "credential",
      "decrypt",
      "权限",
      "认证文件",
      "磁盘访问",
      "auth.json",
      "authFile",
      "排障",
      // 旧索引词（Q3 表格第 5–8 行）：用户按它们搜索必须仍能命中。
      "只读解密", "写操作解密", "平台探测状态", "认证文件路径",
      // 按钮文案（Q3）：三个 macOS 授权按钮 + 跨平台的两个「显示」按钮，
      // 之前完全没登记（搜「打开 App 管理」0 命中）。
      "检测权限", "打开完全磁盘访问", "打开 App 管理",
      "在 Finder 中显示", "在资源管理器中显示认证文件", "在文件管理器中显示认证文件",
      "知道了", "立即检测",
    ],
    availability: "always",
    // 段标题留空：父标题已涵盖两者，再加小标题只是复述（层级精简的要求）。
    segments: [
      {
        id: "settings-credential",
        title: "",
        rows: ["只读查询使用本机凭据", "写操作使用本机凭据", "本机客户端解密能力"],
      },
      // 权限段没有「有标题的设置行」：卡片渲染的是路径值 + 四个按钮，全部进 keywords。
      { id: "settings-permission", title: "", rows: [] },
    ],
  },
  {
    // T08/T09/T10（CONTRACT-V2-FROZEN 第 4 节）：本机设备角色——唯一续期主机 / 只读副机。
    //
    // 为什么放「账号与同步」而不是「自动化」：它回答的是「这个账号由哪台机器续期」，
    // 与「支持哪些客户端」「凭据能不能读」同属账号维度的前提，而不是一个定时任务开关。
    // 排在「凭据与权限」之后：先解决「能不能读」，再决定「由谁负责刷新」。
    //
    // 可见性 `not-demo`：读写真实设备角色文件、且闸门结论只对真实后端有意义。
    // 整卡以状态 + 单选 + 保存为主，SSR 首帧只有「加载设备角色中…」，没有稳定行标题，
    // 因此 `rows` 为空数组（与「诊断与修复」「恢复所有设置」同一口径），搜索靠 keywords。
    id: "settings-renewal-role",
    title: "续期主机与只读",
    group: "account",
    rows: [],
    keywords: [
      "续期主机", "唯一主机", "主机", "只读", "只读副机", "副机", "设备角色",
      "第二台设备", "双机", "多机", "跨设备", "交接", "安全交接", "所有权",
      "官方客户端持有", "迁移期", "谁在续期", "刷新主机", "刷新令牌",
      "ownership", "readonly", "primary", "handoff",
      // 按钮文案（按钮与选择项随加载状态出现，按 Q3 分工一律进 keywords）。
      "保存并回读", "保存设备角色", "恢复默认", "负责续期",
    ],
    availability: "not-demo",
  },
  {
    // 拆卡（Q2，2026-12-05）：保活阈值 / 续期间隔 / 惰性刷新三行原先塞在这张卡里，
    // 与「启用自动签到」开关并列，被理解成「关掉签到就停了保活」。实际上
    // `keepalive_user_disabled` 只看 `keepalive_days`、**不看** `enabled`，两者本来就解耦；
    // 现在按事实拆成两张卡，`rows` / `keywords` 也按各自的范围收窄。
    //
    // `id` 仍是已发布深链契约（`/settings#settings-auto-checkin`），只追加不改名。
    id: "settings-auto-checkin",
    title: "自动签到",
    group: "automation",
    rows: [
      "启用自动签到",
      "签到时间段",
      "参与自动签到的账号",
      "签到日志",
    ],
    // 保活 / 令牌 / 刷新 / 续期一律不在这里：搜「保活」只该命中「保活与续期」一张卡，
    // 两张卡同时命中反而让用户以为它们仍是一件事。
    keywords: [
      "签到", "补签", "积分", "旅行", "派猫猫", "自动旅行",
      // 行标题实际渲染成「启用自动旅行」，旧词「派猫猫旅行」只能留在 keywords 里兜底。
      "派猫猫旅行",
      // 按钮文案（Q3）：全部立即签到 / 清除。
      "全部立即签到", "立即签到", "清除", "恢复默认",
    ],
    availability: "not-demo",
  },
  {
    // Q2 新增（追加 id，不改任何已发布 id）。位置紧随「自动签到」：两者同属
    // 「自动化」组，且用户在签到卡里看不到保活参数时会顺着往下找。
    //
    // Q1 在这张卡上补齐了主旋钮（档位 + 高级数字）、仅临期开关与分摊天数，
    // Q5 又加了「参与保活的账号」名单——`rows` 与渲染行标题**逐字一致**，
    // 顺序也照卡内顺序（`index.test.ts` 的渲染门禁会逐条比对）。
    //
    // `keywords` 覆盖用户可能输入的同义词与英文词；「续期」是 Q1 之后的主旋钮口径。
    id: "settings-keepalive",
    title: "保活与续期",
    group: "automation",
    rows: [
      "保活频率",
      "续期间隔",
      "仅在临期时续期",
      "保活阈值",
      "分摊天数",
      "惰性刷新",
      "参与保活的账号",
    ],
    keywords: [
      "续期",
      "自动续期",
      "续期间隔",
      "间隔",
      "频率",
      "保活",
      "令牌",
      "闲置",
      "分摊",
      "refresh",
      "keepalive",
      "恢复默认",
      // Q1 档位与 Q5 名单的口语写法（用户会按「关闭保活」「排除」「不参与」来搜）。
      "关闭保活", "档位", "保守", "标准", "积极", "临期", "仅临期",
      "排除", "不参与", "跳过",
    ],
    // 与签到卡一致：会读写真实账号配置，演示模式没有后端。
    availability: "not-demo",
  },
  {
    id: "settings-auto-rotate",
    title: "CodeBuddy CLI 自动轮换",
    group: "automation",
    // R14 T22（2026-12-06）：「客户端活跃守卫」行从 UI 下线，`rows` 与 `keywords` 同步移除
    // ——注册表里留着一个页面上不存在的行，就是 Q3 治过的那种「搜得到卡、找不到行」。
    // 配置字段 `active_guard_minutes` 与设置包字段都保留（旧设置包仍能导入），只是没有入口。
    rows: [
      "启用自动轮换",
      "检查间隔",
      "切换冷却",
      "到期差异阈值",
      "到期紧迫阈值",
      "最小剩余积分",
      "轮换日志",
    ],
    keywords: [
      "轮换", "切换", "cli", "到期", "积分", "恢复默认",
      // 按钮文案（Q3）：「立即检查一次」。
      "立即检查一次", "检查一次",
    ],
    availability: "always",
  },
  {
    id: "settings-rate-limit",
    title: "限额监听",
    group: "automation",
    // 「诊断信息（日志探针）」是折叠区里的按钮、且只在探针数据到达后渲染：按 Q3 的
    // 分工进 keywords，不进 rows（行标题规则无法覆盖「随状态出现的按钮」）。
    rows: [
      "启用限额监听",
      "扫描 CodeBuddy IDE 日志",
      "跨客户端限额提示",
      "接入客户端 hook",
    ],
    keywords: [
      "限额", "限流", "429", "hook", "日志", "跨客户端", "恢复默认",
      // 按钮文案（Q3）：接入 / 卸载 hook、诊断信息（日志探针）。
      "接入 hook", "卸载 hook", "诊断信息", "日志探针", "探针",
    ],
    availability: "always",
  },
  {
    // R14 T24（2026-12-06）：五项「请求节奏」偏好从「外观与交互」卡迁到这里独立成节。
    //
    // 为什么独立：并发数 / 抖动区间 / 刷新间隔 / 会话每页 / 紧急窗口讲的是
    // 「请求发多快、多久发一次、一页看多少」，与主题、配色、悬浮窗这些「长什么样」的
    // 外观设置不是一回事。混在一张卡里时，想调「刷慢一点」要在主题与悬浮窗之间找。
    //
    // 为什么 `always`：五项都只写 localStorage，没有后端、没有写盘，演示页与 WebUI
    // 都可改并持久化（这也正是队列验收要求的「WebUI 下可见可改」）。
    //
    // 为什么 `group: "automation"`：它们决定自动化刷新与分页的节奏，与「限额监听」
    // 「自动轮换」同组；放「通用」会和主题/悬浮窗重新挤在一起。
    //
    // `rows` 的顺序 = 卡内渲染顺序：刷新间隔是主旋钮，并发数与抖动是它的两个补丁
    // （多久刷一次 → 一次刷几个 → 相邻两个之间隔多久），后两行分别是分页与到期口径。
    // `keywords` 收全部口语与字段词（含旧「外观与交互」卡里那批词），搜索不能退化；
    // 「外观与交互」卡里对应的 rows / keywords 已同步移除，不留重复入口。
    id: "settings-request-rhythm",
    title: "请求节奏",
    group: "automation",
    rows: [
      "积分刷新间隔",
      "批量刷新并发数",
      "批量刷新抖动区间",
      "会话每页",
      "紧急窗口",
    ],
    keywords: [
      "请求节奏", "节奏", "请求", "节流", "限速", "刷新",
      // Q21 三项偏好的同义词 / 字段名（用户会按「多久刷一次」「一页几条」来搜）。
      "紧急窗口", "紧急", "到期窗口", "红色", "一天", "三天", "七天",
      "积分刷新", "刷新间隔", "自动刷新", "多久刷新", "关闭自动刷新", "refresh interval",
      // Q20 并发池与抖动：口语（并发 / 抖动 / 频率 / 背靠背）与字段名都要能命中。
      "批量刷新", "并发", "并发数", "并发池", "抖动", "抖动区间", "频率", "背靠背",
      "concurrency", "jitter", "batch",
      "会话每页", "每页", "分页", "页大小", "全部", "不分页", "page size",
    ],
    availability: "always",
  },
  {
    // 合并卡：主题、悬浮窗、开机启动都属于「这个应用在本机长什么样、怎么表现」。
    //
    // 原先「外观」与「外观与交互」是两张独立卡片，中间还夹着「支持工具」——同一个
    // 「外观」概念被拆成两处，找设置时要来回跳（2026-12-01 用户反馈「第一个是外观，
    // 后边又有外观与交互」）。现在合成一张，卡内三段各自带小标题。
    id: "settings-desktop-behavior",
    title: "外观与交互",
    group: "general",
    // R14 T24（2026-12-06）：五项「请求节奏」偏好（积分刷新间隔 / 批量刷新并发数 /
    // 批量刷新抖动区间 / 会话每页 / 紧急窗口）已迁到 `settings-request-rhythm`，
    // 这里的 `rows` 与 `keywords` 同步收窄——同一设置不能有两个入口，注册表也不能
    // 留着一个页面上不存在的行（Q3 的漂移门禁会立刻发现）。
    rows: [
      "主题",
      "积分条状态色",
      "显示关联会话菜单",
      "启用会话悬浮窗",
      "开机时静默启动到托盘",
    ],
    keywords: [
      // 「启动设置」「会话悬浮窗」是合并前的旧卡名，按名字搜仍要落在这一张卡上。
      "启动设置",
      "外观",
      "主题",
      "浅色",
      "深色",
      "积分条",
      "配色",
      "关联会话",
      "菜单",
      "悬浮窗",
      "悬浮栏",
      "companion",
      "桌面",
      "开机",
      "启动",
      "自启",
      "登录项",
      "托盘",
      "静默",
      // 按钮文案（Q3）：「悬浮窗设置」是打开悬浮窗设置窗口的按钮，不是设置行。
      "悬浮窗设置",
    ],
    // 取被合并项中**更严**的可见性：悬浮窗与开机启动是桌面专属，网页版不渲染，
    // 所以整张卡按 `desktop-or-demo` 走，避免网页版出现两个点不动的开关。
    availability: "desktop-or-demo",
    segments: [
      {
        id: "settings-appearance",
        title: "",
        rows: ["主题", "积分条状态色", "显示关联会话菜单"],
      },
      { id: "settings-companion", title: "", rows: ["启用会话悬浮窗"] },
      { id: "settings-startup", title: "", rows: ["开机时静默启动到托盘"] },
    ],
  },
  {
    // 合并卡：通知历史与错误日志都是「事后核对的记录」。原先分散在桌面组的两头。
    id: "settings-logs",
    title: "日志与历史",
    group: "data",
    // 只有「应用内提示存档」是有标题的设置行（折叠行 + 开关）；
    // 「清空」「打开日志位置」都是按钮，按 Q3 的分工进 keywords。
    rows: ["应用内提示存档"],
    keywords: [
      // 「通知历史」「错误日志」是旧卡名（合并前各是一个节的 `title`）。
      "通知历史", "错误日志",
      "通知", "提示", "历史", "存档", "清空", "错误", "日志", "崩溃", "排障", "反馈",
      // 按钮文案（Q3）。
      "打开日志位置", "清空通知历史",
    ],
    availability: "always",
    segments: [
      { id: "settings-notifications", title: "", rows: ["应用内提示存档"] },
      { id: "settings-error-log", title: "", rows: [] },
    ],
  },
  {
    // R9-01：已删除会话的统计（本机历史库的保留开关 + 清空）。放在「诊断包」之前：
    // 它是「本机数据留多久」的正面配置，而不是出问题后的排障入口；诊断包不进历史库，
    // 这里的说明也是用户核对「为什么诊断包里没有会话标题」的地方。
    id: "settings-token-history",
    title: "已删除会话的统计",
    group: "data",
    rows: ["已删除会话的统计", "清空已删除历史", "积分消耗"],
    keywords: [
      "已删除",
      "删除会话",
      "历史",
      "历史库",
      "保留",
      "token",
      "统计",
      "会话",
      "清空",
      "积分",
      "token_history",
      "keepDeleted",
    ],
    // 会读写本机历史库、并且默认开着写行为：演示模式没有后端，渲染出来只会报错。
    availability: "not-demo",
  },
  {
    // 合并卡：诊断包与「未完成的写入」都是「出问题之后怎么办」的入口，原先相邻但各占一张卡。
    id: "settings-repair",
    title: "诊断与修复",
    group: "data",
    // 这张卡**全是动作**：预览诊断包 / 导出诊断包 / 修复同步记录 / 结束这次写入
    // 都是按钮（Q3 收紧 `rows` 语义后不再进 rows），因此 `rows` 为空数组。
    // 搜索靠 keywords 命中；渲染门禁对空数组天然成立。
    rows: [],
    keywords: [
      // 旧卡名（合并前是独立节的 `title`）：按名字搜仍要命中这张合并卡。
      "未完成的写入",
      "诊断", "诊断包", "导出", "复制", "日志", "反馈", "报障", "issue", "排障", "脱敏",
      "support", "未完成", "写入", "同步失败", "恢复", "中断", "卡住", "pending", "recovery",
      // 按钮文案（Q3）：页面上是「预览诊断包」「导出诊断包」「修复同步记录」
      // 「结束这次写入」，不是旧索引里的「查看与结束」。
      "预览诊断包", "导出诊断包", "修复同步记录", "结束这次写入", "查看与结束", "重新生成",
    ],
    // 诊断包本身 `always`，但未完成写入在演示模式下不渲染（没有后端）：
    // 合并后取更严的那一个，否则演示页会多出一条读不到数据的行。
    availability: "not-demo",
    segments: [
      { id: "settings-diagnostics", title: "", rows: [] },
      { id: "settings-pending-writes", title: "", rows: [] },
    ],
  },
  {
    // issue #58：旧版关联的一次性迁移入口。放在「数据与日志」组里、紧跟诊断与修复：
    // 它同样是低频维护动作，而且**有损判断**（部分同步进度可能恢复不了）需要用户在
    // 分类预览里先看清楚，不适合塞进「切号与同步」这类日常配置卡。
    id: "settings-legacy-import",
    title: "从旧版导入关联",
    group: "data",
    // 同样是「全是动作」的卡：检测由挂载时自动发起（没有「检测旧版关联记录」这一行），
    // 页面上是「重新预览」「确认导入」「导入不可恢复的历史进度」等按钮，
    // 因此 `rows` 为空数组；Q3 表格第 14 行的「稍后再看」**页面上从来没有这个按钮**，
    // 直接删除、不新增按钮。
    rows: [],
    keywords: [
      "旧版",
      "迁移",
      "导入",
      "旧数据",
      "升级",
      "关联",
      "同步进度",
      "不可恢复",
      "legacy",
      "import",
      "migration",
      "baseline",
      // 按钮文案与实际渲染文字（Q3 表格第 12–14 行）：自动检测完成后显示的是
      // 「发现旧版关联记录：N 组」，按钮是「重新预览」「确认导入」。
      "检测旧版关联记录", "发现旧版关联记录", "正在检测旧版数据",
      "预览分类", "重新预览", "确认导入", "导入不可恢复的历史进度",
    ],
    availability: "not-demo",
  },
  {
    // Q22 全局恢复：四份后端配置 + 9 项前端偏好一次回默认（Q20 的并发数与抖动区间也在其中）。
    //
    // 放在「数据与日志」组末尾：它是低频、破坏性的维护动作，与「诊断与修复」「从旧版导入」
    // 同属「改坏了怎么办」这一类；放进「通用」会让它和日常配置挤在一起，更容易被误触。
    //
    // 这张卡**全是动作**（唯一入口是「恢复所有设置」按钮 + 一个确认框），按 Q3 的
    // `rows` / `keywords` 分工不进 `rows`：按钮文案与范围说明一律进 `keywords`。
    // 搜索命中靠节标题（「恢复所有设置」本身就在 `title` 里，`sectionMatches` 会命中）。
    id: "settings-reset-all",
    title: "恢复所有设置",
    group: "data",
    rows: [],
    keywords: [
      "恢复", "恢复默认", "恢复出厂", "重置", "全部恢复", "一键恢复", "清空设置",
      "reset", "defaults", "restore", "全量",
      // 范围词：用户可能直接搜某一项来确认「它会不会被重置」。
      "自动签到", "派猫猫旅行", "自动轮换", "限额监听", "主题", "紧凑模式", "排序",
      "积分条配色", "积分刷新间隔", "批量刷新并发数", "批量刷新抖动区间", "会话每页", "紧急窗口", "偏好",
      // 按钮与确认框文案（Q3：按钮不进 rows）。
      "恢复所有设置", "确认恢复所有设置", "备份",
    ],
    // 会写真实配置，且演示模式没有后端：与其它配置卡一致按 `not-demo` 隐藏。
    availability: "not-demo",
  },
  {
    // 合并卡：自动更新与设置包都是「把这份配置搬来搬去」（一个是应用版本，一个是设置）。
    id: "settings-update-bundle",
    title: "更新与设置包",
    group: "system",
    // 「检查更新」是按钮（Q3）：进 keywords；「当前版本」渲染成一行「当前版本：v…」，
    // 保留为 row（行标题规则要求它是渲染文字的子串，`当前版本` 满足）。
    rows: ["当前版本", "启动时检查更新", "更新代理地址", "导出设置包", "导入设置包"],
    keywords: [
      // 「自动更新」是旧卡名（合并前是独立节的 `title`）。
      "自动更新",
      "更新", "升级", "版本", "github", "代理", "release",
      "导出", "导入", "备份", "恢复", "设置包", "迁移", "换机",
      // 按钮文案（Q3）：「检查更新」「导出」「选择文件」。
      "检查更新", "选择文件", "打开 GitHub Release",
    ],
    availability: "desktop-or-demo",
    segments: [
      {
        id: "settings-updates",
        title: "",
        rows: ["当前版本", "启动时检查更新", "更新代理地址"],
      },
      { id: "settings-bundle", title: "", rows: ["导出设置包", "导入设置包"] },
    ],
  },
  {
    id: "settings-about",
    title: "关于",
    group: "system",
    rows: ["版本", "工具数据目录", "许可证", "问题反馈"],
    keywords: ["关于", "版本", "数据目录", "许可证", "license", "issue", "反馈", "开源"],
    availability: "always",
  },
];

/** 该可见性在当前环境下是否成立（`index.tsx` 渲染与目录过滤共用这一个判断）。 */
export function sectionVisible(availability: SettingsAvailability): boolean {
  switch (availability) {
    case "not-demo":
      return !api.isDemoMode();
    case "desktop-not-demo":
      return api.isDesktop() && !api.isDemoMode();
    case "desktop-or-demo":
      return api.isDesktop() || api.isDemoMode();
    default:
      return true;
  }
}

/** 当前环境下渲染的节（顺序同注册表）。 */
export function visibleSettingsSections(): SettingsSectionSpec[] {
  return SETTINGS_SECTIONS.filter((section) => sectionVisible(section.availability));
}

/**
 * 指定 id 的节在当前环境下是否真的会渲染。
 *
 * 给「跳到某一节」的深链入口用（例如失败动作里的「检查更新代理」跳
 * `/settings#settings-updates`）：目标节不可见时 `SettingsToc` 找不到节点会静默放弃，
 * 结果就是一个点了没反应的按钮，所以调用方必须先问这一句。未知 id 一律 `false`
 * （拼错 id 的深链同样不该渲染按钮）。
 */
export function isSectionVisible(id: string): boolean {
  const section = SETTINGS_SECTIONS.find((entry) => entry.id === id);
  return section ? sectionVisible(section.availability) : false;
}

/** 搜索归一化：去首尾空白 + 小写。中文没有大小写，但英文关键词要能大小写不敏感地命中。 */
export function normalizeQuery(raw: string): string {
  return raw.trim().toLowerCase();
}

/**
 * 单节是否命中关键词。
 *
 * 标题、行标题、同义词三者**同权**：用户搜「开机」命中的是行标题，
 * 搜「外观」命中的是节标题，搜「令牌」命中的是同义词，三者都不该被区别对待。
 */
export function sectionMatches(section: SettingsSectionSpec, query: string): boolean {
  const needle = normalizeQuery(query);
  if (!needle) return true;
  const haystack = [section.title, ...section.rows, ...section.keywords]
    .join("\n")
    .toLowerCase();
  return haystack.includes(needle);
}

/** 按关键词过滤；空关键词返回全部（= 清空搜索即恢复）。 */
export function filterSections(
  sections: SettingsSectionSpec[],
  query: string,
): SettingsSectionSpec[] {
  const needle = normalizeQuery(query);
  if (!needle) return sections;
  return sections.filter((section) => sectionMatches(section, needle));
}

export interface SettingsGrouped {
  group: SettingsGroupSpec;
  sections: SettingsSectionSpec[];
}

/** 按固定分组顺序分组；空组不返回（搜索把某组全过滤掉时，组标题也不该留）。 */
export function groupSettingsSections(sections: SettingsSectionSpec[]): SettingsGrouped[] {
  const grouped: SettingsGrouped[] = [];
  for (const group of SETTINGS_GROUPS) {
    const own = sections.filter((section) => section.group === group.id);
    if (own.length > 0) grouped.push({ group, sections: own });
  }
  return grouped;
}

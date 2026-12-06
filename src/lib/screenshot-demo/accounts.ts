import { displayName } from "../account-display";
import { normalizeVariant } from "../variant";
import type {
  AccountMark,
  AccountMeta,
  AppStatus,
  AutoRotateConfig,
  CodeBuddyCliStatus,
  CodeBuddyCliSwitchResult,
  CodeBuddyCnIdeStatus,
  DisplayField,
  GithubConfig,
  JetbrainsStatus,
  RefreshActivityOutcome,
  RefreshActivitySnapshot,
  RotateStatus,
  SessionGroupClient,
  SessionGroupDetail,
  VscodeExtStatus,
} from "../types";

/**
 * 账号与客户端演示数据：账号库 fixture、时间辅助函数、页面上下文类型，以及账号/客户端状态分发。
 *
 * 该文件同时是演示数据的「基底」：credits / sessions / settings 都从这里取账号 fixture 与时间函数，
 * DemoContext 由 index 组装，避免各域重复拼装上下文。
 */

/** 演示响应分发上下文：index 每次请求组装一次，各域只读。 */
export interface DemoContext {
  demoAccounts: AccountMeta[];
  appStatus: AppStatus;
  activeIndex: number;
  cliStatus: CodeBuddyCliStatus;
  config: AutoRotateConfig;
  rotateStatus: RotateStatus;
  githubConfig: GithubConfig;
  groupClient: SessionGroupClient | undefined;
  groupScope: "cn" | "ai" | null;
  demoGroups: SessionGroupDetail[];
}

export const ACCOUNT_DEMO_COMMANDS = [
  "get_status",
  "get_accounts",
  "get_refresh_activity",
  "get_codebuddy_cli_status",
  "get_codebuddy_cn_ide_status",
  "get_codebuddy_ide_status",
  "get_vscode_ext_status",
  "get_jetbrains_status",
  "switch_codebuddy_cli_account",
  "update_account_display",
] as const;

// 演示数据按档位分组：前七条是国内版 fixture，后两条是国际版。国内版刻意覆盖“正常 /
// 需重新登录 / 已确认吊销 / 企业不限量 / 企业配额 + 令牌过期 / 积分取数失败 / 多积分包”
// 七种卡片形态；国际版补“7 天内到期 / 正常”两态，供账号页与总览页同时演示。
export const intlAccountA: AccountMeta = { id: "demo-account-ai-a", uid: "demo-intl-001", email: "intl-a@example.com", nickname: "国际版 A", enterpriseName: "Demo Workspace", expiresAt: 0, refreshExpiresAt: 0, refreshedAt: 0, createdAt: 0, lastUsedAt: Date.now() - 5 * 3_600_000, lastUsedClient: "codebuddy-ide", needsRelogin: false, needsReloginReason: null, variant: "ai" };
const intlAccountB: AccountMeta = { id: "demo-account-ai-b", uid: "demo-intl-002", email: "intl-b@example.com", nickname: "国际版 B", enterpriseName: "Demo Workspace", expiresAt: 0, refreshExpiresAt: 0, refreshedAt: 0, createdAt: 0, lastUsedAt: Date.now() - 2 * 86_400_000, lastUsedClient: "jetbrains", needsRelogin: false, needsReloginReason: null, variant: "ai" };

export const accounts: AccountMeta[] = [
  // A：正常主力号，带一条 2 小时后到期的标记（R5-04）与「官方客户端在用」的跳过原因。
  { id: "demo-account-a", uid: "demo-user-001", email: "test-a@example.com", nickname: "测试 A", phoneNumber: "138 0013 8001", note: "主力账号", enterpriseName: "Demo Workspace", expiresAt: 0, refreshExpiresAt: 0, refreshedAt: 0, createdAt: 0, lastUsedAt: Date.now() - 3 * 86_400_000, lastUsedClient: "workbuddy", needsRelogin: false, needsReloginReason: null, variant: "cn", refreshOutcome: "active_client", mark: { text: "即将限额", color: "warning", createdAt: Date.now(), expiresAt: Date.now() + 2 * 3_600_000 } },
  // B：未确认的需重登（灰徽标），同时被排除在保活名单外。
  { id: "demo-account-b", uid: "demo-user-002", email: "test-b@example.com", nickname: "测试 B", phoneNumber: "138 0013 8002", note: "备用号", displayField: "note", enterpriseName: "Demo Workspace", expiresAt: 0, refreshExpiresAt: 0, refreshedAt: 0, createdAt: 0, lastUsedAt: Date.now() - 26 * 3_600_000, lastUsedClient: "codebuddy-ide", needsRelogin: true, needsReloginReason: "刷新令牌已失效，请重新登录", variant: "cn" },
  // C：已确认吊销（红徽标 + 不再重试）。
  { id: "demo-account-c", uid: "demo-user-003", email: "test-c@example.com", nickname: "测试 C", enterpriseName: "Demo Workspace", expiresAt: 0, refreshExpiresAt: 0, refreshedAt: 0, createdAt: 0, lastUsedAt: Date.now() - 9 * 3_600_000, lastUsedClient: "vscode", needsRelogin: true, needsReloginConfirmed: true, needsReloginReason: "续期被拒（code=12153）", refreshOutcome: "revoked", variant: "cn" },
  // D：企业版不限量（limitNum=-1），无积分包。
  { id: "demo-account-d", uid: "demo-user-004", email: "test-d@example.com", nickname: "测试 D", enterpriseName: "Demo Workspace", expiresAt: 0, refreshExpiresAt: 0, refreshedAt: 0, createdAt: 0, lastUsedAt: Date.now() - 4 * 86_400_000, lastUsedClient: "cli", needsRelogin: false, needsReloginReason: null, variant: "cn", isEnterprise: true },
  // E：企业版有限配额 + 令牌已过期（同一张卡演示“企业配额”与“已过期”两态）。
  { id: "demo-account-e", uid: "demo-user-006", email: "test-e@example.com", nickname: "企业账号 E", enterpriseName: "Demo Workspace", expiresAt: 0, refreshExpiresAt: 0, refreshedAt: 0, createdAt: 0, lastUsedAt: Date.now() - 2 * 86_400_000, lastUsedClient: "jetbrains", needsRelogin: false, needsReloginReason: null, variant: "cn", isEnterprise: true, refreshOutcome: "gateway_rejected" },
  // F：积分取数失败（503），卡片显示失败原因与重试入口；签到也失败。
  { id: "demo-account-f", uid: "demo-user-007", email: "test-f@example.com", nickname: "新同事账号", enterpriseName: "Demo Workspace", expiresAt: 0, refreshExpiresAt: 0, refreshedAt: 0, createdAt: 0, lastUsedAt: Date.now() - 5 * 3_600_000, lastUsedClient: "codebuddy-ide", needsRelogin: false, needsReloginReason: null, variant: "cn" },
  // G：18 个积分包 / 四态齐全（未使用灰、正常、临期橙、过期红），并演示“抢锁跳过”。
  { id: "demo-account-matrix", uid: "demo-user-005", email: "test-g@example.com", nickname: "项目备用号", enterpriseName: "Demo Workspace", expiresAt: 0, refreshExpiresAt: 0, refreshedAt: 0, createdAt: 0, lastUsedAt: Date.now() - 12 * 3_600_000, lastUsedClient: "workbuddy", needsRelogin: false, needsReloginReason: null, variant: "cn" },
  intlAccountA,
  intlAccountB,
];

/** 演示模式中的临时 CLI 当前账号，仅存在于本次页面会话。 */
let demoActiveCliAccountId = accounts[0].id;

/**
 * 积分统计里的「当前账号」：后端按账号列表构造 `current_account_ids`（列表内即当前），
 * 前端档位视图只把 `isCurrent` 账号计入「当前剩余」。演示里各档位取一个代表账号，
 * 使国际版视图也有非零的当前剩余；国内版仍只取账号 A，保持既有数值不变。
 */
export const currentAccountIds = new Set([accounts[0].id, intlAccountA.id]);

export function startOfToday(): Date {
  const date = new Date();
  date.setHours(0, 0, 0, 0);
  return date;
}

export function localDate(daysAgo: number): string {
  const date = startOfToday();
  date.setDate(date.getDate() - daysAgo);
  return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
}

export function atLocalTime(daysAgo: number, hour: number, minute: number): number {
  const date = startOfToday();
  date.setDate(date.getDate() - daysAgo);
  date.setHours(hour, minute, 0, 0);
  return date.getTime();
}

export function futureAt(daysAhead: number, hour = 23, minute = 59): number {
  const date = startOfToday();
  date.setDate(date.getDate() + daysAhead);
  date.setHours(hour, minute, 0, 0);
  return date.getTime();
}

/**
 * 每个演示账号的登录凭据时间线。`expiresInHours` 允许为负（令牌已过期）；
 * `refreshedInHours` 同时也是总览页「最近一次成功续期」的输入，刻意让个别账号超过 12h / 72h。
 */
const credentialSeeds: Record<string, { expiresInHours: number; refreshInDays: number; refreshedInHours: number; createdDaysAgo: number }> = {
  "demo-account-a": { expiresInHours: 20 * 24, refreshInDays: 45, refreshedInHours: 2, createdDaysAgo: 45 },
  "demo-account-b": { expiresInHours: 10 * 24, refreshInDays: 30, refreshedInHours: 26, createdDaysAgo: 62 },
  "demo-account-c": { expiresInHours: 30 * 24, refreshInDays: 55, refreshedInHours: 72, createdDaysAgo: 90 },
  "demo-account-d": { expiresInHours: 40 * 24, refreshInDays: 70, refreshedInHours: 6, createdDaysAgo: 120 },
  "demo-account-e": { expiresInHours: -50, refreshInDays: 20, refreshedInHours: 5, createdDaysAgo: 150 },
  "demo-account-f": { expiresInHours: 15 * 24, refreshInDays: 35, refreshedInHours: 0.5, createdDaysAgo: 8 },
  "demo-account-matrix": { expiresInHours: 60 * 24, refreshInDays: 80, refreshedInHours: 8, createdDaysAgo: 180 },
  "demo-account-ai-a": { expiresInHours: 6 * 24 + 1, refreshInDays: 30, refreshedInHours: 11, createdDaysAgo: 50 },
  "demo-account-ai-b": { expiresInHours: 25 * 24, refreshInDays: 60, refreshedInHours: 4, createdDaysAgo: 100 },
};

export function hydratedAccounts(): AccountMeta[] {
  const now = Date.now();
  return accounts.map((account, index) => {
    const seed = credentialSeeds[account.id];
    return {
      ...account,
      expiresAt: seed ? now + seed.expiresInHours * 3_600_000 : futureAt(12 + index * 5, 18, 30),
      refreshExpiresAt: seed ? now + seed.refreshInDays * 86_400_000 : futureAt(40 + index * 7),
      refreshedAt: seed ? now - seed.refreshedInHours * 3_600_000 : atLocalTime(0, 9, 12 + index * 7),
      createdAt: seed ? now - seed.createdDaysAgo * 86_400_000 : atLocalTime(45 + index * 19, 10, 0),
    };
  });
}

/** 演示模式中的临时 CLI 当前账号，仅存在于本次页面会话。 */
export function getDemoActiveCliAccountId(): string {
  return demoActiveCliAccountId;
}

export function setDemoActiveCliAccountId(id: string): void {
  demoActiveCliAccountId = id;
}

export function accountsDemoResponse(
  command: string,
  ctx: DemoContext,
  args?: Record<string, unknown>,
): unknown | undefined {
  const { demoAccounts, appStatus, cliStatus } = ctx;
  switch (command) {
    // 档位随请求回显：两个档位各有一套演示账号，国际版同样回显「运行中 + 当前账号」。
    case "get_status": {
      const variant = normalizeVariant(args?.variant);
      if (variant === "ai") {
        return {
          ...appStatus,
          running: true,
          current: { uid: intlAccountA.uid, nickname: intlAccountA.nickname, email: intlAccountA.email },
          authFile: "/demo/workbuddy-ai/auth.json",
          appPath: "/demo/WorkBuddy AI.app",
          variant,
        };
      }
      return { ...appStatus, variant };
    }
    case "get_accounts": return { accounts: demoAccounts };

    // 总览页「最近一次手动 / 后台续期」：九行覆盖成功、吊销、网关拒绝、抢锁跳过与「只有后台记录」，
    // 让只读演示也能看到真实行形态，而不是清一色“成功”。
    case "get_refresh_activity": {
      const now = Date.now();
      const minute = 60_000;
      const hour = 60 * minute;
      type Row = {
        manual: { ago: number; outcome: RefreshActivityOutcome; reason: string | null } | null;
        auto: { ago: number; outcome: RefreshActivityOutcome; reason: string | null };
      };
      const rows: Row[] = [
        { manual: { ago: 2 * hour, outcome: "refreshed", reason: null }, auto: { ago: 26 * minute, outcome: "refreshed", reason: null } },
        { manual: { ago: 25 * hour, outcome: "refreshed", reason: null }, auto: { ago: 1 * hour, outcome: "revoked", reason: "刷新令牌已失效" } },
        { manual: { ago: 25 * hour, outcome: "revoked", reason: "续期被拒（code=12153）" }, auto: { ago: 3 * hour, outcome: "revoked", reason: "续期被拒（code=12153）" } },
        { manual: null, auto: { ago: 6 * hour, outcome: "refreshed", reason: null } },
        { manual: { ago: 5 * hour, outcome: "gateway_rejected", reason: "网关拒绝（401）" }, auto: { ago: 40 * minute, outcome: "gateway_rejected", reason: "网关拒绝（401）" } },
        { manual: null, auto: { ago: 30 * minute, outcome: "refreshed", reason: null } },
        { manual: { ago: 8 * hour, outcome: "refreshed", reason: null }, auto: { ago: 8 * hour, outcome: "skipped_lock", reason: "另一个进程正在续期，本轮跳过" } },
        { manual: { ago: 11 * hour, outcome: "refreshed", reason: null }, auto: { ago: 16 * hour, outcome: "refreshed", reason: null } },
        { manual: null, auto: { ago: 4 * hour, outcome: "refreshed", reason: null } },
      ];
      return {
        accounts: demoAccounts.map((account, index) => {
          const row = rows[index] ?? rows[0];
          return {
            accountId: account.id,
            lastManual: row.manual === null ? null : { at: now - row.manual.ago, outcome: row.manual.outcome, reason: row.manual.reason },
            lastAuto: { at: now - row.auto.ago, outcome: row.auto.outcome, reason: row.auto.reason },
          };
        }),
      } satisfies RefreshActivitySnapshot;
    }

    case "get_codebuddy_cli_status": return cliStatus;
    // 让演示里存在一个「CodeBuddy IDE 当前账号」：否则 IDE 标记与选中态染色（淡紫）在演示里永远不可见。
    // 取第二个账号，使三张卡各自演示一种形态（A 占位行 / B IDE 选中 / C 查看全部）。
    case "get_codebuddy_cn_ide_status": return {
      installed: true,
      running: true,
      loggedIn: true,
      dataDir: "/demo/codebuddy-cn-ide",
      dbPath: "/demo/codebuddy-cn-ide/state.vscdb",
      dbExists: true,
      appPath: "/demo/CodeBuddy CN.app",
      activeAccountId: demoAccounts[1].id,
      activeAccountName: displayName(demoAccounts[1]),
    } satisfies CodeBuddyCnIdeStatus;
    // 国际版同理：不 mock 会让演示切到「国际版」时落到 default → throw（被 AccountsPage 的
    // try/catch 吞掉），IDE 标记退化成「未接入」——而这正是本轮国际版 IDE 功能在演示页的展示面。
    case "get_codebuddy_ide_status": return {
      installed: true,
      running: true,
      loggedIn: true,
      dataDir: "/demo/codebuddy-ide",
      dbPath: "/demo/codebuddy-ide/state.vscdb",
      dbExists: true,
      appPath: "/demo/CodeBuddy IDE.app",
      activeAccountId: intlAccountA.id,
      activeAccountName: displayName(intlAccountA),
    } satisfies CodeBuddyCnIdeStatus;

    case "get_vscode_ext_status": return {
      installed: true,
      extensionInstalled: true,
      running: false,
      loggedIn: true,
      dataDir: "/demo/Code",
      dbPath: "/demo/Code/User/globalStorage/state.vscdb",
      dbExists: true,
      activeAccountId: demoAccounts[0].id,
      activeAccountName: displayName(demoAccounts[0]),
      detectedFrom: "state",
      statePath: "/demo/vscode_ext.json",
    } satisfies VscodeExtStatus;
    // JetBrains 端默认关闭，但设置页开启后演示页仍会探测；缺少该分支会落到 default → throw，
    // ToolStatusMarks 会静默退化成「未接入」。给一份与其它客户端同形的只读状态。
    case "get_jetbrains_status": return {
      installed: true,
      pluginInstalled: true,
      running: false,
      loggedIn: true,
      // 两个配置根：演示数据给全，避免演示页把「只有 JetBrains 根」当成唯一口径。
      configRoots: ["/demo/JetBrains", "/demo/Google"],
      targets: [
        {
          configDir: "PyCharm2026.2",
          pluginInstalled: true,
          running: false,
          loggedIn: true,
          secretPath: "/demo/JetBrains/PyCharm2026.2/options/secret-storage.xml",
        },
      ],
      activeAccountId: demoAccounts[3]?.id ?? null,
      activeAccountName: demoAccounts[3] ? displayName(demoAccounts[3]) : null,
      detectedFrom: "secret-storage",
      statePath: "/demo/jetbrains_ext.json",
    } satisfies JetbrainsStatus;


    case "switch_codebuddy_cli_account": {
      const target = demoAccounts.find((account) => account.id === args?.accountId);
      if (!target) throw new Error("账号不存在");
      setDemoActiveCliAccountId(target.id);
      return { ok: true, configured: true, synced: true, verified: true, activeIndex: demoAccounts.indexOf(target), activeAccountId: target.id, regionChanged: false, cliClosed: false, closedProcessCount: 0, message: "演示切换已完成" } satisfies CodeBuddyCliSwitchResult;
    }
    // 写操作：演示模式下直接改内存里的演示账号，保存后卡片/弹框立即可见。
    case "update_account_display": {
      const target = accounts.find((account) => account.id === args?.accountId);
      if (!target) throw new Error("账号不存在");
      const patch = (args?.patch ?? {}) as {
        note?: string | null;
        displayField?: DisplayField;
        mark?: AccountMark | null;
      };
      if ("note" in patch) {
        const trimmed = typeof patch.note === "string" ? patch.note.trim() : "";
        target.note = trimmed || null;
      }
      if (patch.displayField) target.displayField = patch.displayField;
      // R5-04：标记（对象 = 覆盖保存，null = 解除）；createdAt 与真实后端一样由服务端注入。
      if ("mark" in patch) {
        const incoming = patch.mark;
        target.mark = incoming
          ? { ...incoming, createdAt: Date.now() }
          : null;
      }
      return { ok: true, account: { ...target } };
    }
    default: return undefined;
  }
}
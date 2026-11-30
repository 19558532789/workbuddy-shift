/**
 * 切号弹窗底部摘要的纯逻辑（WorkBuddy / VS Code 插件 / CodeBuddy IDE 共用）。
 *
 * 三个弹窗的「将复制 / 将同步 / 覆盖风险」文案完全一致，差异只有三处：未选择任何会话时的
 * 补充说明（CodeBuddy IDE 国际版要提示确认后会重启或打开 IDE），以及**会话动作的说法**
 * ——新版 CodeBuddy IDE 的会话其实是「迁移」（改归属，源账号立刻看不到），不能写「复制」。
 */

export interface SwitchAccountSummaryInput {
  /** 勾选要处理的会话数（复制 / 迁移开关打开时才 > 0）。 */
  copyCount: number;
  /** 勾选要同步的关联会话数。 */
  syncCount: number;
  /** 其中会覆盖目标账号完整内容的同步项数。 */
  overwriteCount: number;
  /**
   * 会话动作的说法：CodeBuddy IDE 传「迁移」（源账号不再显示这些会话），其余客户端用默认
   * 的「复制」（真复制，源会话保留）。
   */
  copyVerb?: string;
  /** 「未选择复制/迁移或同步会话」时的补充说明；缺省用通用文案。 */
  idleHint?: string;
}

export interface SwitchAccountSummary {
  /** 主摘要：将复制 / 将同步 / 本次仅切换账号。 */
  main: string;
  /** 次摘要：覆盖风险或未选择说明；无内容时为 null。 */
  sub: string | null;
}

/** 切号弹窗里「会话动作」的界面用词（tab 标题 / 开关标题 / 摘要动词）。 */
export interface SessionActionLabels {
  /** 摘要里的动词：「复制」/「迁移」。 */
  copyVerb: string;
  /** tab 标题：「复制会话」/「迁移会话到目标账号」。 */
  copyTitle: string;
  /** 开关标题（比 tab 标题更完整的一句话）。 */
  copyPanelTitle: string;
}

/**
 * 会话动作的用词：**唯一**一处决定「复制」还是「迁移」。
 *
 * 新版 CodeBuddy IDE 的会话写在新版会话库里，切号走 `UPDATE user_id`（**迁移**：源账号立刻
 * 看不到这些会话）；VS Code 插件侧是真复制（副本，源会话保留）。同一个词在两处含义相反，
 * 用户会以为源账号还留着（审计 F1）。
 *
 * 为什么不写成弹窗里的三个内联三元：那样把任一处改成恒「复制」（界面退回「复制」）时，
 * 弹窗又渲染不出来（Radix Portal 在 `renderToStaticMarkup` 下是空串），没有任何用例会红。
 * 收到这里以后，三处文案共用一份可测的映射。
 *
 * 参数用字面量联合而**不** import `@/components/client-switch-account-types`：`src/lib` 不
 * 反向依赖组件层；将来新增客户端时这里会编译报错，逼着先确定它的动作语义。
 */
export function sessionActionLabels(client: "vscode" | "codebuddy-ide"): SessionActionLabels {
  return client === "vscode"
    ? { copyVerb: "复制", copyTitle: "复制会话", copyPanelTitle: "复制会话到目标账号" }
    : { copyVerb: "迁移", copyTitle: "迁移会话到目标账号", copyPanelTitle: "迁移会话到目标账号" };
}

export function switchAccountSummary({
  copyCount,
  syncCount,
  overwriteCount,
  copyVerb = "复制",
  idleHint,
}: SwitchAccountSummaryInput): SwitchAccountSummary {
  const main =
    copyCount > 0 && syncCount > 0
      ? `将${copyVerb} ${copyCount} 个、同步 ${syncCount} 个关联会话`
      : copyCount > 0
        ? `将${copyVerb} ${copyCount} 个会话`
        : syncCount > 0
          ? `将同步 ${syncCount} 个关联会话`
          : "本次仅切换账号";
  const sub =
    overwriteCount > 0
      ? `其中 ${overwriteCount} 个会替换目标账号的完整内容`
      : copyCount === 0 && syncCount === 0
        ? (idleHint ?? `未选择${copyVerb}或同步会话`)
        : copyCount === 0
          ? `未选择${copyVerb}会话`
          : syncCount === 0
            ? "未选择同步会话"
            : null;
  return { main, sub };
}

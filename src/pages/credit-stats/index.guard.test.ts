import { describe, expect, it } from "vitest";

/**
 * 积分页的**源码级回归锁**。
 *
 * 为什么不是渲染测试：本仓 vitest 是 `environment: "node"`、`include: ["src/**\*.test.ts"]`，
 * 没有 jsdom / happy-dom / @testing-library，`CreditStatsPage`（含 store、effect、Radix
 * 弹窗）无法在这里挂载。真正能跑的断言只有「纯逻辑」与「源码形状」，这一组锁的是两条
 * **已经发生过**的回归，字符串级断言足够稳定（要么在、要么不在）。
 *
 * 两条回归：
 * 1. **陈旧 `creditMap`**：曾经在每次加载时从全局 store 的 `creditMap` 重算失败，
 *    而 `loadCredits` 只补未缓存的 id——已存在的失败条目不会被重查，于是「本轮根本没发起
 *    查询」也会把上一次的失败文案与按钮显示出来。修法：不读全局 store，只吃本轮 stats
 *    返回的 `officialUsage.errors[]`。
 * 2. **后台补采覆盖前台错误**：成功路径曾经无 `if (!background)` 守卫地写错误条，
 *    后台 tick 会用积分失败文案盖掉前台已有的别的错误。修法：成功路径不写错误条。
 */
/**
 * 读页面源码：用 Vite 的 `?raw` 导入（本仓 `src/vite-env.d.ts` 已引 `vite/client` 类型），
 * 避免依赖 `node:fs` 的 @types（本仓没装 `@types/node`，直接 `import "node:fs"` 会挂 typecheck）。
 */
const SOURCE = (
  import.meta.glob("./index.tsx", { query: "?raw", import: "default", eager: true }) as Record<
    string,
    string
  >
)["./index.tsx"];

describe("积分页源码级约束", () => {
  it("不读全局 store 的 creditMap 来重算失败（陈旧状态回归）", () => {
    expect(SOURCE).not.toContain("getState().creditMap");
    // 只允许把 creditMap 当数据传给明细组件，不能当失败来源。
    expect(SOURCE).not.toContain("findCreditFailure(useAccountsStore");
  });

  it("失败动作只从本轮 stats 的 errors[] 派生", () => {
    expect(SOURCE).toContain("findCreditFailure(failureSource?.errors)");
  });

  it("成功路径不写错误条（后台补采不得覆盖前台错误）", () => {
    // 取「拿到本轮统计」到「进入 catch」之间的代码：这段是成功路径。
    const start = SOURCE.indexOf("await loadCreditStatistics(refresh)");
    const end = SOURCE.indexOf("} catch (cause) {", start);
    expect(start).toBeGreaterThan(-1);
    expect(end).toBeGreaterThan(start);
    const successPath = SOURCE.slice(start, end);
    expect(successPath).not.toContain("setError(");
    expect(successPath).not.toContain("setLoadFailure(");
  });

  it("catch 分支写错误条时带 !background 守卫（与既有约定一致）", () => {
    const guarded = "if (!background) {";
    const catchAt = SOURCE.indexOf("} catch (cause) {", SOURCE.indexOf("await loadCreditStatistics"));
    const block = SOURCE.slice(catchAt, catchAt + 400);
    expect(block).toContain(guarded);
    expect(block).toContain("setError(api.asError(cause));");
  });
});

/**
 * 「记住上次看的角度」的源码级回归锁。
 *
 * 2026-12-02 实证：这几项只存在于自用分支、从没进过上游，用户换成上游包后账号筛选、
 * 子 Tab、档位/客户端筛选全部退回默认，折叠区更是从来没被记住过（历史上任何版本都
 * 没出现过受控 `Accordion`）。这一组锁住「受控 + 绑定偏好」的形状，防止再被改回
 * `useState`/`defaultValue` 而悄悄丢掉记忆能力。
 */
describe("积分页：筛选与折叠状态的持久化约束", () => {
  it("档位与客户端筛选走持久化偏好，不再用裸 useState", () => {
    expect(SOURCE).not.toContain('useState<StatsVariantView>("all")');
    expect(SOURCE).not.toContain('useState<CreditClientKey>("all")');
    expect(SOURCE).toContain("usePersistedPreferenceState(VARIANT_VIEW_PREFERENCE)");
    expect(SOURCE).toContain("usePersistedPreferenceState(CLIENT_VIEW_PREFERENCE)");
  });

  it("折叠区是受控组件：value/onValueChange 绑定偏好，不能用 defaultValue", () => {
    expect(SOURCE).toContain("usePersistedPreferenceState(ACCORDION_PREFERENCE)");
    expect(SOURCE).toContain("value={openSections}");
    expect(SOURCE).toContain("onValueChange={");
    expect(SOURCE).not.toContain('defaultValue={["account-usage"]}');
    expect(SOURCE).not.toContain('defaultValue={["account-usage", "models", "resources"]}');
  });

  it("折叠区默认全展开，且偏好键只认三个已知区块", () => {
    // 默认值必须来自 `ACCORDION_SECTIONS`，不能手写一个子集（否则首次进入又是收起状态）。
    expect(SOURCE).toContain("fallback: [...ACCORDION_SECTIONS]");
    expect(SOURCE).toContain(
      'const ACCORDION_SECTIONS = ["account-usage", "models", "resources"] as const;',
    );
    expect(SOURCE).toContain('key: "workbuddy-shift.credit-stats.sections"');
  });

  it("折叠区空数组（全部收起）原样保存，解析走可单测的纯函数", () => {
    // 不能用「空数组视为无效 → 回退默认」的写法，否则「收起全部」下次进页又全展开。
    expect(SOURCE).toContain("parse: (raw) => parseSectionList(raw, ACCORDION_SECTIONS)");
    expect(SOURCE).toContain("setOpenSections(sanitizeSectionList(next, ACCORDION_SECTIONS))");
  });
});

/**
 * T6.1 的源码级锁：**派生展示值的路径不许写存储**。
 *
 * 页面无法在本仓挂载（node 环境、无 jsdom），所以「渲染时的写入」用源码形状来锁：
 * 只要 `setClientViewPreference` 从没被**直接调用**、且唯一出现的位置是菜单的
 * `onChange`，就不存在「加载期 / 数据暂缺时顺手改写偏好」的代码路径。
 * 行为侧的复现在 `memory.test.ts` 的「T6.1 复现」用例里。
 */
describe("积分页：客户端筛选的派生不写存储（T6.1 源码级锁）", () => {
  it("客户端展示值由纯函数派生，不再有归一成 all 的 effect", () => {
    expect(SOURCE).toContain("resolveClientView(clientViewPreference, clientOptions)");
    // 旧实现：effect 里 `setClientView("all")`——clientOptions 为空时覆盖用户偏好。
    expect(SOURCE).not.toContain('setClientView("all")');
    expect(SOURCE).not.toContain('if (!clientOptions.some((option) => option.key === clientView))');
  });

  it("偏好写入只发生在用户点菜单时（setter 从不被直接调用）", () => {
    expect(SOURCE).not.toMatch(/setClientViewPreference\(/);
    expect(SOURCE).toContain("onChange={setClientViewPreference}");
    // 偏好读取与写入仍是同一套 `persisted-preference`，没有第二个偏好存储。
    expect(SOURCE).toContain("usePersistedPreferenceState(CLIENT_VIEW_PREFERENCE)");
  });
});

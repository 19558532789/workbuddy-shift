import { useEffect, useState } from "react";
import { Accordion } from "@/components/ui/accordion";
import { Button } from "@/components/ui/button";
import { CardContent } from "@/components/ui/card";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { useKeepaliveStatus } from "@/hooks/use-keepalive-status";
import * as api from "@/lib/api";
import type { AccountMeta, CheckinConfig, KeepaliveStateSnapshot } from "@/lib/types";
import { cn } from "@/lib/utils";
import { useAccountsStore } from "@/stores/accounts";

import { AccountToggleList, useCheckinConfig } from "./auto-checkin-card";
import {
  CHECKIN_KEEPALIVE_DEFAULT_KEYS,
  CHECKIN_NUMBER_FIELDS,
  defaultChanges,
  pickCheckinDefaults,
  type DefaultFieldSpec,
} from "./helpers";
import { describeCurrentProcess, describeHealth, type StatusLine } from "./keepalive-state";
import { AccordionSettingsRow, INSET_PANEL, NumberSettingRow, SettingsFieldRow, SettingsGroup } from "./rows";
import { RestoreDefaultsRow } from "./restore-defaults";

/**
 * 「保活频率」档位（Q1，已拍板不得再改）。
 *
 * `hours === null` 表示「关闭后台保活」：底层不是一个神奇的间隔值，而是
 * `keepalive_days = 0`（配合保存时盖上的 `keepalive_policy_version >= 2`，
 * 见 `keepalive_user_disabled`）。其余三档只写 `keepalive_max_idle_hours`。
 *
 * 出厂默认是 72h（决策 #19，原默认 12h）；12h / 4h 是用户显式可选的更密档位，
 * 不属于默认值。老盘上固化的 12h 由 core 读路径保守迁移到 72h（显式选过的其它值保留）。
 */
const KEEPALIVE_FREQUENCY_TIERS = [
  { value: "off", label: "关闭", hours: null },
  { value: "72", label: "保守 72h", hours: 72 },
  { value: "12", label: "标准 12h", hours: 12 },
  { value: "4", label: "积极 4h", hours: 4 },
] as const;

type TierValue = (typeof KEEPALIVE_FREQUENCY_TIERS)[number]["value"];

/**
 * 「续期间隔低于 6 小时」的常驻风险文案（Q1 决策 3：静态、不弹窗、不阻断保存）。
 *
 * 为什么不阻断：这是用户显式选择的频率，阻断等于把这个旋钮变成「只能调到 6 小时」。
 * 文案只负责把代价说清楚——单账号每天最多 24 次请求，上游风控与 refresh token
 * 轮换压力都随之上来。
 */
const HIGH_FREQUENCY_WARNING =
  "低于 6 小时属于高频续期：单账号每天最多会续期 24 次，上游风控与 refresh token 轮换压力显著上升，账号更容易掉登录。只是不想令牌过期的话，「保守 72h」已经足够。此提示不会阻止保存。";

/**
 * 当前配置落在哪一档。
 *
 * `keepalive_days <= 0` 优先判成「关闭」——那是唯一的关闭语义；间隔落在 72 / 12 / 4
 * 之外（用户手改过数字）一律显示「自定义」，绝不四舍五入到最近的档位：显示成某个档位
 * 却在背后写另一个数字，用户下次点这一档就会「点了没反应」。
 */
function keepaliveTier(days: number, hours: number): TierValue | "custom" {
  if (days <= 0) return "off";
  const tier = KEEPALIVE_FREQUENCY_TIERS.find((entry) => entry.hours === hours);
  return tier && tier.value !== "off" ? tier.value : "custom";
}

/** 档位显示名；「自定义」不是可选项，只在触发器上显示。 */
function tierLabel(value: TierValue | "custom"): string {
  const tier = KEEPALIVE_FREQUENCY_TIERS.find((entry) => entry.value === value);
  return tier ? tier.label : "自定义";
}

/**
 * 本卡负责的「恢复默认」字段（Q22 卡片级确认逐条列出会变的字段）。
 *
 * 顺序与卡内行顺序一致；只列本卡真正写回的键（签到时间段与签到名单不在这里）。
 */
const KEEPALIVE_DEFAULT_FIELDS = [
  { key: "keepalive_max_idle_hours", label: "续期间隔" },
  { key: "keepalive_only_when_due", label: "仅在临期时续期" },
  { key: "keepalive_days", label: "保活阈值" },
  { key: "keepalive_shard_days", label: "分摊天数" },
  { key: "lazy_refresh_hours", label: "惰性刷新" },
  { key: "keepalive_excluded_account_ids", label: "参与保活的账号" },
] as const satisfies readonly DefaultFieldSpec[];

/**
 * 「保活与续期」卡（Q2 从「自动签到」卡里拆出来的独立卡片，Q1/Q5 在此落档位与排除名单）。
 *
 * # 为什么拆
 *
 * 保活与「启用自动签到」开关没有耦合：`keepalive_user_disabled` 只看 `keepalive_days`
 * （<=0 且 `policy_version>=2` 才关），**不看** `enabled`。两件事塞在同一张卡里并列，
 * 用户会理所当然地以为「关掉自动签到就停了保活」，而保活/续期恰恰是账号不被上游回收的
 * 唯一机制——这个误解的代价是掉登录。拆卡后两张卡各自说清自己管什么。
 *
 * # 为什么复用签到卡的控制器
 *
 * `saveAutoCheckinConfig` 是整份配置写回，两个独立的 autosave 实例会各自持有一份旧快照
 * 并互相覆盖（详见 `CheckinConfigScope` 的注释）。这里只消费
 * `CheckinConfigScope` 提供的那一个控制器，不自己 `useConfigAutosave`。
 *
 * # 为什么两份排除名单各存一份
 *
 * 签到的 `excluded_account_ids` 与保活的 `keepalive_excluded_account_ids` **刻意不共用**
 * （Q5）：老用户「关掉签到」的账号可能正是他最在意的那个（签到关掉但登录要保住）。
 * 复用会让升级瞬间把那些账号的保活一起停掉，而停保活的代价是掉登录。两张卡的名单区
 * 因此各写一句「与另一项无关」。
 */
export function KeepaliveCard() {
  const autosave = useCheckinConfig();
  const { cfg } = autosave;
  /** 参与保活的账号列表与签到卡共用同一个账号 store（为空时补拉一次）。 */
  const accounts = useAccountsStore((s) => s.accounts);
  const fetchAll = useAccountsStore((s) => s.fetchAll);
  /** 手风琴展开项：目前只有「参与保活的账号」一块。 */
  const [openSections, setOpenSections] = useState<string[]>([]);

  useEffect(() => {
    if (accounts.length === 0) void fetchAll();
  }, [accounts.length, fetchAll]);

  /**
   * 「恢复默认」只回填本卡负责的字段。
   *
   * 默认值一律取自后端回包的 `defaults`（前端不硬编码）：整份回填会把签到时间段与签到
   * 名单一起改掉，那属于另一张卡的职责。
   */
  function restoreKeepaliveDefaults() {
    const current = autosave.draft();
    const patch = pickCheckinDefaults(cfg?.defaults, CHECKIN_KEEPALIVE_DEFAULT_KEYS);
    if (!current || Object.keys(patch).length === 0) return;
    autosave.updateDraft({ ...current, ...patch });
    autosave.enqueueSave(patch, { title: "已恢复默认保活参数" });
  }

  /**
   * 档位切换：一次落盘写完「间隔 + 必要时补上到期阈值」。
   *
   * 从「关闭」切回任一档位时必须同时写一个正的 `keepalive_days`，否则配置仍然是「关闭」，
   * 用户会看到「选了标准却什么都没发生」。那个值只取后端下发的出厂默认（`cfg.defaults`）：
   * 前端不硬编码数字；旧后端没有 `defaults` 时不动阈值，由卡内常驻说明引导用户自己填。
   */
  function onFrequencyChange(value: string) {
    const current = autosave.draft();
    if (!current) return;
    const tier = KEEPALIVE_FREQUENCY_TIERS.find((entry) => entry.value === value);
    if (!tier) return;
    if (tier.hours === null) {
      if (current.keepalive_days === 0) return;
      autosave.updateDraft({ ...current, keepalive_days: 0 });
      autosave.enqueueSave({ keepalive_days: 0 }, { title: "已关闭后台保活" });
      return;
    }
    const patch: Partial<CheckinConfig> = {};
    if (current.keepalive_max_idle_hours !== tier.hours) {
      patch.keepalive_max_idle_hours = tier.hours;
    }
    if (current.keepalive_days <= 0) {
      const fallback = cfg?.defaults?.keepalive_days;
      if (fallback !== undefined && fallback > 0) patch.keepalive_days = fallback;
    }
    if (Object.keys(patch).length === 0) return;
    autosave.updateDraft({ ...current, ...patch });
    autosave.enqueueSave(patch, { title: `保活频率已切换为「${tier.label}」` });
  }

  /** 「仅在临期时续期」：切换即落盘，与其它参数共用同一条提交链。 */
  function onOnlyWhenDueChange(onlyWhenDue: boolean) {
    const current = autosave.draft();
    if (!current) return;
    autosave.updateDraft({ ...current, keepalive_only_when_due: onlyWhenDue });
    autosave.enqueueSave(
      { keepalive_only_when_due: onlyWhenDue },
      { title: onlyWhenDue ? "已改为仅在临期时续期" : "已恢复按续期间隔定时续期" },
    );
  }

  /**
   * 逐账号参与开关：切换即落盘，提交**保活**那份名单。
   *
   * 名单从当前显示草稿派生（连续切换不会互相覆盖），与签到那份互不影响。
   */
  function onKeepaliveParticipationChange(account: AccountMeta, allowed: boolean) {
    const current = autosave.draft();
    if (!current) return;
    const excluded = new Set(current.keepalive_excluded_account_ids ?? []);
    if (allowed) excluded.delete(account.id);
    else excluded.add(account.id);
    const next = [...excluded];
    autosave.updateDraft({ ...current, keepalive_excluded_account_ids: next });
    autosave.enqueueSave({ keepalive_excluded_account_ids: next });
  }

  const excludedIds = new Set(cfg?.keepalive_excluded_account_ids ?? []);
  const excludedCount = accounts.filter((account) => excludedIds.has(account.id)).length;

  return (
    <SettingsGroup id="settings-keepalive" title="保活与续期">
      <CardContent className="space-y-0 p-0">
        {/* Q15：后台保活状态置顶——它是这张卡唯一能回答「不打开窗口时到底在不在保活」的地方，
            而且必须在配置读取失败时也能显示（因此放在 `cfg` 三元表达式之外）。 */}
        <KeepaliveStatusRows keepaliveDisabled={cfg ? cfg.keepalive_days <= 0 : false} />
        {cfg ? (
          <div className="py-1">
            <SettingsFieldRow
              label="保活频率"
              description="每个账号两次续期之间的间隔。选「关闭」= 不再后台主动保活（手动「续期」仍可用）。"
              htmlFor="ka-frequency"
            >
              <Select value={keepaliveTier(cfg.keepalive_days, cfg.keepalive_max_idle_hours)} onValueChange={onFrequencyChange}>
                <SelectTrigger id="ka-frequency" size="sm" className="w-full sm:w-40" aria-label="保活频率">
                  <SelectValue>{tierLabel(keepaliveTier(cfg.keepalive_days, cfg.keepalive_max_idle_hours))}</SelectValue>
                </SelectTrigger>
                <SelectContent>
                  {KEEPALIVE_FREQUENCY_TIERS.map((tier) => (
                    <SelectItem key={tier.value} value={tier.value}>
                      {tier.label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </SettingsFieldRow>
            {cfg.keepalive_days <= 0 ? (
              <p className="px-4 pb-2 text-xs leading-4 text-warning sm:px-5">
                后台保活当前是关闭状态：后台轮次不会刷新任何账号（手动「续期」仍可触发）。
                把「保活频率」选回任意档位，或在「保活阈值」里填一个大于 0 的天数即可恢复。
              </p>
            ) : null}
            <NumberSettingRow
              id="ka-keep-idle"
              spec={CHECKIN_NUMBER_FIELDS.keepalive_max_idle_hours}
              description="小时；距上次续期超过这个时长才做一次保活（1–720，出厂 72）。它只控制「多久没活动才续」，不影响到期维度：到期仍按 min(保活阈值, 寿命×25%) + 3 天硬兜底判定。"
              value={autosave.numDraft.keepalive_max_idle_hours ?? String(cfg.keepalive_max_idle_hours)}
              onChange={(text) => autosave.onNumberChange("keepalive_max_idle_hours", text)}
              onCommit={(raw, successTitle) =>
                autosave.onNumberCommit("keepalive_max_idle_hours", raw, successTitle)
              }
              defaultValue={cfg.defaults?.keepalive_max_idle_hours}
              disabled={autosave.saving}
            />
            {belowSixHours(cfg, autosave.numDraft.keepalive_max_idle_hours) ? (
              <p className="px-4 pb-2 text-xs leading-4 text-warning sm:px-5">{HIGH_FREQUENCY_WARNING}</p>
            ) : null}
            <SettingsFieldRow
              label="仅在临期时续期"
              description="开启后不再按「续期间隔」定时续期，只在剩余有效期不足「保活阈值」时才续——「续期间隔」这一维度随之失效。默认关闭（与升级前一致）。"
              htmlFor="ka-only-due"
            >
              <Switch
                id="ka-only-due"
                checked={cfg.keepalive_only_when_due}
                onCheckedChange={onOnlyWhenDueChange}
                aria-label="仅在临期时续期"
              />
            </SettingsFieldRow>
            <NumberSettingRow
              id="ka-keep"
              spec={CHECKIN_NUMBER_FIELDS.keepalive_days}
              description="到期前天数（0–90）；0 表示关闭后台保活。"
              value={autosave.numDraft.keepalive_days ?? String(cfg.keepalive_days)}
              onChange={(text) => autosave.onNumberChange("keepalive_days", text)}
              onCommit={(raw, successTitle) => autosave.onNumberCommit("keepalive_days", raw, successTitle)}
              defaultValue={cfg.defaults?.keepalive_days}
              disabled={autosave.saving}
            />
            <NumberSettingRow
              id="ka-shard"
              spec={CHECKIN_NUMBER_FIELDS.keepalive_shard_days}
              description="把「同一天集中到期」摊到 1–30 个分片日上；只作用于到期维度，闲置到期的账号不看分片。"
              value={autosave.numDraft.keepalive_shard_days ?? String(cfg.keepalive_shard_days)}
              onChange={(text) => autosave.onNumberChange("keepalive_shard_days", text)}
              onCommit={(raw, successTitle) =>
                autosave.onNumberCommit("keepalive_shard_days", raw, successTitle)
              }
              defaultValue={cfg.defaults?.keepalive_shard_days}
              disabled={autosave.saving}
            />
            <NumberSettingRow
              id="ka-lazy"
              spec={CHECKIN_NUMBER_FIELDS.lazy_refresh_hours}
              description="小时"
              value={autosave.numDraft.lazy_refresh_hours ?? String(cfg.lazy_refresh_hours)}
              onChange={(text) => autosave.onNumberChange("lazy_refresh_hours", text)}
              onCommit={(raw, successTitle) => autosave.onNumberCommit("lazy_refresh_hours", raw, successTitle)}
              defaultValue={cfg.defaults?.lazy_refresh_hours}
              disabled={autosave.saving}
            />
            <p className="px-4 pb-2 text-xs leading-4 text-muted-foreground sm:px-5">
              独立于自动签到，由保活参数单独控制。桌面端和 WebUI 服务启动时检查一次，之后按配置的检查间隔运行：
              每 15 分钟扫描一次、到期才续期，空轮不发请求也不写日志。两端共用同一把保活文件锁，抢不到的那一轮静默跳过。
            </p>
            <div className="mx-4 sm:mx-5">
              <RestoreDefaultsRow
                description="把续期间隔、仅临期开关、保活阈值、分摊天数、参与名单与惰性刷新恢复为出厂默认（不改动签到参数）。"
                disabled={autosave.saving || !cfg.defaults}
                onRestore={restoreKeepaliveDefaults}
                changes={defaultChanges(KEEPALIVE_DEFAULT_FIELDS, cfg, cfg.defaults)}
              />
            </div>

            {/* 参与保活的账号（Q5）：与签到的「参与自动签到的账号」是**两份独立名单**。
                名单里的账号在后台轮次与手动「续期」里都会被跳过（0 请求），但账号卡片上的
                单账号「立即续期」永远不受它限制——用户点某个账号就是显式要求续它。 */}
            <Accordion type="multiple" value={openSections} onValueChange={setOpenSections}>
              <AccordionSettingsRow
                value="excluded"
                label="参与保活的账号"
                description="关闭后，后台轮次与手动「续期」都会跳过该账号；账号卡片上的单账号「立即续期」不受影响。本名单只影响保活，与「参与自动签到的账号」无关。"
                divider={false}
                actions={
                  excludedCount > 0 ? (
                    <span className="shrink-0 text-xs tabular-nums text-muted-foreground">
                      已排除 {excludedCount} 个
                    </span>
                  ) : undefined
                }
              >
                <div className={INSET_PANEL}>
                  <AccountToggleList
                    accounts={accounts}
                    excludedIds={excludedIds}
                    excludedLabel="已排除"
                    ariaSuffix="参与保活"
                    emptyText="尚未添加账号，添加后可按账号选择是否参与后台保活"
                    onToggle={onKeepaliveParticipationChange}
                  />
                </div>
              </AccordionSettingsRow>
            </Accordion>
          </div>
        ) : (
          <p className="px-4 py-3 text-sm text-muted-foreground sm:px-5">加载配置中…</p>
        )}
      </CardContent>
    </SettingsGroup>
  );
}

/**
 * 「后台保活状态」的轮询间隔。
 *
 * 60 秒：`lastCycle` 的记录粒度是扫描间隔（15 分钟），轮询更快没有新信息；更慢则
 * 「上次 14:32」与健康判据在用户盯着的这段时间里会明显滞后。
 */
const KEEPALIVE_STATE_POLL_MS = 60_000;

/** 状态值：按语气给颜色；警告行是唯一允许用 warning 色的地方。 */
function StatusValue({ line }: { line: StatusLine }) {
  return (
    <span
      className={cn(
        "text-xs leading-4 tabular-nums",
        line.tone === "warning" ? "text-warning" : undefined,
        line.tone === "muted" ? "text-muted-foreground" : undefined,
      )}
    >
      {line.text}
    </span>
  );
}

/**
 * 「后台保活状态」区块（Q15）：登录自启 / 当前进程 / 轮次健康三行 + 一句固定说明。
 *
 * # 它回答的问题
 *
 * 用户问的是「不打开软件的情况下有后台自动保活吗」。改造前界面上没有任何地方能验证这件事：
 * 只有两条路径（开机静默启动到托盘 / 启动过且没在托盘点退出），而「关窗口 ≠ 退出」一个字都没写。
 *
 * # 只读
 *
 * 数据来自 `get_keepalive_state`（桌面 invoke / 网页 `GET /api/keepalive/state`），
 * **不触发轮次、不发网络请求、不写状态文件**——所以这里可以放心地 60 秒轮询。
 *
 * # 读不到时
 *
 * 读取失败只在最后补一行灰字，**不**把三行换成红色错误：没有状态文件（老版本、从未跑过、
 * 文件被删）是正常情况，显示「暂无轮次记录」；真失败时保留上一次成功的数据，不让界面闪空。
 */
function KeepaliveStatusRows({ keepaliveDisabled }: { keepaliveDisabled: boolean }) {
  const status = useKeepaliveStatus();
  const [snapshot, setSnapshot] = useState<KeepaliveStateSnapshot | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    async function load() {
      try {
        const next = await api.getKeepaliveState();
        if (cancelled) return;
        setSnapshot(next);
        setError(null);
      } catch (e) {
        if (cancelled) return;
        setError(api.asError(e));
      }
    }
    void load();
    const timer = window.setInterval(() => void load(), KEEPALIVE_STATE_POLL_MS);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, []);

  const desktop = api.isDesktop();
  const startup = status.startupEnabled;
  const pending: StatusLine = { tone: "muted", text: "读取中…" };
  const current = snapshot ? describeCurrentProcess(snapshot) : pending;
  const health = snapshot ? describeHealth(snapshot, keepaliveDisabled) : pending;

  /**
   * 未开启登录自启时的跳转：滚到「外观与交互 → 开机时静默启动到托盘」。
   *
   * 用 `scrollIntoView` 而不是改 hash：设置页的深链（`/settings#settings-startup`）由
   * `SettingsToc` 接管，这里只是一次页内滚动，不该改写地址栏（否则用户点后退会以为没反应）。
   */
  function jumpToStartupSwitch() {
    document.getElementById("settings-startup")?.scrollIntoView({ block: "start" });
  }

  // 登录自启这一行在网页版没有意义：那个开关是桌面端的用户级登录项。
  const startupLine: StatusLine = !desktop
    ? { tone: "muted", text: keepaliveDisabled ? "未开启后台保活" : "由宿主启动策略决定" }
    : startup === true
      ? { tone: "ok", text: "已开启" }
      : startup === false
        ? { tone: "warning", text: "未开启（退出应用后将停止保活）" }
        : pending;

  return (
    <div className="py-1">
      <SettingsFieldRow
        label="登录自启"
        description="开机时静默启动到托盘（桌面端用户级登录项）。没有系统服务，关掉它之后，退出应用就不会再有后台轮次。"
      >
        <div className="flex flex-wrap items-center justify-end gap-2">
          <StatusValue line={startupLine} />
          {desktop && startup === false ? (
            <Button type="button" size="sm" variant="outline" onClick={jumpToStartupSwitch}>
              去开启
            </Button>
          ) : null}
        </div>
      </SettingsFieldRow>
      <SettingsFieldRow
        label="当前进程"
        description="上一轮是谁跑的。显示「由另一进程运行」= 网页版 / Docker 正在保活，不是没在跑。"
      >
        <StatusValue line={current} />
      </SettingsFieldRow>
      <SettingsFieldRow
        label="轮次健康"
        description="超过 2 个扫描间隔没有新轮次才告警。"
        className="border-b-0"
      >
        <StatusValue line={health} />
      </SettingsFieldRow>
      <p className="px-4 pb-2 text-xs leading-4 text-muted-foreground sm:px-5">
        关闭窗口只是隐藏到托盘，保活继续；从托盘「退出」或注销 / 重启后才停止。
      </p>
      {error ? (
        <p className="px-4 pb-2 text-xs leading-4 text-muted-foreground sm:px-5">
          保活状态读取失败：{error}
        </p>
      ) : null}
    </div>
  );
}

/**
 * 续期间隔是否低于 6 小时（含用户正在输入、还没失焦提交的草稿值）。
 *
 * 读取草稿文本而不是只看落盘值：用户把 12 改成 3 的瞬间就该看到风险提示，而不是等失焦
 * 之后。空 / 非数字草稿不算「低于 6」——那时输入框里的值还没有意义（失焦会回退原值）。
 */
function belowSixHours(cfg: CheckinConfig, draftText: string | undefined): boolean {
  const hours = Number(draftText ?? cfg.keepalive_max_idle_hours);
  return Number.isFinite(hours) && hours >= 1 && hours < 6;
}

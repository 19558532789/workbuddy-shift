import { CardContent } from "@/components/ui/card";

import { useCheckinConfig } from "./auto-checkin-card";
import {
  CHECKIN_KEEPALIVE_DEFAULT_KEYS,
  CHECKIN_NUMBER_FIELDS,
  pickCheckinDefaults,
} from "./helpers";
import { NumberSettingRow, SettingsGroup } from "./rows";
import { RestoreDefaultsRow } from "./restore-defaults";

/**
 * 「保活与续期」卡（Q2 从「自动签到」卡里拆出来的独立卡片）。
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
 * # 说明文案
 *
 * 旧文案写死了「之后每小时检查一次」：Q1 会把检查间隔改成可配置（默认 15 分钟），
 * 写死小时数必然过期，所以这里只说「按配置的检查间隔运行」，不写任何具体数字。
 */
export function KeepaliveCard() {
  const autosave = useCheckinConfig();
  const { cfg } = autosave;

  /**
   * 「恢复默认」只回填本卡负责的三个数字参数。
   *
   * 默认值一律取自后端回包的 `defaults`（前端不硬编码）：整份回填会把签到时间段与参与
   * 名单一起改掉，那属于另一张卡的职责。
   */
  function restoreKeepaliveDefaults() {
    const current = autosave.draft();
    const patch = pickCheckinDefaults(cfg?.defaults, CHECKIN_KEEPALIVE_DEFAULT_KEYS);
    if (!current || Object.keys(patch).length === 0) return;
    autosave.updateDraft({ ...current, ...patch });
    autosave.enqueueSave(patch, { title: "已恢复默认保活参数" });
  }

  return (
    <SettingsGroup id="settings-keepalive" title="保活与续期">
      <CardContent className="space-y-0 p-0">
        {cfg ? (
          <div className="py-1">
            <NumberSettingRow
              id="ka-keep"
              spec={CHECKIN_NUMBER_FIELDS.keepalive_days}
              description="到期前天数；0 表示关闭后台保活"
              value={autosave.numDraft.keepalive_days ?? String(cfg.keepalive_days)}
              onChange={(text) => autosave.onNumberChange("keepalive_days", text)}
              onCommit={(raw) => autosave.onNumberCommit("keepalive_days", raw)}
            />
            <NumberSettingRow
              id="ka-keep-idle"
              spec={CHECKIN_NUMBER_FIELDS.keepalive_max_idle_hours}
              description="小时；到期临近或超过此闲置时长时续期"
              value={autosave.numDraft.keepalive_max_idle_hours ?? String(cfg.keepalive_max_idle_hours)}
              onChange={(text) => autosave.onNumberChange("keepalive_max_idle_hours", text)}
              onCommit={(raw) => autosave.onNumberCommit("keepalive_max_idle_hours", raw)}
            />
            <NumberSettingRow
              id="ka-lazy"
              spec={CHECKIN_NUMBER_FIELDS.lazy_refresh_hours}
              description="小时"
              value={autosave.numDraft.lazy_refresh_hours ?? String(cfg.lazy_refresh_hours)}
              onChange={(text) => autosave.onNumberChange("lazy_refresh_hours", text)}
              onCommit={(raw) => autosave.onNumberCommit("lazy_refresh_hours", raw)}
            />
            <p className="px-4 pb-2 text-xs leading-4 text-muted-foreground sm:px-5">
              独立于自动签到，由保活阈值单独控制。桌面端和 WebUI 服务启动时检查一次，之后按配置的检查间隔运行。
              同一账号库的保活轮次共用文件锁。
            </p>
            <div className="mx-4 sm:mx-5">
              <RestoreDefaultsRow
                description="把保活阈值、续期间隔与惰性刷新恢复为出厂默认（不改动签到参数）。"
                disabled={autosave.saving || !cfg.defaults}
                onRestore={restoreKeepaliveDefaults}
              />
            </div>
          </div>
        ) : (
          <p className="px-4 py-3 text-sm text-muted-foreground sm:px-5">加载配置中…</p>
        )}
      </CardContent>
    </SettingsGroup>
  );
}

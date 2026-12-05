import { useState } from "react";
import { CardContent } from "@/components/ui/card";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import {
  CREDIT_REFRESH_INTERVAL_OPTIONS,
  useCreditRefreshIntervalState,
  type CreditRefreshInterval,
} from "@/hooks/use-credit-auto-refresh";
import {
  URGENT_WINDOW_OPTIONS,
  useCreditBarPaletteState,
  useUrgentWindowDaysState,
  type UrgentWindowDays,
} from "@/lib/credit-bar-palette";
import { setSessionsNavEnabled, useSessionsNavEnabled } from "@/lib/nav-prefs";
import { getThemePreference, setThemePreference, type ThemePreference } from "@/lib/theme";
// 会话每页偏好住 `pages/sessions/constants`（列表页与设置页读同一份 key）：两处各写一份
// key 必然漂移，而漂移的症状是「设置里选了 16，列表仍是 8」。这里只 import 纯偏好模块，
// 不引入任何列表组件。
import {
  SESSION_PAGE_SIZE_OPTIONS,
  useSessionPageSizeState,
  type SessionPageSize,
} from "@/pages/sessions/constants";
import { SettingsFieldRow } from "./rows";

/** 积分刷新间隔的展示文案：档位是纯数字 / "off"，页面必须写成用户看得懂的单位。 */
function creditIntervalLabel(value: CreditRefreshInterval): string {
  return value === "off" ? "关闭（仅手动刷新）" : `${value} 分钟`;
}

/** 每页条数的展示文案：`"all"` 不是数字，不能直接拼「条」。 */
function sessionPageSizeLabel(value: SessionPageSize): string {
  return value === "all" ? "全部（不分页）" : `${value} 条`;
}

/** 紧急窗口的展示文案。 */
function urgentWindowLabel(value: UrgentWindowDays): string {
  return `${value} 天`;
}

/**
 * 外观与交互：主题 / 积分条相关偏好 / 会话列表偏好 / 悬浮窗入口开关。
 *
 * Q21 新增的三行（积分刷新间隔、会话每页、紧急窗口）此前都是写死的前端常量：
 * 30 分钟、8 条、24 小时。它们不影响任何后端契约，只存在 localStorage，
 * 因此这里直接读写偏好而不是走配置保存链——保存即时生效，没有「保存失败」这条路径。
 */
export function AppearanceContent() {
  const [theme, setTheme] = useState<ThemePreference>(getThemePreference);
  const sessionsNavEnabled = useSessionsNavEnabled();
  const [creditPalette, setCreditPalette] = useCreditBarPaletteState();
  const [creditInterval, setCreditInterval] = useCreditRefreshIntervalState();
  const [sessionPageSize, setSessionPageSize] = useSessionPageSizeState();
  const [urgentWindowDays, setUrgentWindowDays] = useUrgentWindowDaysState();

  function onThemeChange(value: string) {
    if (value !== "system" && value !== "light" && value !== "dark") return;
    setThemePreference(value);
    setTheme(value);
  }

  function onCreditPaletteChange(value: string) {
    // 收窄成字面量联合会话，TS 直接认成 CreditBarPalette，不需要 `as` 断言。
    if (value === "theme" || value === "traffic") setCreditPalette(value);
  }

  function onCreditIntervalChange(value: string) {
    if (value === "off") setCreditInterval("off");
    else if (value === "10") setCreditInterval(10);
    else if (value === "30") setCreditInterval(30);
    else if (value === "60") setCreditInterval(60);
  }

  function onSessionPageSizeChange(value: string) {
    if (value === "all") setSessionPageSize("all");
    else if (value === "8") setSessionPageSize(8);
    else if (value === "16") setSessionPageSize(16);
    else if (value === "24") setSessionPageSize(24);
  }

  function onUrgentWindowChange(value: string) {
    if (value === "1") setUrgentWindowDays(1);
    else if (value === "3") setUrgentWindowDays(3);
    else if (value === "7") setUrgentWindowDays(7);
  }

  return (
    <CardContent className="space-y-0 p-0">
        <SettingsFieldRow
          label="主题"
          description="选择浅色、深色，或跟随系统外观自动切换"
          htmlFor="appearance-theme"
        >
          <Select value={theme} onValueChange={onThemeChange}>
            <SelectTrigger id="appearance-theme" size="sm" className="w-full sm:w-40" aria-label="主题">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="system">系统</SelectItem>
              <SelectItem value="light">浅色</SelectItem>
              <SelectItem value="dark">深色</SelectItem>
            </SelectContent>
          </Select>
        </SettingsFieldRow>
        <SettingsFieldRow
          label="积分条状态色"
          description="「正常可用」的进度条配色（含还没用过的包）；紧急窗口内到期固定红色、7 天内到期固定橙色，两套配色都相同。"
          htmlFor="appearance-credit-palette"
        >
          <Select value={creditPalette} onValueChange={onCreditPaletteChange}>
            <SelectTrigger id="appearance-credit-palette" size="sm" className="w-full sm:w-40" aria-label="积分条状态色">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="theme">主题蓝（默认）</SelectItem>
              <SelectItem value="traffic">绿 / 橙 / 红</SelectItem>
            </SelectContent>
          </Select>
        </SettingsFieldRow>
        <SettingsFieldRow
          label="紧急窗口"
          description="剩余积分在这个窗口内到期就显示红色（默认 1 天，即推荐值）。改小会让更多账号变红，改大会变迟钝。"
          htmlFor="appearance-urgent-window"
        >
          <Select value={String(urgentWindowDays)} onValueChange={onUrgentWindowChange}>
            <SelectTrigger
              id="appearance-urgent-window"
              size="sm"
              className="w-full sm:w-40"
              aria-label="紧急窗口"
            >
              <SelectValue>{urgentWindowLabel(urgentWindowDays)}</SelectValue>
            </SelectTrigger>
            <SelectContent>
              {URGENT_WINDOW_OPTIONS.map((days) => (
                <SelectItem key={days} value={String(days)}>
                  {urgentWindowLabel(days)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </SettingsFieldRow>
        <SettingsFieldRow
          label="积分刷新间隔"
          description="账号页自动刷新积分的间隔（默认 30 分钟，即推荐值）。选「关闭」后不再自动发请求，卡片上会显示上次更新时间，需要时手动刷新即可。"
          htmlFor="appearance-credit-interval"
        >
          <Select value={String(creditInterval)} onValueChange={onCreditIntervalChange}>
            <SelectTrigger
              id="appearance-credit-interval"
              size="sm"
              className="w-full sm:w-40"
              aria-label="积分刷新间隔"
            >
              <SelectValue>{creditIntervalLabel(creditInterval)}</SelectValue>
            </SelectTrigger>
            <SelectContent>
              {CREDIT_REFRESH_INTERVAL_OPTIONS.map((option) => (
                <SelectItem key={String(option)} value={String(option)}>
                  {creditIntervalLabel(option)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </SettingsFieldRow>
        <SettingsFieldRow
          label="会话每页"
          description="关联会话列表一页显示多少条（默认 8 条，即推荐值）；按项目分组时按同一比例放大每页的项目数。选「全部」不再分页，也不显示分页条。"
          htmlFor="appearance-session-page-size"
        >
          <Select value={String(sessionPageSize)} onValueChange={onSessionPageSizeChange}>
            <SelectTrigger
              id="appearance-session-page-size"
              size="sm"
              className="w-full sm:w-40"
              aria-label="会话每页"
            >
              <SelectValue>{sessionPageSizeLabel(sessionPageSize)}</SelectValue>
            </SelectTrigger>
            <SelectContent>
              {SESSION_PAGE_SIZE_OPTIONS.map((option) => (
                <SelectItem key={String(option)} value={String(option)}>
                  {sessionPageSizeLabel(option)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </SettingsFieldRow>
        <SettingsFieldRow
          className="border-b-0"
          label="显示关联会话菜单"
          description="关闭后左侧导航不再显示「关联会话」入口，会话数据与关联关系不受影响"
          htmlFor="appearance-sessions-nav"
        >
          <Switch
            id="appearance-sessions-nav"
            checked={sessionsNavEnabled}
            onCheckedChange={(on) => setSessionsNavEnabled(on)}
            aria-label="显示关联会话菜单"
          />
        </SettingsFieldRow>
    </CardContent>
  );
}

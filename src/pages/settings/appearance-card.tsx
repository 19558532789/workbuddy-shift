import { useState } from "react";
import { CardContent } from "@/components/ui/card";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import {
  useCreditBarPaletteState,
} from "@/lib/credit-bar-palette";
import { setSessionsNavEnabled, useSessionsNavEnabled } from "@/lib/nav-prefs";
import { getThemePreference, setThemePreference, type ThemePreference } from "@/lib/theme";
import { SettingsFieldRow } from "./rows";

/**
 * 外观与交互：主题 / 积分条配色 / 关联会话菜单入口。
 *
 * R14 T24（2026-12-06）：五项「请求节奏」偏好（积分刷新间隔、批量刷新并发数、
 * 批量刷新抖动区间、会话每页、紧急窗口）已迁到独立节 `settings-request-rhythm`。
 * 它们讲的是「请求发多快、多久发一次、一页看多少」，与主题 / 配色这类「长什么样」
 * 不是一回事；同一设置只保留一个入口，本卡不再渲染它们（也不留重复的深链锚点）。
 *
 * 三行都只写 localStorage（主题走 `lib/theme`，其余走 `persisted-preference`），
 * 因此改完即时生效、没有「保存失败」这条路径。
 */
export function AppearanceContent() {
  const [theme, setTheme] = useState<ThemePreference>(getThemePreference);
  const sessionsNavEnabled = useSessionsNavEnabled();
  const [creditPalette, setCreditPalette] = useCreditBarPaletteState();

  function onThemeChange(value: string) {
    if (value !== "system" && value !== "light" && value !== "dark") return;
    setThemePreference(value);
    setTheme(value);
  }

  function onCreditPaletteChange(value: string) {
    // 收窄成字面量联合会话，TS 直接认成 CreditBarPalette，不需要 `as` 断言。
    if (value === "theme" || value === "traffic") setCreditPalette(value);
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

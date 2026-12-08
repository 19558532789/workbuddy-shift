import { useEffect, useState } from "react";
import { toast } from "sonner";
import { KeepaliveNotices } from "@/components/keepalive-notices";
import { CardContent } from "@/components/ui/card";
import { Switch } from "@/components/ui/switch";
import { useKeepaliveStatus } from "@/hooks/use-keepalive-status";
import * as api from "@/lib/api";
import { SettingsFieldRow } from "./rows";

/** 开机自启（仅桌面端渲染）：开关直接反映系统自启注册状态，切换立即生效。 */
export function StartupContent() {
  const keepalive = useKeepaliveStatus();
  const enabled = keepalive.startupEnabled;
  const [busy, setBusy] = useState(false);

  // 「关闭窗口时最小化到托盘」：默认关闭（关闭即退出），进页面读一次后端权威值。
  const [closeToTray, setCloseToTray] = useState<boolean | null>(null);
  const [closeBusy, setCloseBusy] = useState(false);

  useEffect(() => {
    let cancelled = false;
    api
      .getCloseToTrayEnabled()
      .then((value) => {
        if (!cancelled) setCloseToTray(value);
      })
      .catch(() => {
        if (!cancelled) setCloseToTray(false);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  async function onToggle(value: boolean) {
    if (busy || enabled === null) return;
    const previous = enabled;
    setBusy(true);
    try {
      // 后端回读 OS 权威状态；即使与请求一致，也以回读值显示。
      const authoritative = await api.setLaunchAtLoginEnabled(value);
      keepalive.setStartupEnabled(authoritative);
      toast.success(authoritative ? "已开启开机自启" : "已关闭开机自启");
    } catch (e) {
      // 失败时恢复到最后一次确认的状态，并显示可读错误。
      keepalive.setStartupEnabled(previous);
      toast.error("开机自启设置失败", { description: api.asError(e) });
    } finally {
      setBusy(false);
    }
  }

  async function onToggleCloseToTray(value: boolean) {
    if (closeBusy || closeToTray === null) return;
    const previous = closeToTray;
    setCloseBusy(true);
    try {
      // 以后端回读的权威值为准，即使与请求一致也按回读值显示。
      const authoritative = await api.setCloseToTrayEnabled(value);
      setCloseToTray(authoritative);
      toast.success(authoritative ? "已开启：关闭窗口时收进托盘" : "已关闭：关闭窗口即退出应用");
    } catch (e) {
      // 失败时回滚到上一次确认的状态，并显示可读错误。
      setCloseToTray(previous);
      toast.error("关闭行为设置失败", { description: api.asError(e) });
    } finally {
      setCloseBusy(false);
    }
  }

  return (
    <CardContent className="space-y-0 p-0">
      <SettingsFieldRow
        label="开机时静默启动到托盘"
        description="开关直接反映系统登录项状态；之后可从托盘「打开主界面」恢复"
        htmlFor="startup-silent"
        operational
      >
        <Switch
          id="startup-silent"
          checked={enabled ?? false}
          disabled={busy || enabled === null}
          onCheckedChange={(v) => void onToggle(v)}
          aria-label="开机时静默启动到托盘"
        />
      </SettingsFieldRow>
      <SettingsFieldRow
        className="border-b-0"
        label="关闭窗口时最小化到托盘"
        description="关闭后点 ✕ 直接退出应用，保活 / 签到 / 切换会停止；开启后才常驻托盘"
        htmlFor="close-to-tray"
        operational
      >
        <Switch
          id="close-to-tray"
          checked={closeToTray ?? false}
          disabled={closeBusy || closeToTray === null}
          onCheckedChange={(v) => void onToggleCloseToTray(v)}
          aria-label="关闭窗口时最小化到托盘"
        />
      </SettingsFieldRow>
      {(keepalive.config?.keepalive_days ?? 0) > 0 && (
        <KeepaliveNotices config={keepalive.config} startupEnabled={enabled} className="px-4 pb-3 text-xs" />
      )}
      {keepalive.error && (
        <p className="px-4 pb-3 text-xs leading-4 text-muted-foreground">
          保活与自启状态读取失败：{api.asError(keepalive.error)}
        </p>
      )}
    </CardContent>
  );
}

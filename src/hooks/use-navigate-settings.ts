import { useEffect } from "react";
import { useNavigate } from "react-router-dom";

import * as api from "@/lib/api";

/**
 * 托盘「跳到设置某一节」的事件名。
 *
 * 与 Rust 侧 `src-tauri/src/tray/mod.rs` 的 `NAVIGATE_SETTINGS_EVENT` 是同一份契约
 * （payload 是设置节的 id，例如 `settings-about`），改一处必须同步改另一处。
 */
export const NAVIGATE_SETTINGS_EVENT = "navigate-settings";

/**
 * 订阅托盘发来的「跳到设置某一节」事件（R10-04：「更多 → 关于」）。
 *
 * **必须挂在路由根部的常驻组件上**（见 `App.tsx` 的 `TrayNavigationHost`），
 * 不能放页面内的 hook：点托盘菜单时用户可能停在任意页面，页面级 hook 只在对应页面
 * 挂载时才有监听，事件会直接丢掉。
 *
 * 两条通道：
 * - 桌面版：Tauri 事件通道（`core:event:default` 已在 capabilities 里放行）；
 * - WebUI / 预览站：没有 Tauri 事件系统，`listen` 会 reject → 整段跳过。
 *   这不是失败路径：浏览器里本来就没有托盘，静默跳过才不打扰主界面。
 *
 * 落点沿用项目既有的 hash 深链（`SettingsToc` 挂载时读 `#settings-xxx`，
 * 与「失败动作 → 检查更新代理」的写法一致），不新造路由。
 */
export function useNavigateSettingsFromTray(): void {
  const navigate = useNavigate();

  useEffect(() => {
    // WebUI 没有事件通道：不订阅，也不抛错（托盘入口在那种环境里不存在）。
    if (api.isWebui()) return;

    let disposed = false;
    let unlisten: (() => void) | undefined;

    void api
      .listenDesktopEvent<string>(NAVIGATE_SETTINGS_EVENT, (section) => {
        // payload 是设置节的 id；空值（或非字符串被序列化成空串）时不动导航。
        const target = section?.trim();
        if (!target) return;
        navigate(`/settings#${target}`);
      })
      .then((fn) => {
        // StrictMode 开发态会「挂载 → 卸载 → 再挂载」：`listen` 的 Promise 在清理之后
        // 才 resolve，不补这一步就会残留一个监听（同 `use-rotate-deferred-notice`）。
        if (disposed) {
          fn();
          return;
        }
        unlisten = fn;
      })
      .catch(() => {
        // 事件系统不可用（非 Tauri 宿主、权限收紧等）时静默放弃：
        // 少了这个入口不应把主界面拖进错误态。
      });

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [navigate]);
}

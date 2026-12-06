import { version } from "../../../package.json";

/**
 * 演示模式展示的版本号。
 *
 * 直接取根 `package.json` 的 `version`，避免截图与线上演示停留在某个旧版本
 * （`check-versions.mjs` 保证它与 Cargo / tauri.conf / npm 包一致）。
 */
export const DEMO_APP_VERSION: string = version;

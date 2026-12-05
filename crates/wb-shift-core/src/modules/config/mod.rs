//! 常量、路径与通用工具函数（对照 server.py 常量区与工具区）

mod configs;
mod failure;
mod http;
mod paths;
mod store;
#[cfg(test)]
mod tests;

pub use self::configs::*;
pub use self::failure::*;
pub use self::http::*;
pub use self::paths::*;
pub use self::store::*;

// ---------------------------------------------------------------------------
// 常量
// ---------------------------------------------------------------------------

use std::time::Duration;

/// 后台保活扫描间隔（秒）：**唯一取值来源**。
///
/// 三处必须同源，任何一处各写一份数字都会让「上一轮刚跑过」的窗口与真实 tick 节奏对不上：
/// 1. `src-tauri/src/lib.rs` 的桌面端宿主循环；
/// 2. `crates/wb-shift-server/src/main.rs` 的 server 宿主循环；
/// 3. core 里 [`crate::modules::refresh`] 保活的重复轮次窗口（间隔 × 0.8）。
///
/// 15 分钟是 Q1 定下的值（执行总纲附录 A）：用户把「续期间隔」调到下限 1 小时时，
/// tick 粒度必须明显小于它，否则「设 1 小时实际要 1–2 小时才轮到」。
pub const KEEPALIVE_SCAN_INTERVAL_SECS: u64 = 15 * 60;

/// [`KEEPALIVE_SCAN_INTERVAL_SECS`] 的 `Duration` 形式（宿主 `tokio::time::interval` 直接用）。
pub const KEEPALIVE_SCAN_INTERVAL: Duration = Duration::from_secs(KEEPALIVE_SCAN_INTERVAL_SECS);

// 以下三个常量是「国内版」档位的取值来源（档位取值统一见 modules/variant.rs）；
// 新增档位差异不要再新增同类常量。
pub const WORKBUDDY_API_ENDPOINT: &str = "https://www.codebuddy.cn";

pub const WORKBUDDY_API_PREFIX: &str = "/v2/plugin";

pub const WORKBUDDY_PLATFORM: &str = "workbuddy";

pub const OAUTH_TIMEOUT_SECONDS: i64 = 600;

pub const CHECKIN_API_PREFIX: &str = "/v2/billing/meter";

pub const CHECKIN_LOG_KEEP_DAYS: i64 = 30;

pub const CHECKIN_LOG_MAX_RECORDS: usize = 500;

/// 派猫猫旅行接口前缀（成长中心，非 /v2/plugin 体系，直接挂在 API 域名下）。
pub const TRAVEL_API_PREFIX: &str = "/activity/growth/buddy/travel";

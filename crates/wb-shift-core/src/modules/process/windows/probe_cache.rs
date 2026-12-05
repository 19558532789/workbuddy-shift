//! 自动探测的失败负缓存（R14 / T14）：探测失败记 `failedAt`，60 秒内不重复探测。
//!
//! # 为什么需要它
//!
//! 页头每几秒就要问一次「客户端装了没 / 在不在跑」。装不上的机器（或刚卸载的机器）
//! 上，每条查询都会把整条探测链跑一遍：起 PowerShell 查注册表（秒级）、扫各盘符常见目录、
//! 解析开始菜单快捷方式。全都落空之后什么都没留下，下一次查询再从零开始——**失败比成功更贵**，
//! 因为它永远不会写缓存。
//!
//! 所以失败也要留痕：把「这个档位上次探测失败的时间」写进
//! `<store_root>/client_path_probe.json`，一个窗口（[`PROBE_FAILURE_WINDOW_MS`]）内
//! 的所有探测请求直接返回「没找到」，不再碰任何外部进程。
//!
//! # 为什么落在磁盘而不是内存
//!
//! 两个宿主（Tauri 桌面端与 `wb-shift-server`）是两个进程，WebUI 与桌面端可能同时开着；
//! 只放进程内静态变量的话，用户关掉一个再开另一个，负缓存就白记了。「跨进程有效」是
//! 任务书原话，实现方式就是这份文件。
//!
//! # 窗口之后为什么一定重试
//!
//! 用户装完客户端不会重启本工具。窗口过期即视为「可以再探一次」，代价只是又一次探测；
//! 而窗口内强制不探，代价是把刚装好的客户端藏起来 60 秒——前者可以恢复，后者用户会以为坏了。
//!
//! 探测成功要**主动清掉**失败记录（[`clear_probe_failure`]），否则「60 秒前失败过、
//! 第 59 秒装好了、第 61 秒探测成功」之后还会被旧时间戳挡住后续判断的日志与诊断文案。

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::modules::config::{atomic_write, now_ms, store_dir};
use crate::modules::variant::WbVariant;

/// 探测失败后的静默窗口：60 秒。窗口内不再起任何外部进程/不扫盘。
pub(crate) const PROBE_FAILURE_WINDOW_MS: i64 = 60_000;

/// 负缓存文件名（与 `client_paths.json`、`workbuddy_exe.json` 同级）。
const PROBE_CACHE_FILE_NAME: &str = "client_path_probe.json";

/// 负缓存文件路径：`<store_root>/client_path_probe.json`。
///
/// **为什么不放进 `config::paths`**：本次改动被限定在 process 模块内，新增的落盘文件
/// 只服务这一条链路；路径由 [`store_dir`] 拼（认 `WB_SHIFT_HOME` 沙箱），没有另写
/// `.workbuddy-shift` 字面量。
pub(crate) fn probe_cache_file() -> PathBuf {
    store_dir().join(PROBE_CACHE_FILE_NAME)
}

/// 某档位的落盘键名。
pub(crate) fn probe_cache_key(variant: WbVariant) -> &'static str {
    match variant {
        WbVariant::Cn => "workbuddyCn",
        WbVariant::Ai => "workbuddyAi",
    }
}

/// 负缓存是否仍在有效期内（纯函数）。
///
/// - `None`（没失败过）→ `false`；
/// - 时间差落在 `[0, PROBE_FAILURE_WINDOW_MS)` → `true`；
/// - 已过窗口 → `false`（允许重新探测）；
/// - `failed_at` 在未来（用户改了系统时间 / 时钟回拨）→ `false`：宁可多探一次，
///   也不要让一个时间戳把功能永久锁死。
pub(crate) fn failure_window_active(failed_at_ms: Option<i64>, now_ms: i64) -> bool {
    let Some(failed_at) = failed_at_ms else {
        return false;
    };
    let elapsed = now_ms.saturating_sub(failed_at);
    (0..PROBE_FAILURE_WINDOW_MS).contains(&elapsed)
}

/// 从落盘内容里取某档位的 `failedAt`（毫秒）。损坏 / 缺键 / 非数字一律 `None`。
pub(crate) fn parse_failed_at(text: &str, variant: WbVariant) -> Option<i64> {
    let root: Value = serde_json::from_str(text).ok()?;
    root.get(probe_cache_key(variant))?
        .get("failedAt")?
        .as_i64()
}

/// 写入某档位的 `failedAt`，其余档位保持不变（纯函数，便于单测逐条比对）。
///
/// 只认 `failedAt` 一个字段：这份文件是派生状态，手改坏了直接丢弃重写即可。
pub(crate) fn upsert_failed_at(text: &str, variant: WbVariant, failed_at_ms: i64) -> String {
    let mut root = serde_json::from_str::<Value>(text)
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    if let Some(obj) = root.as_object_mut() {
        obj.insert(
            probe_cache_key(variant).to_string(),
            json!({ "failedAt": failed_at_ms }),
        );
    }
    serde_json::to_string_pretty(&root).unwrap_or_default()
}

/// 清除某档位的失败记录；没有别的档位残留就删文件（纯函数返回 `None`）。
pub(crate) fn remove_failed_at(text: &str, variant: WbVariant) -> Option<String> {
    let mut root = serde_json::from_str::<Value>(text).ok()?;
    let obj = root.as_object_mut()?;
    obj.remove(probe_cache_key(variant));
    if obj.is_empty() {
        return None;
    }
    Some(serde_json::to_string_pretty(&root).unwrap_or_default())
}

/// 负缓存是否生效（读盘）。读失败按「没有负缓存」处理：读不到就允许探测。
pub(crate) fn failure_window_active_at(file: &Path, variant: WbVariant, now_ms: i64) -> bool {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    failure_window_active(parse_failed_at(&text, variant), now_ms)
}

/// 负缓存是否生效（生产入口：固定用 [`probe_cache_file`] 与 [`now_ms`]）。
pub(crate) fn failure_window_active_for(variant: WbVariant) -> bool {
    failure_window_active_at(&probe_cache_file(), variant, now_ms())
}

/// 记一次探测失败（`failedAt = 现在`）。
///
/// 写盘失败不改变任何行为（下次照样探测）：负缓存是**优化**，不能变成新的失败点。
pub(crate) fn record_probe_failure(variant: WbVariant) {
    record_probe_failure_at(&probe_cache_file(), variant, now_ms());
}

/// 可注入路径的写入实现（单测用临时文件）。
pub(crate) fn record_probe_failure_at(file: &Path, variant: WbVariant, failed_at_ms: i64) {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = atomic_write(file, &upsert_failed_at(&text, variant, failed_at_ms));
}

/// 探测成功后清掉失败记录（见文件头「窗口之后为什么一定重试」）。
pub(crate) fn clear_probe_failure(variant: WbVariant) {
    clear_probe_failure_at(&probe_cache_file(), variant);
}

/// 可注入路径的清除实现（单测用临时文件）。
pub(crate) fn clear_probe_failure_at(file: &Path, variant: WbVariant) {
    let Ok(text) = std::fs::read_to_string(file) else {
        return;
    };
    match remove_failed_at(&text, variant) {
        Some(content) => {
            let _ = atomic_write(file, &content);
        }
        None => {
            let _ = std::fs::remove_file(file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "wb-shift-probe-cache-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|value| value.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir.join("client_path_probe.json")
    }

    /// 窗口边界：59.999s 仍然静默，60.000s 恢复探测；未来时间戳不锁死功能。
    #[test]
    fn failure_window_boundaries() {
        let base = 1_700_000_000_000i64;
        assert!(!failure_window_active(None, base), "没失败过 = 不静默");
        assert!(failure_window_active(Some(base), base), "刚失败必须静默");
        assert!(failure_window_active(
            Some(base),
            base + PROBE_FAILURE_WINDOW_MS - 1
        ));
        assert!(
            !failure_window_active(Some(base), base + PROBE_FAILURE_WINDOW_MS),
            "窗口到点必须允许重新探测"
        );
        assert!(
            !failure_window_active(Some(base + 5_000), base),
            "时钟回拨（failedAt 在未来）不得把探测永久锁死"
        );
    }

    /// 两个档位各记一格，互不覆盖（这就是「跨进程 + 按档位」的数据形状）。
    #[test]
    fn failed_at_round_trip_keeps_variants_isolated() {
        let base = 1_700_000_000_000i64;
        let empty = "";
        let one = upsert_failed_at(empty, WbVariant::Cn, base);
        assert_eq!(parse_failed_at(&one, WbVariant::Cn), Some(base));
        assert_eq!(parse_failed_at(&one, WbVariant::Ai), None);

        let two = upsert_failed_at(&one, WbVariant::Ai, base + 1_000);
        assert_eq!(
            parse_failed_at(&two, WbVariant::Cn),
            Some(base),
            "国内版不得被覆盖"
        );
        assert_eq!(parse_failed_at(&two, WbVariant::Ai), Some(base + 1_000));

        // 清除国内版后国际版仍在；再清除国际版 → 整份文件不需要了。
        let only_ai = remove_failed_at(&two, WbVariant::Cn).expect("还剩国际版");
        assert_eq!(parse_failed_at(&only_ai, WbVariant::Cn), None);
        assert_eq!(parse_failed_at(&only_ai, WbVariant::Ai), Some(base + 1_000));
        assert_eq!(remove_failed_at(&only_ai, WbVariant::Ai), None);
        // 损坏内容按空处理，不 panic。
        assert_eq!(parse_failed_at("not-json", WbVariant::Cn), None);
        assert_eq!(
            parse_failed_at(r#"{"workbuddyCn":{"failedAt":"x"}}"#, WbVariant::Cn),
            None
        );
    }

    /// 真实落盘：失败 → 窗口内命中 → 窗口外失效 → 成功后清除。
    #[test]
    fn file_backed_window_lifecycle() {
        let file = temp_file("lifecycle");
        let base = 1_700_000_000_000i64;
        assert!(
            !failure_window_active_at(&file, WbVariant::Cn, base),
            "文件不存在 = 可探测"
        );

        record_probe_failure_at(&file, WbVariant::Cn, base);
        assert!(
            failure_window_active_at(&file, WbVariant::Cn, base + 1_000),
            "记下 failedAt 后窗口内必须静默"
        );
        assert!(
            !failure_window_active_at(&file, WbVariant::Ai, base + 1_000),
            "另一个档位不受影响"
        );
        assert!(
            !failure_window_active_at(&file, WbVariant::Cn, base + PROBE_FAILURE_WINDOW_MS),
            "窗口外必须允许重新探测"
        );

        clear_probe_failure_at(&file, WbVariant::Cn);
        assert!(!failure_window_active_at(
            &file,
            WbVariant::Cn,
            base + 1_000
        ));
    }
}

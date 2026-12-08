//! 主线程停顿心跳（A2）。
//!
//! 目标不是「计时精确」，而是**留下可 grep 的证据**：主线程真的被某个同步 IO 卡住时，
//! 用户只看到窗口不响应，事后没有日志可查。这里每秒往主线程投一次心跳，5 秒没被消费
//! 就写一条 `[watchdog] main thread stalled <N>ms`，恢复时写 `[watchdog] main thread
//! recovered after <N>ms`；一次停顿只写一对，不刷屏。
//!
//! 为什么 5 秒：正常帧与 IPC 调度抖动远小于 1 秒；5 秒是用户已经能明确感知「卡死」的
//! 门槛，低于它记日志只会制造噪声。开关 `WB_SHIFT_WATCHDOG=0` 可整体关闭。

use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tauri_plugin_notification::NotificationExt;

/// 心跳间隔：任务卡要求 1 秒打点。
const TICK: Duration = Duration::from_secs(1);
/// 判定为停顿的门槛：任务卡要求 >5 秒。
const STALL_THRESHOLD: Duration = Duration::from_secs(5);
/// 同一段停顿首次跨过 30 秒时投一次系统通知（只提示、不重启进程）。
const NOTIFY_AFTER: Duration = Duration::from_secs(30);
/// 日志文件（与错误日志同目录）：`~/.workbuddy-shift/logs/main-thread-watchdog.log`。
const LOG_RELATIVE: &str = "logs/main-thread-watchdog.log";

fn enabled() -> bool {
    !matches!(
        std::env::var("WB_SHIFT_WATCHDOG").as_deref(),
        Ok("0") | Ok("false") | Ok("FALSE")
    )
}

/// 启动看门狗；重复调用会起多个线程，只允许在应用 setup 里调一次。
pub fn spawn(app: tauri::AppHandle) {
    if !enabled() {
        return;
    }
    let beat = Arc::new(AtomicU64::new(0));
    let main_beat = Arc::clone(&beat);
    let pid = std::process::id();

    std::thread::Builder::new()
        .name("wb-watchdog".to_string())
        .spawn(move || {
            let mut last_seen = 0u64;
            let mut stalled_since: Option<Instant> = None;
            let mut stall_logged = false;
            // 同一段停顿只投一次通知：跨段停顿（恢复后再次卡住）会重置为 false。
            let mut notify_sent = false;
            loop {
                // 投一拍：run_on_main_thread 只负责入队，真正执行由主线程事件循环决定。
                let beat = Arc::clone(&main_beat);
                if app
                    .run_on_main_thread(move || {
                        beat.fetch_add(1, Ordering::Relaxed);
                    })
                    .is_err()
                {
                    // 应用退出中：事件循环已关闭，安静结束。
                    return;
                }
                std::thread::sleep(TICK);
                let current = main_beat.load(Ordering::Relaxed);
                let progressed = current != last_seen;
                last_seen = current;
                let now = Instant::now();
                if progressed {
                    if let Some(since) = stalled_since.take() {
                        // 只有确实写过 stalled 的停顿才配对写 recovered：短暂的调度抖动
                        // （1–2 秒）不落任何日志，否则日志会被噪声淹没。
                        if stall_logged {
                            let stalled_ms = now.duration_since(since).as_millis();
                            write_line(&format!(
                                "[watchdog] main thread recovered after {stalled_ms}ms tick={} process={pid} thread=main",
                                tick_stamp()
                            ));
                        }
                        stall_logged = false;
                        notify_sent = false;
                    }
                } else if stalled_since.is_none() {
                    // 第一次发现没有进展：先记开始时间，等跨过 5 秒门槛再落盘。
                    stalled_since = Some(now);
                } else if let Some(since) = stalled_since {
                    let stalled_for = now.duration_since(since);
                    let stalled_ms = stalled_for.as_millis();
                    if stalled_for >= STALL_THRESHOLD && !stall_logged {
                        stall_logged = true;
                        write_line(&format!(
                            "[watchdog] main thread stalled {stalled_ms}ms tick={} process={pid} thread=main",
                            tick_stamp()
                        ));
                    }
                    // 只提示、不重启：同一段停顿跨过 30 秒时投一次系统通知。
                    if stalled_for >= NOTIFY_AFTER && !notify_sent {
                        notify_sent = true;
                        let _ = app
                            .notification()
                            .builder()
                            .title("WorkBuddy Shift 主线程长时间无响应")
                            .body("应用主线程已停顿超过 30 秒；若长时间无反应，请从任务管理器「详细信息」页结束进程。")
                            .show();
                    }
                }
            }
        })
        .ok();
}

fn tick_stamp() -> String {
    // 不引入 chrono：用 epoch 毫秒即可与其它日志对齐（排障时按时间搜）。
    let ms = wb_shift_core::modules::config::now_ms();
    format!("{ms}")
}

fn write_line(line: &str) {
    // 控制台 + 文件双写：开发构建看 stderr，发布构建看数据目录。
    eprintln!("{line}");
    let path = wb_shift_core::modules::config::store_dir().join(LOG_RELATIVE);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watchdog_line_is_greppable() {
        // 只校验文案骨架（不写真实数据目录：write_line 依赖 store_dir，单测不碰用户目录）。
        let line = format!(
            "[watchdog] main thread stalled {}ms tick={} process={} thread=main",
            6123,
            tick_stamp(),
            std::process::id()
        );
        assert!(line.starts_with("[watchdog] main thread stalled 6123ms"));
        assert!(line.contains("tick="));
        assert!(line.contains("process="));
    }
}

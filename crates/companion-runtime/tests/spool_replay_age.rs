//! R9-03：spool / inbox 的补采年龄上限与「落地时间」兜底。
//!
//! 现场（2026-11-28）：`~/.workbuddy-shift-companion/companion-hook-spool.jsonl` 里躺着
//! 18 条 `2026-11-26` 写入的 `UserPromptSubmit`（`session_id="s1"`、无 cwd、无时间戳）。
//! checkpoint 失效后 `HookSpool::new` 走「位置失效从头开始」分支整段重放，适配器又拿不到
//! 时间戳 → `startedAt = now()`，两天前的测试事件看起来像刚刚发生。
//!
//! 两道闸门：`offset == 0 && mtime > 24h` 不重放（归档成 `.done`）；`_observedAt` 给没有
//! 时间戳的载荷补上落地时间。

use companion_runtime::hook_frame::{observed_ms, stamp_observed_at, SOURCE_DIRECTIVE};
use companion_runtime::hook_inbox::{inbox_dir, EventInbox};
use companion_runtime::hook_spool::{spool_path, HookSpool, REPLAY_MAX_AGE};
use serde_json::json;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

fn temp_home(tag: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("r9-03-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&home).unwrap();
    home
}

/// 把文件的 mtime 推到 `age` 之前（`File::set_modified`，Windows GNU 上可用）。
fn backdate(path: &Path, age: Duration) {
    let at = SystemTime::now() - age;
    let file = OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(at).unwrap();
    drop(file);
}

/// 写一条脚本形态的帧（来源指令行 + payload），返回 spool 文件路径。
fn write_spool_event(home: &Path, session: &str) -> PathBuf {
    std::fs::create_dir_all(spool_path(home).parent().unwrap()).unwrap();
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(spool_path(home))
        .unwrap();
    file.write_all(
        format!(
            "{} workbuddy domestic\n{{\"hook_event_name\":\"UserPromptSubmit\",\"session_id\":\"{session}\",\"prompt\":\"hi\"}}\n",
            SOURCE_DIRECTIVE
        )
        .as_bytes(),
    )
    .unwrap();
    drop(file);
    spool_path(home)
}

#[test]
fn a_checkpoint_stale_spool_older_than_a_day_is_archived_instead_of_replayed() {
    let home = temp_home("stale-spool");
    let path = write_spool_event(&home, "s1");
    backdate(&path, REPLAY_MAX_AGE + Duration::from_secs(3600));
    let mut spool = HookSpool::new(&home);
    // 不重放：一帧都不投递。
    assert_eq!(
        spool
            .drain(|_| panic!("超龄积压不得被当成实时事件投递"))
            .unwrap(),
        0
    );
    // 整份归档，队列位置回到 0，后续新事件照常投递。
    assert!(!path.exists(), "超龄积压必须从队列里挪走");
    let archived = home.join(".workbuddy-shift-companion/companion-hook-spool.done");
    assert!(archived.exists(), "归档文件必须留下（不是删除）");
    let fresh = write_spool_event(&home, "2db481ec-4265-46dc-a497-10b119927240");
    assert!(fresh.exists());
    let mut events = Vec::new();
    assert_eq!(spool.drain(|v| events.push(v)).unwrap(), 1);
    assert_eq!(
        events[0]["session_id"],
        "2db481ec-4265-46dc-a497-10b119927240"
    );
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn a_recent_spool_is_still_replayed_after_a_restart() {
    // 「daemon 停了一会儿」的积压必须照旧补采：上限只拒绝明显跨代的陈旧积压。
    let home = temp_home("recent-spool");
    let path = write_spool_event(&home, "2db481ec-4265-46dc-a497-10b119927240");
    backdate(&path, Duration::from_secs(3600));
    let mut spool = HookSpool::new(&home);
    let mut events = Vec::new();
    assert_eq!(spool.drain(|v| events.push(v)).unwrap(), 1);
    assert_eq!(
        events[0]["session_id"],
        "2db481ec-4265-46dc-a497-10b119927240"
    );
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn an_event_without_a_timestamp_carries_the_landing_time() {
    let home = temp_home("observed-at");
    let path = write_spool_event(&home, "2db481ec-4265-46dc-a497-10b119927240");
    backdate(&path, Duration::from_secs(7200));
    let mtime = observed_ms(std::fs::metadata(&path).unwrap().modified().unwrap());
    let mut spool = HookSpool::new(&home);
    let mut events = Vec::new();
    assert_eq!(spool.drain(|v| events.push(v)).unwrap(), 1);
    let observed = events[0]["_observedAt"]
        .as_i64()
        .expect("必须注入 _observedAt");
    // 落地时间就是文件 mtime，而不是「现在」：两小时前的积压不会看起来像刚刚发生。
    assert!(
        (observed - mtime).abs() <= 2_000,
        "_observedAt 应当等于文件 mtime（{observed} vs {mtime}）"
    );
    let now = observed_ms(SystemTime::now());
    assert!(
        now - observed > 3_600_000,
        "_observedAt 不得退化成 now()（{observed} vs {now}）"
    );
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn a_payload_that_already_has_a_timestamp_is_left_alone() {
    let home = temp_home("observed-keep");
    std::fs::create_dir_all(spool_path(&home).parent().unwrap()).unwrap();
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(spool_path(&home))
        .unwrap();
    file.write_all(
        format!(
            "{} workbuddy domestic\n{}\n",
            SOURCE_DIRECTIVE,
            json!({"session_id":"s-timed","timestamp":1_700_000_000_000i64})
        )
        .as_bytes(),
    )
    .unwrap();
    drop(file);
    let mut spool = HookSpool::new(&home);
    let mut events = Vec::new();
    assert_eq!(spool.drain(|v| events.push(v)).unwrap(), 1);
    assert!(events[0]["_observedAt"].is_null(), "自带时间戳时不得注入");
    assert_eq!(events[0]["timestamp"], json!(1_700_000_000_000i64));
    // `ts` 同样算「自带时间戳」。
    let stamped = stamp_observed_at(json!({"ts": 5}), 1);
    assert!(stamped["_observedAt"].is_null());
    assert!(stamp_observed_at(json!({"ts": 0}), 1)["_observedAt"].is_number());
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn stale_inbox_events_are_dropped_and_fresh_ones_keep_their_landing_time() {
    let home = temp_home("inbox-age");
    std::fs::create_dir_all(inbox_dir(&home)).unwrap();
    let stale = inbox_dir(&home).join("1.evt");
    std::fs::write(
        &stale,
        format!("{SOURCE_DIRECTIVE} workbuddy domestic\n{{\"session_id\":\"s1\"}}\n"),
    )
    .unwrap();
    backdate(&stale, Duration::from_secs(26 * 3600));
    let fresh = inbox_dir(&home).join("2.evt");
    std::fs::write(
        &fresh,
        format!(
            "{SOURCE_DIRECTIVE} workbuddy domestic\n{{\"session_id\":\"2db481ec-4265-46dc-a497-10b119927240\"}}\n"
        ),
    )
    .unwrap();
    let inbox = EventInbox::new(&home);
    let mut events = Vec::new();
    assert_eq!(inbox.drain(|v| events.push(v)).unwrap(), 1);
    assert_eq!(
        events[0]["session_id"],
        "2db481ec-4265-46dc-a497-10b119927240"
    );
    assert!(!stale.exists(), "超龄 .evt 必须丢弃");
    assert!(events[0]["_observedAt"].as_i64().is_some());
    std::fs::remove_dir_all(&home).unwrap();
}

//! `events.rs` 的权限/提问等待用例。
//!
//! 搬到这里只是为了让 `events.rs` 留在 `AGENTS.md` 第 4 节的 500 行阈值内（公开 API 与
//! 用例内容都没变）。`use super::*` 解析到 `adapters::workbuddy`，与原来在 `events.rs`
//! 里的可见性一致。

use super::*;
use std::path::PathBuf;

struct Home(PathBuf);
impl Home {
    fn new() -> Self {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "wb-permission-{}-{}-{}",
            std::process::id(),
            now(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn collector(&self) -> Collector {
        let mut settings = crate::settings::defaults();
        for id in crate::settings::SOURCES {
            settings["sources"][id]["enabled"] = json!(id == "workbuddy");
        }
        crate::atomic_json(
            &self.0.join(".workbuddy-shift-companion/settings.json"),
            &settings,
        )
        .unwrap();
        Collector::new(self.0.clone()).unwrap()
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 门禁要求标准 UUID：用例里的短 id 全部换成合成 UUID（与真实会话无关）。
const P: &str = "11111111-1111-4111-8111-111111111111";
const N: &str = "22222222-2222-4222-8222-222222222222";
const Q: &str = "33333333-3333-4333-8333-333333333333";
const R: &str = "44444444-4444-4444-8444-444444444444";
const G: &str = "55555555-5555-4555-8555-555555555555";

fn pending(c: &Collector, sid: &str) -> Vec<Value> {
    c.hub.sessions[&format!("workbuddy:{sid}")]["pending"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn visible_pending(c: &Collector, sid: &str) -> Vec<Value> {
    c.hub.snapshot()["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == json!(format!("workbuddy:{sid}")))
        .map(|s| s["pending"].as_array().cloned().unwrap_or_default())
        .unwrap_or_default()
}

fn start(c: &mut Collector, sid: &str, ts: i64) {
    assert!(c.ingest_workbuddy_hook(&json!({
        "source":"workbuddy","session_id":sid,"hook_event_name":"UserPromptSubmit","prompt":"go","timestamp":ts
    })));
}

#[test]
fn permission_request_is_a_held_permission_wait() {
    let home = Home::new();
    let mut c = home.collector();
    let t = now();
    start(&mut c, P, t);
    assert!(c.ingest_workbuddy_hook(&json!({
        "source":"workbuddy","session_id":P,"hook_event_name":"PermissionRequest",
        "tool_name":"Bash","tool_use_id":"perm-tool","message":"允许删除 3 个文件？","timestamp":t + 1
    })));
    let items = pending(&c, P);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["kind"], json!(crate::hub::KIND_PERMISSION));
    assert_eq!(items[0]["tool"], json!("Bash"));
    assert_eq!(
        items[0]["graceUntil"].as_i64(),
        Some(t + 1 + crate::hub::PERMISSION_GRACE_MS)
    );
    // 仍在 2.5s 宽限期内：不入快照、不改状态。
    assert!(visible_pending(&c, P).is_empty());
    assert_eq!(
        c.hub.sessions[&format!("workbuddy:{P}")]["status"],
        json!("wait")
    );
}

#[test]
fn notification_confirmation_is_a_permission_wait() {
    let home = Home::new();
    let mut c = home.collector();
    let t = now();
    start(&mut c, N, t);
    assert!(c.ingest_workbuddy_hook(&json!({
        "source":"workbuddy","session_id":N,"hook_event_name":"Notification",
        "notification_type":"permission_request","message":"允许访问凭证？","timestamp":t + 1
    })));
    let items = pending(&c, N);
    assert_eq!(items[0]["kind"], json!(crate::hub::KIND_PERMISSION));
    assert!(items[0]["graceUntil"].as_i64().is_some());
    // 非确认类通知不产生待确认项。
    assert!(c.ingest_workbuddy_hook(&json!({
        "source":"workbuddy","session_id":N,"hook_event_name":"Notification",
        "notification_type":"auth_success","timestamp":t + 2
    })));
    assert_eq!(pending(&c, N).len(), 1);
}

#[test]
fn question_tool_is_a_question_wait_without_grace() {
    let home = Home::new();
    let mut c = home.collector();
    let t = now();
    start(&mut c, Q, t);
    assert!(c.ingest_workbuddy_hook(&json!({
        "source":"workbuddy","session_id":Q,"hook_event_name":"PreToolUse",
        "tool_name":"AskUserQuestion","tool_use_id":"q1",
        "tool_input":{"questions":[{"question":"选哪个？"}]},"timestamp":t + 1
    })));
    let items = pending(&c, Q);
    assert_eq!(items[0]["kind"], json!(crate::hub::KIND_QUESTION));
    assert_eq!(items[0]["text"], json!("选哪个？"));
    assert!(items[0]["graceUntil"].is_null());
    // 提问不被宽限期挡住。
    assert_eq!(visible_pending(&c, Q).len(), 1);
}

#[test]
fn tool_result_clears_a_permission_wait_that_has_no_tool_use_id() {
    let home = Home::new();
    let mut c = home.collector();
    let t = now();
    start(&mut c, R, t);
    assert!(c.ingest_workbuddy_hook(&json!({
        "source":"workbuddy","session_id":R,"hook_event_name":"PermissionRequest",
        "tool_name":"Bash","message":"允许执行？","timestamp":t + 1
    })));
    assert_eq!(pending(&c, R).len(), 1);
    // 客户端批准后继续执行工具：PostToolUse 带的是另一个 id。
    assert!(c.ingest_workbuddy_hook(&json!({
        "source":"workbuddy","session_id":R,"hook_event_name":"PostToolUse",
        "tool_name":"Bash","tool_use_id":"tool-run","timestamp":t + 2
    })));
    assert!(pending(&c, R).is_empty());
    assert_eq!(
        c.hub.sessions[&format!("workbuddy:{R}")]["status"],
        json!("running")
    );
}

#[test]
fn resolve_inside_the_grace_window_leaves_nothing_visible() {
    let home = Home::new();
    let mut c = home.collector();
    let t = now();
    start(&mut c, G, t);
    assert!(c.ingest_workbuddy_hook(&json!({
        "source":"workbuddy","session_id":G,"hook_event_name":"PermissionRequest",
        "tool_name":"Write","tool_use_id":"w1","message":"允许写入？","timestamp":t + 1
    })));
    assert!(c.ingest_workbuddy_hook(&json!({
        "source":"workbuddy","session_id":G,"hook_event_name":"PostToolUse",
        "tool_name":"Write","tool_use_id":"w1","timestamp":t + 2
    })));
    assert!(pending(&c, G).is_empty());
    assert!(visible_pending(&c, G).is_empty());
    // 也没有任何 wait 事件被播出去（否则托盘通知会误报）。
    assert!(c.hub.snapshot()["events"]
        .as_array()
        .unwrap()
        .iter()
        .all(|e| e["kind"] != json!("wait")));
}

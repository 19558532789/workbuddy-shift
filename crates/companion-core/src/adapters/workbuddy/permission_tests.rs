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
/// R9-04「工具开始即清」用例专用会话。
const S: &str = "66666666-6666-4666-8666-666666666666";
const T: &str = "77777777-7777-4777-8777-777777777777";
const U: &str = "88888888-8888-4888-8888-888888888888";
const V: &str = "99999999-9999-4999-8999-999999999999";
const W: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";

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

/// 适配器侧对 calls 的记账（`hub` 的 `pending` 是投影结果，这里看原始证据）。
fn live_calls(c: &Collector, sid: &str) -> serde_json::Map<String, Value> {
    c.workbuddy_live
        .get(sid)
        .and_then(|state| state["calls"].as_object().cloned())
        .unwrap_or_default()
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

// ---- R9-04「授权已决策，悬浮窗仍显示需要授权」 ----
//
// 不变式：同会话里有新的工具开始执行 ⇒ 之前那次授权询问已经有结论。四个用例分别覆盖
// 「带 id 的授权 → 另一个 id 开始执行」「无 id 的占位授权」「确认类通知」「异步提问」。

#[test]
fn a_pre_tool_use_clears_a_permission_wait_for_another_tool_use_id() {
    let home = Home::new();
    let mut c = home.collector();
    let t = now();
    start(&mut c, S, t);
    assert!(c.ingest_workbuddy_hook(&json!({
        "source":"workbuddy","session_id":S,"hook_event_name":"PermissionRequest",
        "tool_name":"Bash","tool_use_id":"call-allow","message":"允许执行？","timestamp":t + 1
    })));
    assert_eq!(pending(&c, S).len(), 1);
    // 用户点了「允许」：客户端换一个 `tool_use_id` 开始执行同一个工具。
    assert!(c.ingest_workbuddy_hook(&json!({
        "source":"workbuddy","session_id":S,"hook_event_name":"PreToolUse",
        "tool_name":"Bash","tool_use_id":"call-run","timestamp":t + 2
    })));
    assert!(
        pending(&c, S).is_empty(),
        "授权已决策：卡片必须在新工具开始执行时就消失"
    );
    assert_eq!(
        c.hub.sessions[&format!("workbuddy:{S}")]["status"],
        json!("running")
    );
    let calls = live_calls(&c, S);
    assert_eq!(calls["call-allow"]["resolved"], json!(true));
    // 新工具本身要入账：否则它自己的 PostToolUse 没有可清的项。
    assert_eq!(calls["call-run"]["resolved"], json!(false));
}

#[test]
fn a_pre_tool_use_clears_a_placeholder_permission_wait() {
    let home = Home::new();
    let mut c = home.collector();
    let t = now();
    start(&mut c, T, t);
    // 客户端这次没带 `tool_use_id`：适配器用 `perm:<ts>` 占位。
    assert!(c.ingest_workbuddy_hook(&json!({
        "source":"workbuddy","session_id":T,"hook_event_name":"PermissionRequest",
        "tool_name":"Bash","message":"允许执行？","timestamp":t + 1
    })));
    assert_eq!(pending(&c, T).len(), 1);
    let placeholder = format!("perm:{}", t + 1);
    assert_eq!(live_calls(&c, T)[&placeholder]["resolved"], json!(false));
    assert!(c.ingest_workbuddy_hook(&json!({
        "source":"workbuddy","session_id":T,"hook_event_name":"PreToolUse",
        "tool_name":"Bash","tool_use_id":"call-run","timestamp":t + 2
    })));
    assert!(pending(&c, T).is_empty());
    assert_eq!(live_calls(&c, T)[&placeholder]["resolved"], json!(true));
}

#[test]
fn a_pre_tool_use_clears_a_notification_confirmation() {
    let home = Home::new();
    let mut c = home.collector();
    let t = now();
    start(&mut c, U, t);
    assert!(c.ingest_workbuddy_hook(&json!({
        "source":"workbuddy","session_id":U,"hook_event_name":"Notification",
        "notification_type":"permission_request","message":"允许访问凭证？","timestamp":t + 1
    })));
    assert_eq!(pending(&c, U).len(), 1);
    assert!(c.ingest_workbuddy_hook(&json!({
        "source":"workbuddy","session_id":U,"hook_event_name":"PreToolUse",
        "tool_name":"Read","tool_use_id":"call-read","timestamp":t + 2
    })));
    assert!(
        pending(&c, U).is_empty(),
        "通知类确认同样没有结束事件，只能靠「工具开始执行」消解"
    );
    assert_eq!(
        live_calls(&c, U)[&format!("notify:{}", t + 1)]["resolved"],
        json!(true)
    );
}

#[test]
fn two_confirmation_notifications_leave_a_single_pending_wait() {
    let home = Home::new();
    let mut c = home.collector();
    let t = now();
    start(&mut c, V, t);
    for offset in [1, 2, 3] {
        assert!(c.ingest_workbuddy_hook(&json!({
            "source":"workbuddy","session_id":V,"hook_event_name":"Notification",
            "notification_type":"permission_request","message":"允许执行？","timestamp":t + offset
        })));
    }
    assert_eq!(pending(&c, V).len(), 1, "重复通知不得堆叠成多张卡片");
    let calls = live_calls(&c, V);
    let notifications = calls
        .values()
        .filter(|call| call["tool"] == json!("notification"))
        .count();
    assert_eq!(notifications, 1, "只应有一条 notification 记账");
    // 去重时刷新 `ts`（保留最先建立的那条，卡片不会因为提醒而换身份）。
    assert_eq!(calls[&format!("notify:{}", t + 1)]["ts"], json!(t + 3));
    assert_eq!(pending(&c, V)[0]["id"], json!(format!("notify:{}", t + 1)));
}

#[test]
fn an_async_question_wait_survives_a_pre_tool_use_sweep() {
    let home = Home::new();
    let mut c = home.collector();
    let t = now();
    start(&mut c, W, t);
    assert!(c.ingest_workbuddy_hook(&json!({
        "source":"workbuddy","session_id":W,"hook_event_name":"PreToolUse",
        "tool_name":"request_user_input_async","tool_use_id":"ask-1",
        "tool_input":{"questions":[{"question":"继续吗？"}]},"timestamp":t + 1
    })));
    assert_eq!(pending(&c, W).len(), 1);
    assert_eq!(
        live_calls(&c, W)["ask-1"]["async"],
        json!(true),
        "异步提问要标记成 async，才不会被「开始即清」扫掉"
    );
    // 另一个工具开始执行：异步提问还没被回答，不能清。
    assert!(c.ingest_workbuddy_hook(&json!({
        "source":"workbuddy","session_id":W,"hook_event_name":"PreToolUse",
        "tool_name":"Bash","tool_use_id":"call-run","timestamp":t + 2
    })));
    let items = pending(&c, W);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], json!("ask-1"));
    assert_eq!(items[0]["kind"], json!(crate::hub::KIND_QUESTION));
}

#[test]
fn a_tool_result_also_clears_a_notification_confirmation() {
    // 兜底路径：有些执行路径只有 `PostToolUse`，没有 `PreToolUse`（工具复用/客户端内部
    // 重试）。旧的兜底只按工具名清，`tool="notification"` 永远对不上，卡片会挂到下一轮。
    let home = Home::new();
    let mut c = home.collector();
    let t = now();
    let sid = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
    start(&mut c, sid, t);
    assert!(c.ingest_workbuddy_hook(&json!({
        "source":"workbuddy","session_id":sid,"hook_event_name":"Notification",
        "notification_type":"permission_request","message":"允许执行？","timestamp":t + 1
    })));
    assert_eq!(pending(&c, sid).len(), 1);
    assert!(c.ingest_workbuddy_hook(&json!({
        "source":"workbuddy","session_id":sid,"hook_event_name":"PostToolUse",
        "tool_name":"Bash","tool_use_id":"call-run","timestamp":t + 2
    })));
    assert!(pending(&c, sid).is_empty());
}

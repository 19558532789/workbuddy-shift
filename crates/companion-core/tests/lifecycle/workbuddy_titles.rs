//! R9-03：WorkBuddy 会话标题读库、UUID 门禁与 `openable` 标记。
//!
//! 现场（2026-11-28）：`UserPromptSubmit` 载荷只有 `agent_edition` / `agent_source` /
//! `hook_event_name` / `prompt` / `session_id`，于是适配器把首条用户消息当成了会话名；
//! 旧 spool 里的 `session_id="s1"` 测试事件重放后又造出一张点不开的幽灵卡片。
//! 真实标题在客户端自己的 `~/.workbuddy/workbuddy.db`（`sessions.custom_title` / `title`）。
//!
//! 这里用临时 SQLite 覆盖适配器层的行为；`title.rs` 的单元测试覆盖查询与缓存本身。

use super::*;
use companion_core::now;

const SID: &str = "2db481ec-4265-46dc-a497-10b119927240";
const OTHER: &str = "2db481ec-4265-46dc-a497-10b119927241";
const GONE: &str = "2db481ec-4265-46dc-a497-10b119927242";

/// 造一个只有 `sessions` 表的最小客户端库（列与真实库对齐），返回路径。
fn client_database(home: &Home, rows: &[(&str, &str, &str, bool)]) -> std::path::PathBuf {
    let path = home.0.join(".workbuddy/workbuddy.db");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS sessions (id TEXT PRIMARY KEY, title TEXT, custom_title TEXT, deleted_at TEXT);",
    )
    .unwrap();
    for (id, title, custom_title, deleted) in rows {
        db.execute(
            "INSERT INTO sessions (id, title, custom_title, deleted_at) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![
                id,
                title,
                custom_title,
                if *deleted { Some("2026-11-28") } else { None }
            ],
        )
        .unwrap();
    }
    path
}

#[test]
fn the_title_comes_from_the_client_database_not_the_prompt() {
    let home = Home::new();
    client_database(&home, &[(SID, "了解 workbuddy-shift 代码结构", "", false)]);
    let mut c = home.collector("workbuddy");
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy","session_id":SID,"hook_event_name":"UserPromptSubmit","timestamp":now(),
        "prompt":"这是一整段很长的首条用户消息，不该成为会话名"
    })));
    assert_eq!(
        c.hub.sessions[&format!("workbuddy:{SID}")]["title"],
        "了解 workbuddy-shift 代码结构"
    );
    assert_eq!(
        c.hub.sessions[&format!("workbuddy:{SID}")]["openable"],
        true
    );
}

#[test]
fn custom_title_wins_and_a_non_uuid_session_is_rejected() {
    let home = Home::new();
    client_database(&home, &[(SID, "自动摘要", "我改过的名字", false)]);
    let mut c = home.collector("workbuddy");
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy","session_id":SID,"hook_event_name":"UserPromptSubmit","prompt":"hi"
    })));
    assert_eq!(
        c.hub.sessions[&format!("workbuddy:{SID}")]["title"],
        "我改过的名字"
    );
    // 旧 spool 里的测试事件（`s1`）：门禁拒掉，不建会话、不留状态。
    assert!(!c.ingest_hook(&json!({
        "source":"workbuddy","session_id":"s1","hook_event_name":"UserPromptSubmit","prompt":"hi"
    })));
    assert!(!c.hub.sessions.contains_key("workbuddy:s1"));
    assert!(!c.workbuddy_live.contains_key("s1"));
}

#[test]
fn stop_refreshes_the_title_and_marks_only_a_missing_row_unopenable() {
    let home = Home::new();
    client_database(&home, &[(SID, "已知会话", "", false)]);
    let mut c = home.collector("workbuddy");
    let t = now();
    for sid in [SID, GONE] {
        assert!(c.ingest_hook(&json!({
            "source":"workbuddy","session_id":sid,"hook_event_name":"UserPromptSubmit",
            "timestamp":t,"prompt":"go"
        })));
    }
    // 客户端在 `Stop` 之后才写好摘要：结束帧要再查一次库（TTL 30s，这里推后 31s）。
    let db = rusqlite::Connection::open(home.0.join(".workbuddy/workbuddy.db")).unwrap();
    db.execute(
        "UPDATE sessions SET title = '结束才生成的标题' WHERE id = ?1",
        rusqlite::params![SID],
    )
    .unwrap();
    drop(db);
    let later = t + 31_000;
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy","session_id":SID,"hook_event_name":"Stop","timestamp":later
    })));
    assert_eq!(
        c.hub.sessions[&format!("workbuddy:{SID}")]["title"],
        "结束才生成的标题"
    );
    assert_eq!(
        c.hub.sessions[&format!("workbuddy:{SID}")]["openable"],
        true
    );
    // 库里没有这一行 ⇒ 客户端只会显示「暂无对话记录」：不给入口。
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy","session_id":GONE,"hook_event_name":"Stop","timestamp":later
    })));
    assert_eq!(
        c.hub.sessions[&format!("workbuddy:{GONE}")]["openable"],
        false
    );
    // 删除行同样不算可打开（`deleted_at IS NULL` 由 SQL 过滤）。
    client_database(&home, &[(OTHER, "删掉的会话", "", true)]);
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy","session_id":OTHER,"hook_event_name":"Stop","timestamp":later
    })));
    assert_eq!(
        c.hub.sessions[&format!("workbuddy:{OTHER}")]["openable"],
        false
    );
    assert_eq!(c.hub.sessions[&format!("workbuddy:{OTHER}")]["title"], "");
}

#[test]
fn a_missing_or_zero_byte_database_never_marks_a_session_unopenable() {
    // 沙箱、以及未登录的国际版（0 字节库）：标题回退到首条用户消息，但查询失败
    // 不等于「会话不存在」，所以**不得**写 `openable=false`。
    let home = Home::new();
    let mut c = home.collector("workbuddy");
    let t = now();
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy","session_id":SID,"hook_event_name":"UserPromptSubmit",
        "timestamp":t,"prompt":"hi"
    })));
    assert_eq!(c.hub.sessions[&format!("workbuddy:{SID}")]["title"], "hi");
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy","session_id":SID,"hook_event_name":"Stop","timestamp":t + 1
    })));
    assert!(c.hub.sessions[&format!("workbuddy:{SID}")]["openable"].is_null());

    std::fs::create_dir_all(home.0.join(".workbuddy-ai")).unwrap();
    std::fs::write(home.0.join(".workbuddy-ai/workbuddy.db"), b"").unwrap();
    let mut c = home.collector("workbuddy");
    assert!(c.ingest_hook(&json!({
        "source":"workbuddy","agent_edition":"international","session_id":SID,
        "hook_event_name":"Stop","timestamp":t,"prompt":"hi"
    })));
    assert!(c.hub.sessions[&format!("workbuddy:{SID}")]["openable"].is_null());
    assert_eq!(
        c.hub.sessions[&format!("workbuddy:{SID}")]["agentType"],
        "workbuddy-ai"
    );
}

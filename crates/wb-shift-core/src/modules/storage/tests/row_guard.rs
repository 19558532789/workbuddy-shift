//! `rowGuard` 的两档容错（R7-06）：畸形只降级**该项**，请求结构错误仍然整批失败。
//!
//! 单独成文件的原因：`session_paths.rs` 已接近 500 行门槛（`scripts/check-structure.mjs`）。
//!
//! 三组用例对应三条契约，改任何一条都必须先改这里的断言：
//! 1. `rowGuard` 存在但读不出 `updatedAt` → `row-guard-invalid` + 不删行，**文件照删**，
//!    同批其它目标不受影响；
//! 2. `rowGuard` 整个缺席（无键 / `null`）→ 保持「省略即不做行级校验」的老口径，照删行；
//! 3. `targets` 不是数组 / 为空 / `kind` 未知 / 缺 `id` / 缺 `paths` → 仍然整批 `Err`
//!    （宿主映射 400），因为这是调用方的编程错误，必须大声失败。

use super::fixture::{fingerprinted, lock_snapshot, paths_target, Sandbox};
use rusqlite::Connection;
use serde_json::{json, Value};

#[test]
fn malformed_row_guard_marks_invalid_but_still_moves_files() {
    let _guard = lock_snapshot();
    let sandbox = Sandbox::new("row-guard-invalid");
    sandbox.make_db(&[("s1", None), ("s2", None)]);
    sandbox.write_session_assets("s1");
    sandbox.write_session_assets("s2");

    let body_of = |id: &str| {
        fingerprinted(
            &sandbox.data_root.join(format!("projects/ws/{id}.jsonl")),
            "body",
        )
    };
    // s1 的 guard 只有 deletedAt（缺 updatedAt）：畸形，但只影响 s1 的行。
    let broken = paths_target(
        "s1",
        vec![body_of("s1")],
        true,
        Some(json!({"deletedAt": 0})),
    );
    let healthy = paths_target(
        "s2",
        vec![body_of("s2")],
        true,
        Some(json!({"updatedAt": 2, "deletedAt": 0})),
    );

    let plan = sandbox
        .session_clean(Value::Array(vec![broken.clone(), healthy.clone()]), true)
        .expect("dry-run 不得因畸形 guard 整批失败");
    assert_eq!(
        plan["items"].as_array().map(Vec::len),
        Some(2),
        "两条正文都必须进计划：{plan}"
    );
    assert!(
        plan["skipped"]
            .as_array()
            .expect("skipped")
            .iter()
            .any(|item| item["reason"] == "row-guard-invalid" && item["sessionId"] == "s1"),
        "dry-run 也要报 row-guard-invalid：{plan}"
    );

    let result = sandbox
        .session_clean(Value::Array(vec![broken, healthy]), false)
        .expect("执行不得因畸形 guard 整批失败");
    assert_eq!(result["moved"].as_u64(), Some(2), "文件必须照删：{result}");
    assert_eq!(
        result["movedSessionIds"],
        json!(["s1", "s2"]),
        "两条会话的文件都进过回收站：{result}"
    );
    assert_eq!(
        result["deletedRows"].as_u64(),
        Some(1),
        "只有 s2 的行可删：{result}"
    );
    assert_eq!(result["sessionIds"], json!(["s2"]), "{result}");
    let skipped = result["skipped"].as_array().expect("skipped");
    assert!(
        skipped
            .iter()
            .any(|item| item["reason"] == "row-guard-invalid" && item["sessionId"] == "s1"),
        "{skipped:?}"
    );
    assert!(
        !skipped
            .iter()
            .any(|item| item["reason"] == "row-guard-mismatch"),
        "畸形 guard 不得复用 row-guard-mismatch（那是行被客户端改动的正常保护）：{skipped:?}"
    );

    let conn = Connection::open(sandbox.data_root.join("workbuddy.db")).expect("开库");
    let remaining: Vec<String> = {
        let mut stmt = conn
            .prepare("SELECT id FROM sessions ORDER BY id")
            .expect("准备查询");
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .expect("查询行");
        rows.map(|row| row.expect("读 id")).collect()
    };
    assert_eq!(remaining, vec!["s1".to_string()], "s1 的行必须保留");
    assert!(
        !sandbox.data_root.join("projects/ws/s1.jsonl").exists(),
        "s1 的文件必须已移动"
    );
    assert!(
        !sandbox.data_root.join("projects/ws/s2.jsonl").exists(),
        "s2 的文件必须已移动"
    );
}

#[test]
fn absent_or_null_row_guard_keeps_legacy_skip_row_check() {
    let _guard = lock_snapshot();
    let sandbox = Sandbox::new("row-guard-absent");
    sandbox.make_db(&[("s1", None), ("s2", None)]);
    sandbox.write_session_assets("s1");
    sandbox.write_session_assets("s2");

    let body_of = |id: &str| {
        fingerprinted(
            &sandbox.data_root.join(format!("projects/ws/{id}.jsonl")),
            "body",
        )
    };
    let no_key = paths_target("s1", vec![body_of("s1")], true, None);
    let mut null_guard = paths_target("s2", vec![body_of("s2")], true, None);
    null_guard["rowGuard"] = Value::Null;

    let result = sandbox
        .session_clean(Value::Array(vec![no_key, null_guard]), false)
        .expect("省略 rowGuard 是合法老请求");
    assert_eq!(
        result["deletedRows"].as_u64(),
        Some(2),
        "省略 / null 都表示不做行级校验，必须照删行：{result}"
    );
    assert_eq!(result["sessionIds"], json!(["s1", "s2"]), "{result}");
    assert!(
        result["skipped"].as_array().expect("skipped").is_empty(),
        "不得把「没给 guard」记成任何 skip：{result}"
    );
}

#[test]
fn non_integer_deleted_at_counts_as_invalid_guard() {
    let _guard = lock_snapshot();
    let sandbox = Sandbox::new("row-guard-nan");
    sandbox.make_db(&[("s1", None)]);
    sandbox.write_session_assets("s1");

    let target = paths_target(
        "s1",
        vec![fingerprinted(
            &sandbox.data_root.join("projects/ws/s1.jsonl"),
            "body",
        )],
        true,
        Some(json!({"updatedAt": 2, "deletedAt": "不是数字"})),
    );
    let result = sandbox
        .session_clean(Value::Array(vec![target]), false)
        .expect("执行成功");
    assert_eq!(result["deletedRows"].as_u64(), Some(0), "{result}");
    assert_eq!(result["moved"].as_u64(), Some(1), "文件仍按指纹处理");
    assert!(
        result["skipped"]
            .as_array()
            .expect("skipped")
            .iter()
            .any(|item| item["reason"] == "row-guard-invalid"),
        "{result}"
    );
}

#[test]
fn request_shape_errors_still_fail_the_whole_batch() {
    let _guard = lock_snapshot();
    let sandbox = Sandbox::new("request-shape");
    sandbox.make_db(&[("s1", None)]);
    sandbox.write_session_assets("s1");
    let body = fingerprinted(&sandbox.data_root.join("projects/ws/s1.jsonl"), "body");

    let cases: Vec<(&str, Value)> = vec![
        ("targets 必须是数组", json!({"kind": "sessionPaths"})),
        ("没有选择要清理的内容", json!([])),
        ("target 缺少 kind", json!([{"id": "s1", "paths": []}])),
        (
            "未知的 target 类型：nope",
            json!([{"kind": "nope", "id": "s1", "paths": []}]),
        ),
        (
            "sessionPaths 缺少 id",
            json!([{"kind": "sessionPaths", "deleteRow": true, "paths": [body.clone()]}]),
        ),
        (
            "sessionPaths 缺少 paths 数组",
            json!([{"kind": "sessionPaths", "id": "s1", "deleteRow": true}]),
        ),
    ];

    for (expected, targets) in cases {
        // dry-run 与 execute 都必须大声失败：这两档错误在计划期就能判定。
        for dry_run in [true, false] {
            let error = sandbox
                .session_clean(targets.clone(), dry_run)
                .expect_err(&format!("{expected} 必须整批失败（dryRun={dry_run}）"));
            assert_eq!(error, expected, "错误文案是稳定契约");
        }
    }

    // 整批失败 = 零写入：文件与行都还在，回收站与备份都没建。
    assert!(sandbox.data_root.join("projects/ws/s1.jsonl").exists());
    let conn = Connection::open(sandbox.data_root.join("workbuddy.db")).expect("开库");
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM sessions WHERE id='s1'", [], |row| {
            row.get(0)
        })
        .expect("查行");
    assert_eq!(rows, 1, "请求形状错误不得删行");
    drop(conn);
    assert!(!sandbox.roots.trash_root().exists(), "不得创建回收站");
    assert!(
        !sandbox.roots.storage_backup_root().exists(),
        "不得产生备份"
    );
}

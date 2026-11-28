//! 「客户端已删除」会话的计数与批量清理口径（R9-06）。
//!
//! 三个用例覆盖三种资产包：软删除且有残留文件 / 软删除但只剩数据库行 / 无行的孤儿。
//! 计数与批量 `targets` 必须同源：页面提示的「M 个有残留」与「清理残留文件」点下去
//! 真正删的东西必须是同一批会话，否则会出现「提示说有 1 个、点下去报没有可删子项」。

use super::fixture::{lock_snapshot, Sandbox};
use crate::modules::variant::WbVariant;
use serde_json::{json, Value};

/// 扫描总览里的 `sessions.counts`（与页面顶部提示条同一个来源）。
fn counts(sandbox: &Sandbox) -> Value {
    let value = super::super::scan_at(&sandbox.roots, WbVariant::Cn, &sandbox.data_root, true);
    value["sessions"]["counts"].clone()
}

/// 会话资产包里的 `bytes` / `files`（与 `counts.softDeletedBytes` 必须同口径）。
fn bundle_usage(sandbox: &Sandbox, id: &str) -> (i64, i64) {
    let payload = super::super::sessions_payload(&sandbox.roots, WbVariant::Cn, &sandbox.data_root);
    let bundle = payload["sessions"]
        .as_array()
        .expect("会话数组")
        .iter()
        .find(|item| item["id"] == id)
        .expect("找到会话");
    (
        bundle["bytes"].as_i64().unwrap_or(0),
        bundle["files"].as_i64().unwrap_or(0),
    )
}

/// 三种资产包一次造齐：软删除 + 有文件、软删除 + 仅数据库行、无行 + 仅残留文件。
fn seed(sandbox: &Sandbox) {
    sandbox.make_db(&[
        ("with-files", Some(1_700_000_000_000)),
        ("row-only", Some(1_700_000_000_001)),
        ("live", None),
    ]);
    sandbox.write_session_assets("with-files");
    // 孤儿：只有正文文件，任何档位库都没有这一行。
    std::fs::write(
        sandbox.data_root.join("projects/ws/orphan.jsonl"),
        b"{\"type\":\"user\"}\n",
    )
    .expect("写孤儿正文");
}

#[test]
fn soft_deleted_counts_report_bytes_only_for_sessions_with_files() {
    let _guard = lock_snapshot();
    let sandbox = Sandbox::new("soft-deleted-counts");
    seed(&sandbox);

    let counts = counts(&sandbox);
    assert_eq!(counts["softDeleted"], 2, "两条行被软删除：{counts}");
    assert_eq!(
        counts["softDeletedWithFiles"], 1,
        "只有 with-files 还有残留文件：{counts}"
    );

    let (bytes, files) = bundle_usage(&sandbox, "with-files");
    assert!(files > 0, "夹具必须有残留文件：{files}");
    assert_eq!(
        counts["softDeletedBytes"], bytes,
        "软删除体积只累加存在子项，与资产包同口径：{counts}"
    );

    // 仅数据库行的那条不贡献体积（`Usage::default()` 天然 0）。
    let (row_only_bytes, row_only_files) = bundle_usage(&sandbox, "row-only");
    assert_eq!(row_only_files, 0);
    assert_eq!(row_only_bytes, 0);
    assert_eq!(
        counts["orphan"], 1,
        "无行的残留文件算孤儿，不算软删除：{counts}"
    );
    assert_eq!(counts["live"], 1, "存活行不受影响：{counts}");
}

#[test]
fn residual_targets_only_select_soft_deleted_sessions_with_files() {
    let _guard = lock_snapshot();
    let sandbox = Sandbox::new("soft-deleted-targets");
    seed(&sandbox);

    let payload = super::super::sessions_payload(&sandbox.roots, WbVariant::Cn, &sandbox.data_root);
    let sessions = payload["sessions"].as_array().expect("会话数组").clone();
    // 前端口径：只选 `softDeleted && total().files > 0`，`entries` 只放实际存在的 kind。
    let targets: Vec<Value> = sessions
        .iter()
        .filter(|item| {
            item["rowStatus"] == "softDeleted" && item["files"].as_i64().unwrap_or(0) > 0
        })
        .map(|item| {
            let entries: Vec<Value> = item["entries"]
                .as_array()
                .expect("子项数组")
                .iter()
                .filter(|entry| entry["exists"] == true)
                .map(|entry| entry["kind"].clone())
                .collect();
            json!({ "kind": "session", "id": item["id"], "entries": entries })
        })
        .collect();
    assert_eq!(targets.len(), 1, "只应命中一条有残留的软删除会话");
    assert_eq!(targets[0]["id"], "with-files");

    let plan = sandbox
        .session_clean(Value::Array(targets.clone()), true)
        .expect("dry-run 应成功");
    assert_eq!(plan["dryRun"], true);
    let items = plan["items"].as_array().expect("计划条目");
    assert!(!items.is_empty(), "计划里必须有残留文件：{plan}");
    assert!(
        items.iter().all(|item| item["sessionId"] == "with-files"),
        "计划只能包含预期目标：{plan}"
    );
    assert_eq!(
        plan["rows"].as_array().map(|rows| rows.len()),
        Some(0),
        "未传 deleteRow 时默认不删数据库行：{plan}"
    );
    assert_eq!(
        plan["bytes"].as_i64(),
        Some(bundle_usage(&sandbox, "with-files").0),
        "计划体积与提示条同口径：{plan}"
    );
}

#[test]
fn delete_row_option_is_explicit_and_keeps_row_by_default() {
    let _guard = lock_snapshot();
    let sandbox = Sandbox::new("soft-deleted-delete-row");
    seed(&sandbox);

    // 只清文件：行必须还在（无行时列表里仍显示「仅数据库行」是预期行为）。
    let without_row = sandbox
        .session_clean(
            json!([{ "kind": "session", "id": "with-files", "entries": ["body", "sidecar"] }]),
            false,
        )
        .expect("清理残留文件成功");
    assert_eq!(without_row["deletedRows"], 0);

    let conn = rusqlite::Connection::open(sandbox.data_root.join("workbuddy.db")).expect("开库");
    let live_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sessions WHERE id='with-files'",
            [],
            |row| row.get(0),
        )
        .expect("查行");
    assert_eq!(live_rows, 1, "不勾「同时删除数据库行」时行必须保留");

    // 显式勾选才删行：文案必须提示云端可能拉回。
    let with_row = sandbox
        .session_clean(
            json!([{ "kind": "session", "id": "with-files", "deleteRow": true }]),
            false,
        )
        .expect("删行成功");
    assert_eq!(with_row["deletedRows"], 1);
    let warnings = with_row["warnings"].as_array().cloned().unwrap_or_default();
    assert!(
        warnings
            .iter()
            .any(|item| item.as_str().unwrap_or_default().contains("云端")),
        "必须提示云端可能拉回：{warnings:?}"
    );
}

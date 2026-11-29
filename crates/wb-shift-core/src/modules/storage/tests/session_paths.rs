//! R7-06 `sessionPaths` 指纹执行 + 批量容错测试。
//!
//! 全部在临时沙箱造数：不读写真实账号 / 客户端数据；破坏性调用只针对临时目录。
//! 备份去重的用例在 `backup_reuse.rs`（本文件已接近 500 行门槛）。

use super::fixture::{fingerprinted, list_backup_dbs, lock_snapshot, paths_target, Sandbox};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::path::Path;

#[test]
fn session_paths_six_positive_shapes_pass_and_move() {
    let _guard = lock_snapshot();
    let sandbox = Sandbox::new("paths-positive");
    sandbox.make_db(&[("s1", None)]);
    sandbox.write_session_assets("s1");

    let root = &sandbox.data_root;
    let paths = vec![
        fingerprinted(&root.join("projects/ws/s1.jsonl"), "body"),
        fingerprinted(&root.join("projects/ws/s1"), "sidecar"),
        fingerprinted(&root.join("artifact-index/s1.json"), "artifact-index"),
        fingerprinted(&root.join("file-history/s1"), "file-history"),
        fingerprinted(&root.join("changes-index/s1.json"), "changes-index"),
        fingerprinted(&root.join("changes-detail/s1"), "changes-detail"),
    ];
    let target = paths_target(
        "s1",
        paths,
        true,
        Some(json!({"updatedAt": 2, "deletedAt": 0})),
    );

    let plan = sandbox
        .session_clean(Value::Array(vec![target.clone()]), true)
        .expect("dry-run 应成功");
    assert_eq!(plan["items"].as_array().map(|items| items.len()), Some(6));
    assert!(plan["skipped"].as_array().unwrap().is_empty(), "{plan}");

    let result = sandbox
        .session_clean(Value::Array(vec![target]), false)
        .expect("执行成功");
    assert_eq!(result["moved"].as_u64(), Some(6), "{result}");
    assert_eq!(result["deletedRows"].as_u64(), Some(1), "{result}");
    assert_eq!(result["sessionIds"], json!(["s1"]), "{result}");
    assert_eq!(result["movedSessionIds"], json!(["s1"]), "{result}");
    assert!(
        result["failures"].as_array().unwrap().is_empty(),
        "{result}"
    );
}

#[test]
fn session_paths_reject_negative_shapes_but_keep_legal_item() {
    let _guard = lock_snapshot();
    let sandbox = Sandbox::new("paths-negative");
    sandbox.make_db(&[("s1", None)]);
    sandbox.write_session_assets("s1");
    // 反例素材：白名单内的日志、别的 id 的正文与目录、根外文件。
    std::fs::create_dir_all(sandbox.data_root.join("logs")).expect("建日志目录");
    std::fs::write(sandbox.data_root.join("logs/x.log"), b"log").expect("写日志");
    std::fs::write(sandbox.data_root.join("projects/ws/other.jsonl"), b"{}").expect("写别 id 正文");
    std::fs::create_dir_all(sandbox.data_root.join("projects/ws/other")).expect("建别 id 目录");
    let outside = sandbox.base.join("outside.txt");
    std::fs::write(&outside, b"x").expect("写根外文件");

    let data = |rel: &str| sandbox.data_root.join(rel).to_string_lossy().to_string();
    let legal = fingerprinted(&sandbox.data_root.join("projects/ws/s1.jsonl"), "body");
    let paths = vec![
        legal,
        // 1. 白名单内但不是会话资产（`logs/` 不在 6 类里）。
        json!({ "kind": "body", "path": data("logs/x.log"), "bytes": 1, "files": 1, "mtimeMs": 1 }),
        // 2. `..` 越界。
        json!({ "kind": "body", "path": data("../escape.txt"), "bytes": 1, "files": 1, "mtimeMs": 1 }),
        // 3. 形状对但 id 与 target.id 不匹配（projects 下别的会话正文）。
        json!({ "kind": "body", "path": data("projects/ws/other.jsonl"), "bytes": 1, "files": 1, "mtimeMs": 1 }),
        // 4. 同上，但走附属目录分支。
        json!({ "kind": "sidecar", "path": data("projects/ws/other"), "bytes": 1, "files": 1, "mtimeMs": 1 }),
        // 5. 完全在白名单根之外。
        json!({ "kind": "body", "path": outside.to_string_lossy(), "bytes": 1, "files": 1, "mtimeMs": 1 }),
        // 6. `projects/**` 的 `**` 至少一层：`projects/<id>` 不是会话附属目录。
        json!({ "kind": "sidecar", "path": data("projects/s1"), "bytes": 1, "files": 1, "mtimeMs": 1 }),
        // 7. 形状对但声明 kind 与推导结果不符。
        json!({ "kind": "sidecar", "path": data("projects/ws/s1.jsonl"), "bytes": 1, "files": 1, "mtimeMs": 1 }),
    ];
    let target = paths_target("s1", paths, false, None);

    let result = sandbox
        .session_clean(Value::Array(vec![target]), false)
        .expect("整批不得因反例失败");
    let skipped = result["skipped"].as_array().expect("skipped 数组");
    let reasons: Vec<&str> = skipped
        .iter()
        .filter_map(|item| item["reason"].as_str())
        .collect();
    assert_eq!(
        reasons,
        vec![
            "shape-mismatch",
            "out-of-root",
            "shape-mismatch",
            "shape-mismatch",
            "out-of-root",
            "shape-mismatch",
            "kind-mismatch",
        ],
        "每条反例都要给出正确原因：{skipped:?}"
    );
    // 合法正文仍被移走。
    assert!(
        !sandbox.data_root.join("projects/ws/s1.jsonl").exists(),
        "合法项必须照删"
    );
    // 反例素材原样保留。
    assert!(sandbox.data_root.join("logs/x.log").exists());
    assert!(sandbox.data_root.join("projects/ws/other.jsonl").exists());
    assert!(outside.exists());
}

#[test]
fn session_paths_fingerprint_mismatch_skips_but_keeps_other_items() {
    let _guard = lock_snapshot();
    let sandbox = Sandbox::new("paths-fingerprint");
    sandbox.make_db(&[("s1", None)]);
    sandbox.write_session_assets("s1");

    let body = sandbox.data_root.join("projects/ws/s1.jsonl");
    let index = sandbox.data_root.join("artifact-index/s1.json");
    // 正文指纹故意报错（bytes 写成 999999）；索引指纹正确。
    let mut bad_body = fingerprinted(&body, "body");
    bad_body["bytes"] = json!(999_999);
    let paths = vec![bad_body, fingerprinted(&index, "artifact-index")];
    let target = paths_target("s1", paths, false, None);

    let result = sandbox
        .session_clean(Value::Array(vec![target]), false)
        .expect("执行成功");
    let skipped = result["skipped"].as_array().expect("skipped 数组");
    assert_eq!(skipped.len(), 1, "{skipped:?}");
    assert_eq!(skipped[0]["reason"], "fingerprint-mismatch");
    assert!(body.exists(), "指纹不符的正文不得移动");
    assert!(!index.exists(), "指纹一致的索引必须照删");
}

#[test]
fn session_paths_failure_one_item_does_not_block_row_deletion() {
    let _guard = lock_snapshot();
    let sandbox = Sandbox::new("paths-failure");
    sandbox.make_db(&[("s1", None)]);
    sandbox.write_session_assets("s1");

    let victim = sandbox.data_root.join("projects/ws/s1.jsonl");
    let history = sandbox.data_root.join("file-history/s1");
    // 先取指纹（注入后仍要能读到元数据），再让该项在移动时必然失败。
    let paths = vec![
        fingerprinted(&victim, "body"),
        fingerprinted(&history, "file-history"),
    ];
    let _blocked = unmovable(&victim);

    let target = paths_target(
        "s1",
        paths,
        true,
        Some(json!({"updatedAt": 2, "deletedAt": 0})),
    );
    // 计划项数与执行结果必须能完整对账（前端「确认框内容 = 提交内容」依赖这条）。
    let plan = sandbox
        .session_clean(Value::Array(vec![target.clone()]), true)
        .expect("dry-run 成功");
    let planned = plan["items"].as_array().map(Vec::len).unwrap_or(0) as u64;

    let result = sandbox
        .session_clean(Value::Array(vec![target]), false)
        .expect("执行成功");

    assert_eq!(
        result["failures"].as_array().map(|f| f.len()),
        Some(1),
        "{result}"
    );
    assert!(!history.exists(), "其余项必须照删");
    assert_eq!(result["deletedRows"].as_u64(), Some(1), "有失败仍必须删行");
    assert_eq!(result["sessionIds"], json!(["s1"]), "{result}");

    // moved + failures + 「执行前已消失」= 计划项数，不留无声黑洞。
    let moved = result["moved"].as_u64().unwrap_or(0);
    let failed = result["failures"].as_array().map(Vec::len).unwrap_or(0) as u64;
    let vanished = result["skipped"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter(|item| item["reason"] == "missing")
                .count()
        })
        .unwrap_or(0) as u64;
    assert_eq!(
        planned,
        moved + failed + vanished,
        "计划项必须对账：{result}"
    );
    assert_eq!(vanished, 0, "本用例没有让文件在执行前消失");
}

#[test]
fn row_guard_mismatch_skips_row_but_matching_guard_deletes_it() {
    let _guard = lock_snapshot();
    let sandbox = Sandbox::new("row-guard");
    sandbox.make_db(&[("s1", None)]);
    sandbox.write_session_assets("s1");

    // guard 的 updatedAt 与库不一致 → 不删行，进 skipped。
    let mismatch = paths_target(
        "s1",
        vec![fingerprinted(
            &sandbox.data_root.join("projects/ws/s1.jsonl"),
            "body",
        )],
        true,
        Some(json!({"updatedAt": 999_999, "deletedAt": 0})),
    );
    let result = sandbox
        .session_clean(Value::Array(vec![mismatch]), false)
        .expect("执行成功");
    assert_eq!(result["deletedRows"].as_u64(), Some(0), "{result}");
    let skipped = result["skipped"].as_array().expect("skipped");
    assert!(
        skipped
            .iter()
            .any(|item| item["reason"] == "row-guard-mismatch"),
        "{skipped:?}"
    );
    let conn = Connection::open(sandbox.data_root.join("workbuddy.db")).expect("开库");
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM sessions WHERE id='s1'", [], |row| {
            row.get(0)
        })
        .expect("查行");
    assert_eq!(rows, 1, "guard 不一致不得删行");
    drop(conn);

    // guard 一致 → 删行进 sessionIds。
    let matching = paths_target(
        "s1",
        vec![fingerprinted(
            &sandbox.data_root.join("projects/ws/s1.jsonl"),
            "body",
        )],
        true,
        Some(json!({"updatedAt": 2, "deletedAt": 0})),
    );
    let result = sandbox
        .session_clean(Value::Array(vec![matching]), false)
        .expect("执行成功");
    assert_eq!(result["deletedRows"].as_u64(), Some(1), "{result}");
    assert_eq!(result["sessionIds"], json!(["s1"]), "{result}");
}

#[test]
fn session_paths_dry_run_writes_nothing() {
    let _guard = lock_snapshot();
    let sandbox = Sandbox::new("paths-dryrun");
    sandbox.make_db(&[("s1", None)]);
    sandbox.write_session_assets("s1");

    let body = sandbox.data_root.join("projects/ws/s1.jsonl");
    let before = std::fs::metadata(&body)
        .expect("读元数据")
        .modified()
        .expect("读 mtime");
    let target = paths_target(
        "s1",
        vec![fingerprinted(&body, "body")],
        true,
        Some(json!({"updatedAt": 2, "deletedAt": 0})),
    );
    let plan = sandbox
        .session_clean(Value::Array(vec![target]), true)
        .expect("dry-run 成功");
    assert_eq!(plan["dryRun"], true);
    assert!(plan["sessionIds"].as_array().unwrap().is_empty());
    assert!(plan["movedSessionIds"].as_array().unwrap().is_empty());
    assert!(plan["reusedBackup"].is_null());

    assert!(body.exists(), "dry-run 不得移动文件");
    assert_eq!(
        std::fs::metadata(&body)
            .expect("读元数据")
            .modified()
            .expect("读 mtime"),
        before,
        "dry-run 不得改 mtime"
    );
    assert!(
        !sandbox.roots.trash_root().exists(),
        "dry-run 不得创建回收站"
    );
    assert!(
        !sandbox.roots.storage_backup_root().exists(),
        "dry-run 不得产生备份"
    );
}

#[test]
fn row_unavailable_degrades_to_skip_and_still_moves_files() {
    let _guard = lock_snapshot();
    let sandbox = Sandbox::new("row-unavailable");
    sandbox.make_db(&[("s1", None)]);
    sandbox.write_session_assets("s1");
    // 该档位没有 sessions 表（国际版真实情况）：读行失败不得让整批失败。
    let conn = Connection::open(sandbox.data_root.join("workbuddy.db")).expect("开库");
    conn.execute_batch("DROP TABLE sessions").expect("删表");
    drop(conn);

    let target = paths_target(
        "s1",
        vec![fingerprinted(
            &sandbox.data_root.join("projects/ws/s1.jsonl"),
            "body",
        )],
        true,
        Some(json!({"updatedAt": 2, "deletedAt": 0})),
    );
    let result = sandbox
        .session_clean(Value::Array(vec![target]), false)
        .expect("整批不得失败");
    assert_eq!(result["deletedRows"].as_u64(), Some(0), "{result}");
    assert_eq!(result["moved"].as_u64(), Some(1), "文件仍按各项结果处理");
    assert!(
        result["skipped"]
            .as_array()
            .expect("skipped")
            .iter()
            .any(|item| item["reason"] == "row-unavailable"),
        "{result}"
    );
    assert!(
        list_backup_dbs(&sandbox.roots).is_empty(),
        "没有可删的行时不得产生备份"
    );
}

#[test]
fn batch_twenty_targets_share_one_trash_entry_and_one_backup() {
    let _guard = lock_snapshot();
    let sandbox = Sandbox::new("batch-twenty");
    let ids: Vec<String> = (0..20).map(|index| format!("s{index:02}")).collect();
    let rows: Vec<(&str, Option<i64>)> = ids.iter().map(|id| (id.as_str(), None)).collect();
    sandbox.make_db(&rows);
    for id in &ids {
        sandbox.write_session_assets(id);
    }

    let targets: Vec<Value> = ids
        .iter()
        .map(|id| {
            paths_target(
                id,
                vec![fingerprinted(
                    &sandbox.data_root.join(format!("projects/ws/{id}.jsonl")),
                    "body",
                )],
                true,
                Some(json!({"updatedAt": 2, "deletedAt": 0})),
            )
        })
        .collect();

    let result = sandbox
        .session_clean(Value::Array(targets), false)
        .expect("批量清理成功");
    assert_eq!(result["deletedRows"].as_u64(), Some(20), "{result}");
    assert_eq!(
        result["sessionIds"].as_array().map(Vec::len),
        Some(20),
        "{result}"
    );
    assert_eq!(
        result["movedSessionIds"].as_array().map(Vec::len),
        Some(20),
        "{result}"
    );
    assert!(result["skipped"].as_array().unwrap().is_empty(), "{result}");
    assert_eq!(list_backup_dbs(&sandbox.roots).len(), 1, "批量只备份一次");
}

/// 故障注入守卫：让 `path` 在 `move_unit` 里必然失败，`Drop` 时恢复现场。
///
/// 平台差异：Windows 用独占句柄（`share_mode(0)`）挡住重命名与复制；
/// Unix 把父目录改成只读，重命名失败、`remove_source` 也失败。
struct Unmovable {
    #[cfg(windows)]
    _held: std::fs::File,
    #[cfg(unix)]
    dir: std::path::PathBuf,
}

#[cfg(windows)]
fn unmovable(path: &Path) -> Unmovable {
    use std::os::windows::fs::OpenOptionsExt;
    // `share_mode(0)`：不允许后续任何句柄打开该文件，`rename` / `fs::copy` 都会失败。
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(path)
        .expect("独占打开目标文件");
    Unmovable { _held: held }
}

#[cfg(windows)]
impl Drop for Unmovable {
    fn drop(&mut self) {}
}

#[cfg(unix)]
fn unmovable(path: &Path) -> Unmovable {
    use std::os::unix::fs::PermissionsExt;
    let dir = path.parent().expect("父目录").to_path_buf();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).expect("父目录改只读");
    Unmovable { dir }
}

#[cfg(unix)]
impl Drop for Unmovable {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.dir, std::fs::Permissions::from_mode(0o755));
    }
}

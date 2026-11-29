//! R7-06 备份去重：同 `data_root` 下 ≤10 分钟且 `(size, mtime, walSize)` 完全一致的备份
//! 必须复用，不再复制整库；指纹变了或超过时间窗则新建。
//!
//! 单独成文件的原因：`session_paths.rs` 已经接近 500 行门槛（`scripts/check-structure.mjs`）。

use super::fixture::{fingerprinted, list_backup_dbs, lock_snapshot, paths_target, Sandbox};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::path::Path;

#[test]
fn backup_reused_within_window_when_source_unchanged() {
    let _guard = lock_snapshot();
    let sandbox = Sandbox::new("backup-reuse");
    sandbox.make_db(&[("s1", None), ("s2", None)]);
    sandbox.write_session_assets("s1");
    sandbox.write_session_assets("s2");

    let db = sandbox.data_root.join("workbuddy.db");
    let before = snapshot_db(&db);

    let target1 = paths_target(
        "s1",
        vec![fingerprinted(
            &sandbox.data_root.join("projects/ws/s1.jsonl"),
            "body",
        )],
        true,
        Some(json!({"updatedAt": 2, "deletedAt": 0})),
    );
    let first = sandbox
        .session_clean(Value::Array(vec![target1]), false)
        .expect("第一次清理成功");
    assert!(first["reusedBackup"].is_null(), "首次必须新建备份");
    let backups = list_backup_dbs(&sandbox.roots);
    assert_eq!(backups.len(), 1, "首次只产生一份备份");

    // 把库还原成「备份那一刻」的字节 + mtime，模拟源库自上次备份后未变。
    restore_db(&db, &before);

    let target2 = paths_target(
        "s2",
        vec![fingerprinted(
            &sandbox.data_root.join("projects/ws/s2.jsonl"),
            "body",
        )],
        true,
        Some(json!({"updatedAt": 2, "deletedAt": 0})),
    );
    let second = sandbox
        .session_clean(Value::Array(vec![target2]), false)
        .expect("第二次清理成功");
    assert!(
        !second["reusedBackup"].is_null(),
        "源库未变时必须复用备份：{second}"
    );
    let reused = second["reusedBackup"]
        .as_str()
        .expect("复用路径")
        .to_string();
    assert_eq!(
        sandbox
            .roots
            .store
            .join(reused.replace('/', std::path::MAIN_SEPARATOR_STR)),
        backups[0],
        "复用必须指向第一份备份"
    );
    assert_eq!(
        list_backup_dbs(&sandbox.roots).len(),
        1,
        "复用不得产生第二份备份"
    );
}

#[test]
fn backup_not_reused_when_fingerprint_changes_or_window_expired() {
    let _guard = lock_snapshot();
    let sandbox = Sandbox::new("backup-noreuse");
    sandbox.make_db(&[("s1", None), ("s2", None), ("s3", None)]);
    sandbox.write_session_assets("s1");
    sandbox.write_session_assets("s2");
    sandbox.write_session_assets("s3");

    let target = |id: &str| {
        paths_target(
            id,
            vec![fingerprinted(
                &sandbox.data_root.join(format!("projects/ws/{id}.jsonl")),
                "body",
            )],
            true,
            Some(json!({"updatedAt": 2, "deletedAt": 0})),
        )
    };

    let first = sandbox
        .session_clean(Value::Array(vec![target("s1")]), false)
        .expect("第一次清理成功");
    assert!(first["reusedBackup"].is_null());

    // 源库内容变化（插入一行）→ 指纹不一致，不复用。
    let conn = Connection::open(sandbox.data_root.join("workbuddy.db")).expect("开库");
    conn.execute(
        "INSERT INTO sessions (id, cwd, user_id, title, created_at, updated_at, deleted_at, is_playground)
         VALUES ('extra', 'D:/proj', 'u1', 'x', 1, 2, NULL, 0)",
        [],
    )
    .expect("插行改库");
    drop(conn);
    let second = sandbox
        .session_clean(Value::Array(vec![target("s2")]), false)
        .expect("第二次清理成功");
    assert!(second["reusedBackup"].is_null(), "库内容变化不得复用备份");
    assert_eq!(list_backup_dbs(&sandbox.roots).len(), 2);

    // 把已有备份的时间戳改到 11 分钟前 → 超时不复用。
    let root = sandbox.roots.storage_backup_root();
    for entry in std::fs::read_dir(&root).expect("读备份根").flatten() {
        let meta = entry.path().join("cn.meta.json");
        if let Ok(text) = std::fs::read_to_string(&meta) {
            let mut value: Value = serde_json::from_str(&text).expect("指纹 JSON");
            value["createdAt"] = json!(super::super::trash::now_ms() - 11 * 60 * 1000);
            std::fs::write(&meta, serde_json::to_string_pretty(&value).expect("序列化"))
                .expect("回写指纹");
        }
    }
    let third = sandbox
        .session_clean(Value::Array(vec![target("s3")]), false)
        .expect("第三次清理成功");
    assert!(third["reusedBackup"].is_null(), "超时不得复用备份");
    assert_eq!(list_backup_dbs(&sandbox.roots).len(), 3);
}

/// 源库状态快照：字节 + mtime，用于把库还原成备份那一刻的样子。
struct DbSnapshot {
    bytes: Vec<u8>,
    mtime: std::time::SystemTime,
}

fn snapshot_db(path: &Path) -> DbSnapshot {
    DbSnapshot {
        bytes: std::fs::read(path).expect("读库快照"),
        mtime: std::fs::metadata(path)
            .expect("读库元数据")
            .modified()
            .expect("读库 mtime"),
    }
}

fn restore_db(path: &Path, snapshot: &DbSnapshot) {
    std::fs::write(path, &snapshot.bytes).expect("还原库字节");
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .expect("打开库");
    file.set_modified(snapshot.mtime).expect("还原库 mtime");
}

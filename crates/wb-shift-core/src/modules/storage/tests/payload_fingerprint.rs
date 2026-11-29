//! `sessions` 列表 → `sessionPaths` 请求的**闭环**测试（R7-06 联调缺口）。
//!
//! 锁三件事：
//! 1. `entries[].mtimeMs` 必须是列表生成那一刻的真实磁盘 mtime（前端指纹的基准）；
//! 2. `rowGuard.deletedAt` 必须是行里真实的 `deleted_at`（软删行不能恒为 0，
//!    否则 R7-07「清理全部已删除行」一条都删不掉）；
//! 3. 后端对 `mtimeMs` 缺省 / 为 0 的调用方退化为 `bytes` + `files` 两项，
//!    且孤儿行（无数据库行）照样能删掉残留文件。
//!
//! 全部在临时目录造数，不读写真实 `~/.workbuddy`。

use super::fixture::{lock_snapshot, paths_target, Sandbox};
use crate::modules::variant::WbVariant;
use serde_json::{json, Value};

/// 把列表里的一条会话原样翻成 `sessionPaths` 目标（就是前端 C 轨道做的事）。
fn target_from_bundle(bundle: &Value, delete_row: bool) -> Value {
    let paths: Vec<Value> = bundle["entries"]
        .as_array()
        .expect("entries 数组")
        .iter()
        .filter(|entry| entry["exists"] == json!(true))
        .map(|entry| {
            json!({
                "kind": entry["kind"],
                "path": entry["path"],
                "bytes": entry["bytes"],
                "files": entry["files"],
                "mtimeMs": entry["mtimeMs"],
            })
        })
        .collect();
    paths_target(
        bundle["id"].as_str().expect("id"),
        paths,
        delete_row,
        Some(bundle["rowGuard"].clone()),
    )
}

fn bundle_of<'a>(payload: &'a Value, id: &str) -> &'a Value {
    payload["sessions"]
        .as_array()
        .expect("sessions 数组")
        .iter()
        .find(|item| item["id"] == id)
        .unwrap_or_else(|| panic!("列表里没有 {id}"))
}

/// 磁盘 mtime 的毫秒表示（与 `trash::mtime_ms` 同一算法）。
fn millis_of(path: &std::path::Path) -> i64 {
    std::fs::metadata(path)
        .expect("读元数据")
        .modified()
        .expect("读 mtime")
        .duration_since(std::time::UNIX_EPOCH)
        .expect("早于 1970")
        .as_millis() as i64
}

#[test]
fn session_payload_supplies_entry_mtime_and_row_guard() {
    let _guard = lock_snapshot();
    let sandbox = Sandbox::new("payload-guard");
    // 软删行：deleted_at 有真实值（前端以前只能填 0，会整批 row-guard-mismatch）。
    sandbox.make_db(&[("s1", Some(1_795_873_544_502))]);
    sandbox.write_session_assets("s1");

    // 库里的真实值，作为断言基准。
    let conn = rusqlite::Connection::open(sandbox.data_root.join("workbuddy.db")).expect("开库");
    let (updated_at, deleted_at): (i64, i64) = conn
        .query_row(
            "SELECT updated_at, deleted_at FROM sessions WHERE id='s1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("查行");
    drop(conn);

    let payload = super::super::sessions_payload(&sandbox.roots, WbVariant::Cn, &sandbox.data_root);
    let bundle = bundle_of(&payload, "s1");

    assert_eq!(bundle["rowGuard"]["updatedAt"].as_i64(), Some(updated_at));
    assert_eq!(
        bundle["rowGuard"]["deletedAt"].as_i64(),
        Some(deleted_at),
        "软删行必须回传真实 deleted_at：{bundle}"
    );
    assert_eq!(bundle["rowStatus"], "softDeleted");

    // 每个存在的子项都要带真实 mtime，且与磁盘一致。
    let entries = bundle["entries"].as_array().expect("entries");
    let existing: Vec<&Value> = entries
        .iter()
        .filter(|entry| entry["exists"] == json!(true))
        .collect();
    assert!(!existing.is_empty(), "夹具应至少有一个存在的子项");
    for entry in &existing {
        let path = std::path::PathBuf::from(entry["path"].as_str().expect("path"));
        let expected = millis_of(&path);
        let actual = entry["mtimeMs"]
            .as_i64()
            .unwrap_or_else(|| panic!("{} 的 mtimeMs 必须是 JSON number", path.display()));
        // ±2s 容差：不同文件系统（exFAT / 网络盘）的 mtime 精度是秒级，毫秒会互相磨平；
        // 这里要证明的是「取的是磁盘真值」而不是「逐位相等」。
        assert!(
            (actual - expected).abs() <= 2_000,
            "{} 的 mtimeMs={actual} 与磁盘值 {expected} 相差超过 2s",
            path.display()
        );
        assert_ne!(actual, 0, "存在的子项不得报 0");
    }

    // 闭环：把列表原样提交回去，必须一项都不 skipped，且行真的被删掉。
    let target = target_from_bundle(bundle, true);
    let result = sandbox
        .session_clean(Value::Array(vec![target]), false)
        .expect("执行成功");
    assert!(
        result["skipped"].as_array().unwrap().is_empty(),
        "列表 → 请求不得出现 skipped：{result}"
    );
    assert_eq!(result["deletedRows"].as_u64(), Some(1), "{result}");
    assert_eq!(result["sessionIds"], json!(["s1"]), "{result}");
    assert_eq!(
        result["moved"].as_u64(),
        Some(existing.len() as u64),
        "六个存在的子项都该被移走：{result}"
    );
}

/// 清单 5.1 是严格三项：`mtimeMs` 为 0 / 缺失都不算「未提供」，一律 `fingerprint-mismatch`。
#[test]
fn zero_or_missing_mtime_is_fingerprint_mismatch() {
    let _guard = lock_snapshot();
    let sandbox = Sandbox::new("mtime-strict");
    sandbox.make_db(&[("s1", None)]);
    sandbox.write_session_assets("s1");

    let body = sandbox.data_root.join("projects/ws/s1.jsonl");
    let index = sandbox.data_root.join("artifact-index/s1.json");
    let history = sandbox.data_root.join("file-history/s1");

    // 1. bytes/files 正确但 mtimeMs=0 → 拒绝（0 不是哨兵）。
    let mut zero_mtime = super::fixture::fingerprinted(&body, "body");
    zero_mtime["mtimeMs"] = json!(0);
    // 2. mtimeMs 整个缺失 → 同样拒绝。
    let mut no_mtime = super::fixture::fingerprinted(&index, "artifact-index");
    no_mtime.as_object_mut().expect("对象").remove("mtimeMs");
    // 3. mtime 有值但不符 → 拒绝。
    let mut stale_mtime = super::fixture::fingerprinted(&history, "file-history");
    let real_mtime = stale_mtime["mtimeMs"].as_i64().expect("mtime");
    stale_mtime["mtimeMs"] = json!(real_mtime - 60_000);
    // 4. 三项全对 → 唯一被接受的项（反证前面的拒绝不是「全部拒绝」）。
    let ok = super::fixture::fingerprinted(&index, "artifact-index");

    let result = sandbox
        .session_clean(
            Value::Array(vec![paths_target(
                "s1",
                vec![zero_mtime, no_mtime, stale_mtime, ok],
                false,
                None,
            )]),
            false,
        )
        .expect("执行成功");

    let skipped = result["skipped"].as_array().expect("skipped");
    assert_eq!(skipped.len(), 3, "{result}");
    for item in skipped {
        assert_eq!(item["reason"], "fingerprint-mismatch", "{skipped:?}");
    }
    assert!(body.exists(), "mtimeMs=0 不得被当成「未提供」放行");
    assert!(history.exists(), "mtime 不符的目录不得移动");
    assert!(!index.exists(), "三项全对的索引必须照删");
    assert_eq!(result["moved"].as_u64(), Some(1), "{result}");
}

#[test]
fn orphan_target_moves_files_without_deleting_any_row() {
    let _guard = lock_snapshot();
    let sandbox = Sandbox::new("orphan-target");
    sandbox.make_db(&[]);
    sandbox.write_session_assets("orphan1");

    let payload = super::super::sessions_payload(&sandbox.roots, WbVariant::Cn, &sandbox.data_root);
    let bundle = bundle_of(&payload, "orphan1");
    assert_eq!(bundle["rowStatus"], "none");
    assert_eq!(bundle["rowGuard"]["deletedAt"].as_i64(), Some(0));

    // 前端对孤儿行也发 deleteRow:true（没有行可删，但要删残留文件）。
    let target = target_from_bundle(bundle, true);
    let result = sandbox
        .session_clean(Value::Array(vec![target]), false)
        .expect("执行成功");

    assert_eq!(result["deletedRows"].as_u64(), Some(0), "{result}");
    assert!(
        result["moved"].as_u64().unwrap_or(0) > 0,
        "孤儿行的残留文件必须照删：{result}"
    );
    assert_eq!(result["movedSessionIds"], json!(["orphan1"]), "{result}");
    assert!(
        result["sessionIds"].as_array().unwrap().is_empty(),
        "{result}"
    );
    // 行不存在只记一条 skipped，不影响文件处理。
    let skipped = result["skipped"].as_array().expect("skipped");
    assert_eq!(skipped.len(), 1, "{skipped:?}");
    assert_eq!(skipped[0]["reason"], "row-not-found");
    assert!(!sandbox.data_root.join("projects/ws/orphan1.jsonl").exists());
    assert!(
        super::fixture::list_backup_dbs(&sandbox.roots).is_empty(),
        "没有可删的行时不得产生备份"
    );
}

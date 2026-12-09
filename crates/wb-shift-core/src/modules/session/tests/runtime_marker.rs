// ---------------------------------------------------------------------------
// ISS-06 运行标记接线：成功路径清理标记 / 崩溃模拟保留标记 / begin 失败不中断业务
// ---------------------------------------------------------------------------

use crate::modules::runtime_marker::{self, marker_file_at, take_unclean};

/// 复制成功路径：守卫 `finish` 后标记文件不存在，再次读取不得判定异常退出。
#[test]
fn copy_success_finish_removes_runtime_marker() {
    let env = ready_env("marker-copy");
    let report = copy(&env, "uid-b", &["sess-1"]);
    assert!(report.get("errors").is_none(), "{report}");

    let marker = marker_file_at(&env.root);
    assert!(!marker.exists(), "复制成功后运行标记必须删除");
    let unclean = take_unclean(Some(env.root.as_path())).expect("读取运行标记");
    assert!(unclean.is_none(), "正常结束后不得判定异常退出");
}

/// 同步成功路径：守卫 `finish` 后标记文件不存在。
#[test]
fn sync_success_finish_removes_runtime_marker() {
    let env = ready_env("marker-sync");
    let (group_id, token, _target_id) = fast_forward_scene(&env);
    let report = sync(
        &env,
        "uid-b",
        &[selection(&group_id, &token, SyncMode::FastForward)],
    );
    assert!(report["errors"].as_array().unwrap().is_empty(), "{report}");
    assert_eq!(report["synced"].as_array().unwrap().len(), 1, "{report}");

    let marker = marker_file_at(&env.root);
    assert!(!marker.exists(), "同步成功后运行标记必须删除");
}

/// 只 `begin` 不 `finish`（模拟进程被连带结束 / OOM 退出）：`take_unclean` 返回操作名。
#[test]
fn retained_marker_is_reported_as_unclean_exit() {
    let env = ready_env("marker-crash");
    runtime_marker::begin(
        "同步会话",
        Some("acc-2"),
        &["sess-9".to_string()],
        None,
        Some(env.root.as_path()),
    )
    .expect("begin 写入标记");

    let unclean = take_unclean(Some(env.root.as_path()))
        .expect("读取运行标记")
        .expect("崩溃模拟必须返回异常退出记录");
    assert_eq!(unclean.operation, "同步会话");
    assert!(unclean.started_at > 0, "开始时间必须有效");

    // 标记已被消费：第二次读取不得重复提示。
    let again = take_unclean(Some(env.root.as_path())).expect("二次读取");
    assert!(again.is_none());
}

/// begin 失败（目录不可写）不得让业务失败：错误只被守卫记日志，构造 / 析构守卫不 panic，
/// `finish` 幂等且盘上不留标记。
#[test]
fn begin_marker_failure_does_not_fail_business() {
    let env = ready_env("marker-begin-fail");

    // home 指向一个文件路径：`create_dir_all` 必然失败，模拟目录不可写。
    let file_home = env.root.join("not-a-dir");
    std::fs::write(&file_home, "x").expect("写入占位文件");
    let result = runtime_marker::begin(
        "复制会话",
        Some("acc-1"),
        &["sess-1".to_string()],
        None,
        Some(file_home.as_path()),
    );
    assert!(result.is_err(), "目录不可写时 begin 必须返回 Err");

    // 守卫吞掉错误后业务照常：不返回 `Result`、不 panic；Drop 清理同样只记日志。
    let marker = OperationMarker::begin(
        "复制会话",
        Some("acc-1"),
        &["sess-1".to_string()],
        Some(env.root.as_path()),
    );
    drop(marker);
    assert!(
        !marker_file_at(&env.root).exists(),
        "begin 失败后盘上不得留下标记"
    );
}

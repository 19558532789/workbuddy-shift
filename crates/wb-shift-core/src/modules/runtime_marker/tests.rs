//! ISS-06 运行标记单测：生命周期、崩溃模拟、异常退出横幅数据、高风险文案断言。

use super::*;
use std::path::Path;

struct Sandbox {
    root: std::path::PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "wb-shift-runtime-marker-{tag}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&root).expect("创建沙箱目录");
        Self { root }
    }

    fn home(&self) -> Option<&Path> {
        Some(self.root.as_path())
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn begin_writes_marker_and_finish_removes_it() {
    let sandbox = Sandbox::new("lifecycle");
    let sessions = vec!["session-1".to_string(), "session-2".to_string()];

    begin(
        "复制会话",
        Some("account-anon-1"),
        &sessions,
        Some("build-abc"),
        sandbox.home(),
    )
    .expect("begin 写入标记");

    let marker = marker_file_at(&sandbox.root);
    assert!(marker.exists(), "begin 后标记文件必须存在");

    finish(sandbox.home()).expect("finish 删除标记");
    assert!(!marker.exists(), "finish 后标记文件必须不存在");

    let unclean = take_unclean(sandbox.home()).expect("读取异常标记");
    assert!(unclean.is_none(), "正常结束后不得判定异常退出");
}

#[test]
fn crash_simulation_returns_unclean_exit_with_operation() {
    let sandbox = Sandbox::new("crash");

    begin(
        "同步会话",
        Some("account-anon-2"),
        &["session-9".to_string()],
        None,
        sandbox.home(),
    )
    .expect("begin 写入标记");

    // 只 begin 不 finish：模拟进程被连带结束 / OOM 退出。
    let unclean = take_unclean(sandbox.home())
        .expect("读取异常标记")
        .expect("崩溃模拟必须返回异常退出记录");

    assert_eq!(unclean.operation, "同步会话");
    assert!(unclean.started_at > 0, "开始时间必须有效");
    assert_eq!(unclean.suggestion, MarkerNextStep::RetryOperation);
    assert_eq!(
        UncleanExit::next_steps(),
        [MarkerNextStep::ViewLogs, MarkerNextStep::RetryOperation]
    );

    // 标记已被消费：第二次读取不得重复提示。
    let again = take_unclean(sandbox.home()).expect("二次读取");
    assert!(again.is_none());
}

#[test]
fn marker_round_trip_preserves_fields() {
    let sandbox = Sandbox::new("roundtrip");
    let sessions = vec!["session-a".to_string(), "session-b".to_string()];

    begin(
        "切换账号",
        Some("account-anon-3"),
        &sessions,
        Some("build-def"),
        sandbox.home(),
    )
    .expect("begin 写入标记");

    let unclean = take_unclean(sandbox.home())
        .expect("读取异常标记")
        .expect("必须返回异常退出记录");
    assert_eq!(unclean.operation, "切换账号");
}

#[test]
fn corrupted_marker_falls_back_without_panic() {
    let sandbox = Sandbox::new("corrupt");
    let marker = marker_file_at(&sandbox.root);
    std::fs::create_dir_all(marker.parent().expect("标记目录")).expect("创建目录");
    std::fs::write(&marker, "{不是合法 JSON").expect("写入损坏标记");

    let unclean = take_unclean(sandbox.home())
        .expect("读取损坏标记")
        .expect("损坏标记必须兜底为异常退出");
    assert_eq!(unclean.operation, "未知操作");
    assert_eq!(unclean.started_at, 0);

    let again = take_unclean(sandbox.home()).expect("二次读取");
    assert!(again.is_none());
}

#[test]
fn high_risk_text_constants_contain_required_sentences() {
    assert!(LARGE_TRANSFER_RISK_LARGE.contains(ASSERT_LARGE_TEMP_FILE_MARKER));
    assert!(LARGE_TRANSFER_RISK_VERY_LARGE.contains(ASSERT_OOM_EXIT_MARKER));

    assert!(LARGE_TRANSFER_RISK_LARGE.contains("内存"));
    assert!(LARGE_TRANSFER_RISK_VERY_LARGE.contains("未写入的副本不会保留"));
    assert!(SWITCH_SELF_CHECK_JOB_NOTICE.contains("Job"));
    assert!(SWITCH_SELF_CHECK_JOB_NOTICE.contains("以独立进程重启"));
    assert!(CLOSE_CLIENT_UNSAVED_NOTICE.contains("未保存的内容会丢失"));
}

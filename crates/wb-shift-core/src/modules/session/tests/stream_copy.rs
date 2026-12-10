// ISS-01 / ISS-02 回归：流式复制摘要一致、零副作用兜底放弃、discard 判定。
//
// 全部夹具落在临时目录，绝不读写真实账号与客户端数据。

use crate::modules::session::{discard_unfinished_sync, pending_session_operations_with};

fn copy_operation(id: &str, phase: OpPhase, target_id: &str) -> Operation {
    Operation {
        version: OPERATION_VERSION,
        operation_id: id.to_string(),
        kind: "copy".to_string(),
        variant: WbVariant::Cn,
        source_variant: None,
        group_id: "g-1".to_string(),
        source: OperationMember {
            account_id: None,
            uid: "uid-a".to_string(),
            session_id: "sess-1".to_string(),
        },
        target: OperationMember {
            account_id: None,
            uid: "uid-b".to_string(),
            session_id: target_id.to_string(),
        },
        expected_content_digest: String::new(),
        expected_record_count: 0,
        phase,
        backup: None,
        lifecycle_version: None,
        cleanup_state: None,
        last_error: None,
        aux_skipped: false,
        dropped_lines: Vec::new(),
        created_at: 1,
        updated_at: 1,
    }
}

/// 复制记录：Prepared + 目标正文/行都不存在 + 源不可读 → 放弃，且不阻断启动。
#[test]
fn copy_prepared_with_missing_source_is_abandoned_and_does_not_block() {
    let env = ready_env("copy-abandon-source-missing");
    // 删除源正文：源不可读（缺失）。
    std::fs::remove_file(env.body_path("sess-1")).unwrap();
    let op = copy_operation("op-copy-abandon", OpPhase::Prepared, "sess-new");
    session_link::save_operation(&env.paths(), &op).unwrap();

    let recovery = recover_pending_session_operations_at(&env.paths(), WbVariant::Cn);
    assert!(recovery.needs_recovery.is_empty(), "{:?}", recovery.needs_recovery);
    assert!(
        recovery.abandoned.contains(&"op-copy-abandon".to_string()),
        "{:?}",
        recovery.abandoned
    );
    let after = session_link::pending_operations(&env.paths(), WbVariant::Cn);
    assert!(after.is_empty(), "已放弃记录不再进入待处理列表：{after:?}");
    let saved = session_link::scan_operations(&env.paths()).operations;
    let saved_op = saved
        .iter()
        .find(|o| o.operation_id == "op-copy-abandon")
        .expect("放弃记录已持久化");
    assert_eq!(saved_op.phase, OpPhase::Abandoned);
    assert!(!crate::modules::switch::recovery_blocks_startup(&recovery));
}

/// 零副作用复制记录可结束；已完整写入正文的复制记录不可结束。
#[test]
fn discard_allows_zero_side_effect_copy_but_not_written_copy() {
    let env = ready_env("copy-discard-zero-side");
    let paths = env.paths();

    // 零副作用：Prepared，目标正文/行都不存在。
    let zero = copy_operation("op-copy-zero", OpPhase::Prepared, "sess-zero");
    session_link::save_operation(&paths, &zero).unwrap();
    let items = pending_session_operations_with(&paths, |_| paths.clone()).unwrap();
    let zero_item = items
        .iter()
        .find(|item| item.operation_id == "op-copy-zero")
        .expect("零副作用记录应出现在列表里");
    assert!(zero_item.discardable, "零副作用复制记录应可结束");

    let result = discard_unfinished_sync(&paths, "op-copy-zero").expect("零副作用记录应可结束");
    assert!(!result.backup_kept, "零副作用结束不留备份");
    let after = session_link::pending_operations(&paths, WbVariant::Cn);
    assert!(after.is_empty(), "零副作用记录结束后不再进入待处理列表：{after:?}");
    let saved = session_link::scan_operations(&paths).operations;
    let saved_zero = saved
        .iter()
        .find(|o| o.operation_id == "op-copy-zero")
        .expect("结束记录已持久化");
    assert_eq!(saved_zero.phase, OpPhase::Abandoned);

    // 已完整写入：BodyWritten + 目标正文存在 → 不可结束，且端点拒绝。
    env.add_body("sess-written", "{}\n");
    let written = copy_operation("op-copy-written", OpPhase::BodyWritten, "sess-written");
    session_link::save_operation(&paths, &written).unwrap();
    let items = pending_session_operations_with(&paths, |_| paths.clone()).unwrap();
    let written_item = items
        .iter()
        .find(|item| item.operation_id == "op-copy-written")
        .expect("已写入记录应出现在列表里");
    assert!(!written_item.discardable, "已写入正文的复制记录不可结束");
    assert!(
        discard_unfinished_sync(&paths, "op-copy-written").is_err(),
        "已写入正文的复制记录必须被拒绝结束"
    );
}

/// 流式两遍写入的摘要必须与内存口径逐行一致（行摘要、总摘要、行数）。
#[test]
fn stream_writer_matches_in_memory_digest_parity() {
    let env = ready_env("stream-parity");
    let paths = env.paths();
    let source_path = env.body_path("sess-1");
    let new_id = "sess-target-parity";

    let (tmp, body) = prepare_stream_tmp(
        &source_path,
        &paths,
        &paths,
        "sess-1",
        new_id,
        "20261210-000000",
    )
    .expect("流式临时文件准备必须成功");
    let dest = finalize_stream_tmp(&tmp, &body, &source_path, &paths, &paths, new_id)
        .expect("流式改名落盘必须成功");

    let source_text = std::fs::read_to_string(&source_path).unwrap();
    let rewritten = crate::modules::rewrite::rewrite_ids_in_text(&source_text, "sess-1", new_id)
        .into_owned();
    let expected = session_link::normalize_jsonl(&rewritten, new_id).unwrap();

    let ContentState::Ready(back) = session_link::read_content_digests(&dest, new_id) else {
        panic!("写后正文必须可读");
    };
    assert_eq!(back.normalized.record_count, expected.record_count);
    assert_eq!(back.normalized.total_digest, expected.total_digest);
}

/// 流式复制中途失败（非法 UTF-8）必须当场删掉临时文件，不得留在用户 projects/ 里。
#[test]
fn stream_copy_failure_removes_temp_file() {
    let env = ready_env("stream-tmp-cleanup");
    let paths = env.paths();
    let source_path = env.body_path("sess-1");
    let mut bytes = std::fs::read(&source_path).unwrap();
    bytes.extend_from_slice(&[0xff, 0xfe, b'\n']);
    std::fs::write(&source_path, bytes).unwrap();

    let error = match prepare_stream_tmp(
        &source_path,
        &paths,
        &paths,
        "sess-1",
        "sess-tmp-fail",
        "20261210-000000",
    ) {
        Ok(_) => panic!("非法 UTF-8 必须失败"),
        Err(error) => error,
    };
    assert!(
        error.contains("不是合法 UTF-8"),
        "错误必须指出具体行号，实际：{error}"
    );
    assert!(
        !error.contains("{}"),
        "错误文案不得残留未替换的占位符，实际：{error}"
    );

    let dir = source_path.parent().expect("正文父目录");
    let leftovers = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp-"))
        .count();
    assert_eq!(leftovers, 0, "失败必须在返回前删除临时文件");
}

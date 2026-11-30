// -----------------------------------------------------------------------
// 「显式跳过坏行」的记账（T1d 第 4 条）
// -----------------------------------------------------------------------

/// 一次真实跳过用的正文：第 2 行不是合法 JSON，跳过后只剩两条记录。
fn operation_log_body_with_bad_middle_line() -> String {
    format!(
        "{}\n{}\n{}\n",
        r#"{"type":"user","sessionId":"sess-1","text":"一"}"#,
        "  \"text\": \"残行\"",
        r#"{"type":"assistant","sessionId":"sess-1","text":"三"}"#,
    )
}

/// 发生跳过时，落盘的操作记录里能读到行号与字节数。
///
/// 这里走真实链路：修复层真的跳过了一行 → 记账进 `Operation.droppedLines` →
/// `save_operation` 落盘 → `scan_operations` 读回。**只增键**，既有键一个字都没改。
#[test]
fn operation_log_records_dropped_lines_when_skip_happened() {
    let dir = TempDir::new("op-dropped");
    let paths = temp_paths(&dir);
    let body = operation_log_body_with_bad_middle_line();
    let repair = repair_jsonl_for_copy_with(&body, "sess-1", true)
        .expect("确认跳过后应能修好")
        .expect("有坏行就该有修复结果");
    let mut op = operation("op-dropped", OpPhase::Completed, "uid-b", "s1");
    op.dropped_lines = repair.dropped_lines.clone();
    save_operation(&paths, &op).unwrap();

    let scanned = scan_operations(&paths);
    assert!(scanned.problems.is_empty(), "{:?}", scanned.problems);
    let stored = scanned
        .operations
        .iter()
        .find(|item| item.operation_id == "op-dropped")
        .expect("刚写下的操作记录应能读回");
    assert_eq!(stored.dropped_lines.len(), 1);
    assert_eq!(stored.dropped_lines[0].line, 2);
    assert_eq!(
        stored.dropped_lines[0].bytes,
        "  \"text\": \"残行\"".len(),
        "记账的字节数必须是那一行的字节数"
    );
    assert!(
        !stored.dropped_lines[0].excerpt.is_empty(),
        "摘要要能让人认出是哪一行"
    );

    // 落盘 JSON 用 camelCase 的可选键，既有键名不变。
    let raw = std::fs::read_to_string(paths.operations_dir().join("op-dropped.json")).unwrap();
    assert!(raw.contains("\"droppedLines\""), "{raw}");
    assert!(raw.contains("\"expectedContentDigest\""), "{raw}");
    assert!(raw.contains("\"auxSkipped\""), "{raw}");
}

/// 没有发生跳过时不写这个键：正常复制的记录体积与改造前一致。
#[test]
fn operation_log_omits_dropped_lines_when_nothing_skipped() {
    let dir = TempDir::new("op-no-dropped");
    let paths = temp_paths(&dir);
    save_operation(
        &paths,
        &operation("op-clean", OpPhase::Completed, "uid-b", "s1"),
    )
    .unwrap();
    let raw = std::fs::read_to_string(paths.operations_dir().join("op-clean.json")).unwrap();
    assert!(!raw.contains("droppedLines"), "{raw}");
}

/// 旧记录（不含新键）反序列化仍然成功、字段为空：零迁移。
#[test]
fn operation_log_reads_legacy_record_without_dropped_lines() {
    // T1d 之前真实的记录形状：没有 droppedLines。
    let legacy = r#"{
      "version": 1,
      "operationId": "op-legacy",
      "kind": "copy",
      "variant": "cn",
      "groupId": "g-legacy",
      "source": { "accountId": null, "uid": "uid-a", "sessionId": "sess-1" },
      "target": { "accountId": null, "uid": "uid-b", "sessionId": "sess-2" },
      "expectedContentDigest": "digest",
      "expectedRecordCount": 2,
      "phase": "completed",
      "backup": null,
      "lifecycleVersion": 1,
      "cleanupState": null,
      "lastError": null,
      "auxSkipped": false,
      "createdAt": 1,
      "updatedAt": 2
    }"#;
    let parsed: Operation = serde_json::from_str(legacy).expect("旧记录必须仍能反序列化");
    assert_eq!(parsed.operation_id, "op-legacy");
    assert!(parsed.dropped_lines.is_empty(), "旧记录按「没有跳过」读");
    assert_eq!(parsed.phase, OpPhase::Completed);
    assert!(!parsed.aux_skipped);
}

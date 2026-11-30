// 显式跳过中间坏行（T1d）的用例。
//
// 红线只有两条，用例就钉这两条：
// 1. 默认 fail-closed —— 没确认就绝不丢行（拒绝时仍给出「第 N 行」的可操作诊断）；
// 2. 确认之后**逐行记账** —— 行号、字节数、脱敏摘要都要能回来，且修复后的文本必须
//    重新通过严格校验，基线按修复后文本算（否则下次同步会把修复误判成内容变更）。

/// 中间一行不是合法 JSON（issue #45 的真实形态：`expected value`）。
fn body_with_bad_middle_line() -> String {
    format!(
        "{}\n{}\n{}\n",
        r#"{"type":"user","sessionId":"sess-1","text":"第一"}"#,
        "  \"text\": \"残行\"",
        r#"{"type":"assistant","sessionId":"sess-1","text":"第三"}"#,
    )
}

/// 第 2 行的字节数（`DroppedLine.bytes` 的口径：UTF-8 字节数，不是字符数）。
fn second_line_bytes() -> usize {
    "  \"text\": \"残行\"".len()
}

/// 默认路径：修不出来就拒绝，并且诊断指到第 2 行。
#[test]
fn drop_defaults_to_deny_with_actionable_line() {
    let text = body_with_bad_middle_line();
    let error = repair_jsonl_for_copy(&text, "sess-1").expect_err("默认必须拒绝");
    assert!(error.contains("第 2 行"), "诊断必须指到坏行: {error}");
    // 严格校验口径同样不变（写路径的判定不因新增策略而放松）。
    assert!(normalize_jsonl(&text, "sess-1").is_err());
}

/// 用户确认之后：整行丢弃并记账（行号 / 字节数 / 脱敏摘要），记录数正确。
#[test]
fn drop_reports_line_bytes_and_excerpt() {
    let text = body_with_bad_middle_line();
    let repair = repair_jsonl_for_copy_with(&text, "sess-1", true)
        .expect("确认跳过之后应能修好")
        .expect("有坏行就该有修复结果");
    assert_eq!(repair.dropped_lines.len(), 1);
    let dropped = &repair.dropped_lines[0];
    assert_eq!(dropped.line, 2, "行号必须是用户编辑器里看到的那一行");
    assert_eq!(dropped.bytes, second_line_bytes(), "报告里的字节数必须准确");
    assert!(
        dropped.excerpt.contains("残行"),
        "摘要是给用户认行的，不能是空的: {dropped:?}"
    );
    // 修复后的正文必须重新通过严格校验，且只剩两条记录。
    let normalized = normalize_jsonl(&repair.text, "sess-1").unwrap();
    assert_eq!(normalized.record_count, 2);
    assert!(!repair.text.contains("残行"), "被跳过的行不应留在副本里");
}

/// 摘要必须脱敏：控制字符转义，绝不把裸字节带进日志 / 报告。
#[test]
fn drop_excerpt_escapes_control_characters() {
    let text = format!(
        "{}\n{}\n{}\n",
        r#"{"type":"user","sessionId":"sess-1","text":"一"}"#,
        "  \"text\": \"\\u0007残行\\t\"\u{7}",
        r#"{"type":"assistant","sessionId":"sess-1","text":"三"}"#,
    );
    let repair = repair_jsonl_for_copy_with(&text, "sess-1", true)
        .expect("应能修好")
        .expect("有坏行就该有修复结果");
    let excerpt = &repair.dropped_lines[0].excerpt;
    assert!(
        !excerpt.contains('\u{7}'),
        "裸控制字符不得出现在摘要里: {excerpt:?}"
    );
    assert!(excerpt.contains("\\u{7}") || excerpt.contains("残行"), "{excerpt:?}");
}

/// `AllowDrop` 策略：读出来的快照带 `repairs.dropped`，摘要按**修复后文本**计算。
#[test]
fn allow_drop_policy_produces_repaired_snapshot() {
    let dir = TempDir::new("allow_drop");
    let path = dir.path().join("sess-1.jsonl");
    let text = body_with_bad_middle_line();
    std::fs::write(&path, text.as_bytes()).unwrap();

    let (state, diagnostic) = read_content_snapshot_diag(&path, "sess-1", ReadPolicy::AllowDrop);
    let ContentState::Ready(snapshot) = state else {
        panic!("确认跳过后应可读: {state:?} / {diagnostic:?}");
    };
    assert_eq!(snapshot.normalized.record_count, 2);
    assert_eq!(snapshot.repairs.dropped_count(), 1);
    assert_eq!(snapshot.repairs.dropped[0].line, 2);
    assert_eq!(snapshot.repairs.dropped[0].bytes, second_line_bytes());
    // 基线口径：`full_digest` 必须覆盖**修复后**的字节（与 `snapshot.text` 同源），
    // 否则下次同步会把这次的修复当成「内容变了」。
    assert_eq!(snapshot.full_digest, full_digest_of(snapshot.text.as_bytes()));
    assert!(!snapshot.text.contains("残行"));
    // 严格口径对同一份文件仍然判不可验证（fail-closed 不受影响）。
    let (strict, strict_diagnostic) =
        read_content_snapshot_diag(&path, "sess-1", ReadPolicy::Strict);
    assert!(matches!(strict, ContentState::Unavailable(_)));
    assert_eq!(strict_diagnostic.map(|d| d.line), Some(2));
}

/// `for_drop` 是唯一的「确认 → 策略」映射：默认必须是 `Strict`。
#[test]
fn drop_policy_defaults_to_strict() {
    assert_eq!(ReadPolicy::for_drop(false), ReadPolicy::Strict);
    assert!(!ReadPolicy::for_drop(false).allows_drop());
    assert_eq!(ReadPolicy::for_drop(true), ReadPolicy::AllowDrop);
    assert!(ReadPolicy::for_drop(true).allows_drop());
}

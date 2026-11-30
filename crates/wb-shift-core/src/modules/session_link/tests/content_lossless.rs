// `Lossless` 策略（跨行 JSON 无损合并）的用例。
//
// 这组用例钉的是**判据本身**，不是排版细节：合并必须是无损的（字节等值、记录数正确），
// 不能把两条相邻记录缝成一条，也不能把「写完但不合法」的残行当成「没写完」自动补齐。
// issue #45 的真实形态（`expected value`）恰恰属于后者——它必须留给显式跳过（T1d）。

/// 合法 JSONL：一个字都不改，也不产生任何合并段。
#[test]
fn lossless_leaves_valid_jsonl_byte_identical() {
    let text = sample_body("sess-1");
    let (joined, merged) = rejoin_wrapped_lines(&text, "sess-1");
    assert_eq!(joined, text, "合法正文必须逐字节不变");
    assert!(merged.is_empty(), "没有坏行就不该有合并段: {merged:?}");
    // 严格口径与无损口径的记录数一致（无损 = 没有多做任何事）。
    let strict = read_content_snapshot_diag(std::path::Path::new("x"), "sess-1", ReadPolicy::Strict);
    assert!(matches!(strict.0, ContentState::Missing), "文件不存在时仍是 Missing");
    let normalized = normalize_jsonl(&text, "sess-1").unwrap();
    assert_eq!(normalized.record_count, 2);
}

/// pretty-printed 对象跨 3 行写入：合并成 1 条，内容逐字节等值。
#[test]
fn lossless_rejoins_pretty_printed_record_written_as_three_lines() {
    // 真实形态：一条记录被 pretty-print 成多行写进 .jsonl（行尾仍是 \n）。
    let text = concat!(
        "{\n",
        "  \"type\": \"message\",\n",
        "  \"sessionId\": \"sess-1\", \"text\": \"跨行写入的一条记录\"}\n",
    );
    let (joined, merged) = rejoin_wrapped_lines(text, "sess-1");
    assert_eq!(merged, vec![MergedSpan { line: 1, lines: 3 }]);
    // 无损的含义：合并后是**一行**，且解析出来的 JSON 值与原三行完全一致
    // （只差行间那些被换成空格的换行，记录内容一个字节不少）。
    assert_eq!(joined.lines().count(), 1, "合并后必须是单行: {joined:?}");
    let merged_value: serde_json::Value =
        serde_json::from_str(joined.trim_end()).expect("合并后应可解析");
    let original_value: serde_json::Value = serde_json::from_str(text).expect("原三行应可解析");
    assert_eq!(merged_value, original_value, "记录内容必须逐字段等值");
    // 每一行的原始内容都还在（顺序不变、字符一个不删）。
    for line in text.lines() {
        assert!(joined.contains(line.trim()), "丢了原始行内容: {line:?}");
    }
    let normalized = normalize_jsonl(&joined, "sess-1").unwrap();
    assert_eq!(normalized.record_count, 1, "三行应该还原成 1 条记录");

    // 通过策略入口：Lossless 读得出来，并且记账「合并了 1 处」。
    let dir = TempDir::new("lossless_rejoin");
    let path = dir.path().join("sess-1.jsonl");
    std::fs::write(&path, text).unwrap();
    let (state, diagnostic) = read_content_snapshot_diag(&path, "sess-1", ReadPolicy::Lossless);
    let ContentState::Ready(snapshot) = state else {
        panic!("Lossless 应该读得出来: {state:?} / {diagnostic:?}");
    };
    assert_eq!(snapshot.normalized.record_count, 1);
    assert_eq!(snapshot.repairs.merged_count(), 1);
    assert_eq!(snapshot.repairs.dropped_count(), 0);
    // 严格口径**不变**：写路径仍然拒绝这份正文（fail-closed 不受展示口径影响）。
    let (strict, strict_diagnostic) =
        read_content_snapshot_diag(&path, "sess-1", ReadPolicy::Strict);
    assert!(matches!(strict, ContentState::Unavailable(_)));
    assert_eq!(strict_diagnostic.map(|d| d.line), Some(1));
}

/// 两条正常记录相邻：绝不能合并（错缝一次就是丢一条记录）。
#[test]
fn lossless_does_not_merge_adjacent_valid_records() {
    let text = sample_body("sess-1");
    let (joined, merged) = rejoin_wrapped_lines(&text, "sess-1");
    assert!(merged.is_empty(), "两条合法记录之间没有可合并的段");
    assert_eq!(normalize_jsonl(&joined, "sess-1").unwrap().record_count, 2);

    // 反向确认：即使把第一条写成「末行截断」形态，也不会跨到第二条上。
    let truncated = "{\"type\":\"user\",\"sessionId\":\"sess-1\"\n{\"type\":\"assistant\",\"sessionId\":\"sess-1\"}\n";
    let (joined, merged) = rejoin_wrapped_lines(truncated, "sess-1");
    assert!(merged.is_empty(), "拼接两条不同记录会伪造内容: {merged:?}");
    assert_eq!(joined, truncated);
}

/// 一行两条粘连：仍走既有的 `Glued` 分支，不会被跨行合并「重复处理」。
#[test]
fn lossless_leaves_glued_line_to_existing_repair() {
    let text = concat!(
        "{\"type\":\"user\",\"sessionId\":\"sess-1\",\"text\":\"一\"}",
        "{\"type\":\"assistant\",\"sessionId\":\"sess-1\",\"text\":\"二\"}\n",
    );
    let (joined, merged) = rejoin_wrapped_lines(text, "sess-1");
    assert!(merged.is_empty(), "粘连是拆行不是合并: {merged:?}");
    assert_eq!(joined, text);
    // 既有修复仍然识别得出这一行是两条记录。
    let repair = repair_jsonl_for_copy(text, "sess-1").unwrap().unwrap();
    assert_eq!(repair.split_lines, vec![(1, 2)]);
    assert_eq!(normalize_jsonl(&repair.text, "sess-1").unwrap().record_count, 2);
}

/// `expected value` 类残行不自动合并：它不是「没写完」，猜不出原样。
#[test]
fn lossless_never_merges_expected_value_lines() {
    let text = "{\"type\":\"user\",\"sessionId\":\"sess-1\"}\n  \"text\": \"残行\"\n";
    let (joined, merged) = rejoin_wrapped_lines(text, "sess-1");
    assert!(merged.is_empty(), "expected value 不是 EOF 类错误: {merged:?}");
    assert_eq!(joined, text);
    // 严格口径仍然拒绝，诊断指到第 2 行（用户去改的就是那一行）。
    let dir = TempDir::new("lossless_expected_value");
    let path = dir.path().join("sess-1.jsonl");
    std::fs::write(&path, text).unwrap();
    let (state, diagnostic) = read_content_snapshot_diag(&path, "sess-1", ReadPolicy::Lossless);
    assert!(matches!(state, ContentState::Unavailable(_)));
    assert_eq!(diagnostic.map(|d| d.line), Some(2));
}

/// 累积超过上限（8 行）不合并：病态拼接会把大半篇正文吞成一条。
#[test]
fn lossless_gives_up_beyond_line_limit() {
    let mut text = String::from("{\n");
    for index in 0..20 {
        text.push_str(&format!("  \"k{index}\": {index},\n"));
    }
    text.push_str("}\n");
    let (_, merged) = rejoin_wrapped_lines(&text, "sess-1");
    assert!(merged.is_empty(), "超过 8 行不合并: {merged:?}");
}

/// 记录里的 sessionId 与文件主导 id 不一致：不合并（那是别的会话的记录）。
#[test]
fn lossless_refuses_record_of_another_session() {
    let text = concat!(
        "{\n",
        "  \"type\": \"message\",\n",
        "  \"sessionId\": \"other-session\", \"text\": \"别人的记录\"}\n",
    );
    let (_, merged) = rejoin_wrapped_lines(text, "sess-1");
    assert!(merged.is_empty(), "跨会话缝合比读不出来更危险: {merged:?}");
}

/// 合并后的行号必须映射回**原始文件**的行号（诊断要能让用户跳到磁盘上那一行）。
#[test]
fn merged_line_maps_back_to_original_line() {
    // 原始：第 1-3 行被合并 → 合并后第 1 行 = 原始第 1 行；合并后第 3 行 = 原始第 5 行。
    let spans = [MergedSpan { line: 1, lines: 3 }];
    assert_eq!(merged_line_to_original(&spans, 1), 1);
    assert_eq!(merged_line_to_original(&spans, 2), 4);
    assert_eq!(merged_line_to_original(&spans, 3), 5);
    // 没有合并段时是恒等映射。
    assert_eq!(merged_line_to_original(&[], 7), 7);
}

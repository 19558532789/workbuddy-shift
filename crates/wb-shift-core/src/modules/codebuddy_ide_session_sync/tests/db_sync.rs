// 新版会话库同步的两处正文改写（覆盖 / 快进追加）必须**逐行精确等值替换**会话 id，
// 不能整串 `.replace()`——否则用户消息里「包含该 id」的文本会被静默改写。
//
// 这两条用例存在的理由很具体：`plan_one` 要读真实的 `~/.codebuddy` 根（没有注入面），
// 所以 QA 的变异测试（把 Overwrite 与 `tail_after_prefix` **同时**改回 `.replace()`）
// 曾经 1746 条全绿——也就是说本 PR 要修的缺陷，在最危险的两条写入路径上没有测试能发现
// 它回来。`ContentSnapshot` 与 `LinkMember` 都可以直接构造，于是这两个纯函数能单独喂输入。

/// 来源 / 目标会话 id（与 `tests/content.rs` 同形：UUID）。
const SRC_SESSION: &str = "e94de824-372c-4a60-a1aa-b67a59e36f2e";
const DST_SESSION: &str = "11111111-2222-3333-4444-555555555555";

/// 一条记录（`sessionId` 贯穿，与 CLI 正文同形）。
fn record(session_id: &str, text: &str, timestamp: i64) -> String {
    format!(
        r#"{{"type":"message","role":"user","content":[{{"type":"text","text":"{text}"}}],"sessionId":"{session_id}","timestamp":{timestamp}}}"#
    )
}

/// 独立临时目录（调用方负责清理）。
fn db_sync_root(label: &str) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!(
        "wb-shift-db-sync-{label}-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("临时目录");
    root
}

/// 写一份正文并读成 `ContentSnapshot`（走生产同一条读取路径，含完整性校验）。
fn snapshot_of(path: &Path, session_id: &str) -> session_link::ContentSnapshot {
    match session_link::read_content_snapshot(path, session_id) {
        session_link::ContentState::Ready(snapshot) => snapshot,
        other => panic!("正文应当可读：{other:?}"),
    }
}

/// 组装一个只含「会话 id + uid」的成员（这两条用例只用到 `session_id`）。
fn member(session_id: &str) -> session_link::LinkMember {
    session_link::LinkMember {
        member_id: format!("member-{session_id}"),
        account_id: None,
        uid: "uid-placeholder".to_string(),
        session_id: session_id.to_string(),
        variant: None,
        state: MemberState::Active,
        linked_at: 0,
        last_synced_at: None,
    }
}

/// 覆盖同步写入的正文：用户消息里**包含**来源 id 的文本必须逐字保留，
/// 只有「值恰好等于来源 id」的 `sessionId` 字段被换成目标 id。
#[test]
fn overwrite_keeps_user_text_that_merely_mentions_the_session_id() {
    let user_text = format!("见会话 {SRC_SESSION}-backup 与 {SRC_SESSION}x");
    let source = format!(
        "{}\n{}\n",
        record(SRC_SESSION, &user_text, 1_000),
        record(SRC_SESSION, "在的", 2_000)
    );

    let written = overwrite_body_text(&source, SRC_SESSION, DST_SESSION);

    assert!(
        written.contains(&user_text),
        "用户内容里的 id 子串必须逐字保留：{written}"
    );
    assert_eq!(
        written.matches(SRC_SESSION).count(),
        2,
        "只该剩下用户文本里那两处子串：{written}"
    );
    for line in written.lines() {
        let parsed: serde_json::Value = serde_json::from_str(line).expect("每行仍是合法 JSON");
        assert_eq!(
            parsed["sessionId"],
            serde_json::json!(DST_SESSION),
            "字段值必须换成目标 id：{line}"
        );
    }
}

/// 快进追加的记录：同上，只换字段值，用户文本里的 id 子串逐字保留。
///
/// 前缀匹配靠归一化摘要（把**本副本自己的** session id 换成占位符），所以「用户文本里提到
/// 来源 id」只能出现在**追加**的那一行——放在前缀里会让两侧摘要必然不同（保守差异，见
/// `normalize_jsonl` 的口径），那不是本用例要测的东西。
#[test]
fn fast_forward_tail_keeps_user_text_that_merely_mentions_the_session_id() {
    let root = db_sync_root("tail");
    let user_text = format!("见会话 {SRC_SESSION}-backup 与 {SRC_SESSION}x");

    // 目标侧：与来源前两条内容一致，只是 sessionId 是自己的。
    let target_path = root.join("target.jsonl");
    std::fs::write(
        &target_path,
        format!(
            "{}\n{}\n",
            record(DST_SESSION, "你好", 1_000),
            record(DST_SESSION, "在的", 2_000)
        ),
    )
    .expect("写目标正文");

    // 来源侧：前两条相同 + 第三条是「用户贴了本会话 id」的新记录。
    let source_path = root.join("source.jsonl");
    std::fs::write(
        &source_path,
        format!(
            "{}\n{}\n{}\n",
            record(SRC_SESSION, "你好", 1_000),
            record(SRC_SESSION, "在的", 2_000),
            record(SRC_SESSION, &user_text, 3_000)
        ),
    )
    .expect("写来源正文");

    let source = snapshot_of(&source_path, SRC_SESSION);
    let target = snapshot_of(&target_path, DST_SESSION);
    let appended = tail_after_prefix(&source, &target, &member(SRC_SESSION), &member(DST_SESSION))
        .expect("目标内容是来源的严格有序前缀，应当可以快进");

    assert_eq!(appended.len(), 1, "只该追加基线之后那一行：{appended:?}");
    let line = &appended[0];
    assert!(
        line.contains(&user_text),
        "用户内容里的 id 子串必须逐字保留：{line}"
    );
    assert_eq!(
        line.matches(SRC_SESSION).count(),
        2,
        "只该剩下用户文本里那两处子串：{line}"
    );
    let parsed: serde_json::Value = serde_json::from_str(line).expect("追加行仍是合法 JSON");
    assert_eq!(parsed["sessionId"], serde_json::json!(DST_SESSION));

    let _ = std::fs::remove_dir_all(&root);
}

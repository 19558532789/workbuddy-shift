// 比较口径：同级 id 全遮蔽（issue #46 / #49，R10-01b）。
//
// 这一组用例钉住的是**判定口径**而不是某个实现细节：
// 1. 「0.7.1 / 0.7.2 风格脏副本」（正文是新 id，但 `$._meta.baggage` 仍带源 id）必须与来源等价；
// 2. 手抄副本（部分字段改名、`_meta` 仍带源 id、没有配对基线）不得落到 `unknown`；
// 3. 残留 id 已不属于本组任何成员时，只靠 `_meta` 键值归一收敛，且**绝不碰正文**；
// 4. 真分歧（两侧各改一条正文）必须仍然是 `diverge`；
// 5. 没有组上下文（空集合）时比较口径与改造前逐字相同。

/// 三个真实的会话 id 形状（UUID）：真实样本里 `codebuddy.session_id` 就是这种形态。
const SRC_ID: &str = "0a1b2c3d-1111-4aaa-8bbb-0123456789ab";
const COPY_ID: &str = "9f8e7d6c-2222-4ccc-9ddd-abcdef012345";
const THIRD_ID: &str = "5a5a5a5a-3333-4eee-8fff-112233445566";
/// 已经从组里移出的账号的会话 id（不在成员集合内）→ 走 `_meta` 键值兜底。
const GONE_ID: &str = "77777777-4444-4bbb-9ccc-999999999999";

/// 一行真实形态的用户消息：`_meta.baggage` 里带 `codebuddy.session_id=`。
///
/// `record_id` 是行自己的会话 id（`sessionId` 字段），`baggage_id` 是 baggage 里残留的 id
/// ——两者不同就是「0.7.1 精确改写复制之后」的真实形态。
fn baggage_record(record_id: &str, baggage_id: &str, text: &str, timestamp: i64) -> String {
    serde_json::json!({
        "type": "message",
        "role": "user",
        "sessionId": record_id,
        "timestamp": timestamp,
        "content": [{"type": "text", "text": text}],
        "_meta": {
            "traceparent": "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01",
            "baggage": format!(
                "buddyId=,buddyName=,codebuddy.session_id={baggage_id},\
                 codebuddy.conversation_request_id=0123456789abcdef0123456789abcdef"
            )
        }
    })
    .to_string()
}

/// 纯文本行（没有 `_meta`）：用来构造「正文里提到另一个会话 id」的负向/等价用例。
fn plain_record(record_id: &str, text: &str, timestamp: i64) -> String {
    serde_json::json!({
        "type": "message",
        "role": "assistant",
        "sessionId": record_id,
        "timestamp": timestamp,
        "text": text,
    })
    .to_string()
}

/// 由若干行拼成一篇正文（末尾换行，与真实文件一致）。
fn join_lines(lines: &[String]) -> String {
    let mut text = String::new();
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    text
}

/// 用给定遮蔽集合读出快照（判定侧的等价物：`read_content_snapshot_masking` 的纯内存版）。
fn masked_snapshot(text: &str, own_id: &str, ids: &[String]) -> ContentSnapshot {
    let (normalized, latest_at) = normalize_jsonl_masking_with_latest(text, own_id, ids)
        .expect("用例正文必须是逐行合法的 JSONL");
    ContentSnapshot {
        text: text.to_string(),
        full_digest: full_digest_of(text.as_bytes()),
        normalized,
        latest_at,
        list_facts: None,
        repairs: RepairSummary::default(),
    }
}

/// 来源正文：4 条消息，`sessionId` 与 baggage 都是自己的 id。
fn source_body() -> String {
    join_lines(&[
        baggage_record(SRC_ID, SRC_ID, "帮我写一封信", 1_700_000_000_000),
        plain_record(SRC_ID, "好的，先确认语气", 1_700_000_001_000),
        baggage_record(SRC_ID, SRC_ID, "正式一点", 1_700_000_002_000),
        plain_record(SRC_ID, "明白", 1_700_000_003_000),
    ])
}

/// 0.7.1 / 0.7.2 风格脏副本：正文改用副本自己的 id，但 baggage 里的源 id **原样残留**
/// （精确改写碰不到子串，这正是 #46 的载荷形态）。
fn dirty_copy_body() -> String {
    join_lines(&[
        baggage_record(COPY_ID, SRC_ID, "帮我写一封信", 1_700_000_000_000),
        plain_record(COPY_ID, "好的，先确认语气", 1_700_000_001_000),
        baggage_record(COPY_ID, SRC_ID, "正式一点", 1_700_000_002_000),
        plain_record(COPY_ID, "明白", 1_700_000_003_000),
    ])
}

/// 组遮蔽集合（own + 同级全部成员，含历史成员）。
fn group_ids() -> Vec<String> {
    vec![
        SRC_ID.to_string(),
        COPY_ID.to_string(),
        THIRD_ID.to_string(),
    ]
}

/// 验收 1：脏副本续聊 3 条 → `fastForward` 且默认勾选。
///
/// 方向是真实的：用户在**续聊过的那一侧**账号上点同步，目标是还没续聊的原件。
#[test]
fn dirty_copy_with_continuation_fast_forwards() {
    let ids = group_ids();
    // 副本在共同前缀之后追加了 3 条（续聊）——注意副本自己的 id 出现在新行里。
    let mut continued = dirty_copy_body();
    continued.push_str(&join_lines(&[
        plain_record(COPY_ID, "再补一句", 1_700_000_010_000),
        plain_record(COPY_ID, "结尾", 1_700_000_011_000),
        plain_record(COPY_ID, "谢谢", 1_700_000_012_000),
    ]));
    let source = masked_snapshot(&continued, COPY_ID, &ids);
    let target = masked_snapshot(&source_body(), SRC_ID, &ids);

    // 共同前缀逐行摘要必须完全相同（100%），否则 fastForward 从第 3 行就断。
    assert_eq!(
        target.normalized.comparable(),
        &source.normalized.comparable()[..target.normalized.record_count],
        "同级遮蔽后副本的共同前缀必须与来源逐行相同"
    );
    // 存储口径仍然不同：写后核验与基线继续用原始字节摘要，不受比较口径影响。
    assert_ne!(
        source.normalized.line_digests, target.normalized.line_digests,
        "存储口径（line_digests）必须保持原始口径"
    );

    let decision = decide_sync(
        &ContentState::Ready(source),
        &ContentState::Ready(target),
        &BaselineState::Missing,
    );
    assert_eq!(decision.verdict, SyncVerdict::FastForward);
    assert!(decision.default_checked, "快进必须默认勾选");
    assert_eq!(decision.extra_b, 0, "目标不应有独有改动");
}

/// 验收 1 的反面对照：**不带**同级 id 时（改造前的单侧口径）同一份脏副本判分歧 / 无法确认。
///
/// 这条断言把「本卡到底修了什么」钉死：不是放宽了前缀规则，而是补上了 id 集合。
#[test]
fn dirty_copy_without_sibling_ids_still_diverges() {
    let mut continued = dirty_copy_body();
    continued.push_str(&join_lines(&[plain_record(COPY_ID, "再补一句", 1_700_000_010_000)]));
    let source = masked_snapshot(&continued, COPY_ID, &[]);
    let target = masked_snapshot(&source_body(), SRC_ID, &[]);
    let decision = decide_sync(
        &ContentState::Ready(source),
        &ContentState::Ready(target),
        &BaselineState::Missing,
    );
    assert!(
        matches!(
            decision.verdict,
            SyncVerdict::Diverge | SyncVerdict::Unknown
        ),
        "单侧口径下脏副本必须仍然判分歧 / 无法确认（否则说明用例测不到本卡的修复），\
         实际 {:?}",
        decision.verdict
    );
}

/// 验收 2：脏副本不续聊 → `identical`。
#[test]
fn dirty_copy_without_continuation_is_identical() {
    let ids = group_ids();
    let source = masked_snapshot(&source_body(), SRC_ID, &ids);
    let target = masked_snapshot(&dirty_copy_body(), COPY_ID, &ids);
    let decision = decide_sync(
        &ContentState::Ready(source),
        &ContentState::Ready(target),
        &BaselineState::Missing,
    );
    assert_eq!(decision.verdict, SyncVerdict::Identical);
    assert_eq!(decision.extra_a, 0);
    assert_eq!(decision.extra_b, 0);
    assert!(!decision.default_checked, "一致时不需要勾选写入");
}

/// 验收 4：两侧各改一条**真实内容** → 仍然 `diverge`（同级遮蔽不得抹平真分歧）。
///
/// 组里有共同基线（两个成员早就同步过一次），因此判定走到「双方都偏离基线」那条规则。
#[test]
fn sibling_mask_keeps_genuine_divergence() {
    let ids = group_ids();
    let ancestor = join_lines(&[
        baggage_record(SRC_ID, SRC_ID, "帮我写一封信", 1_700_000_000_000),
        plain_record(SRC_ID, "好的，先确认语气", 1_700_000_001_000),
    ]);
    // 来源侧改第 1 条的用户内容。
    let source = masked_snapshot(
        &join_lines(&[
            baggage_record(SRC_ID, SRC_ID, "帮我写一封辞职信", 1_700_000_000_000),
            plain_record(SRC_ID, "好的，先确认语气", 1_700_000_001_000),
        ]),
        SRC_ID,
        &ids,
    );
    // 目标侧改第 2 条的助手内容。
    let target = masked_snapshot(
        &join_lines(&[
            baggage_record(COPY_ID, SRC_ID, "帮我写一封信", 1_700_000_000_000),
            plain_record(COPY_ID, "好的，先确认**收件人**", 1_700_000_001_000),
        ]),
        COPY_ID,
        &ids,
    );
    // 共同基线记的是写入当时的**原始**摘要（存储口径）。
    let ancestor_digests = normalize_jsonl(&ancestor, SRC_ID)
        .expect("合法 JSONL")
        .line_digests;
    let baseline = BaselineState::Ready(BaselineRecord {
        version: 1,
        baseline_ref: "ref".to_string(),
        normalization_version: NORMALIZATION_VERSION,
        created_at: 1,
        record_count: ancestor_digests.len(),
        total_digest: total_digest_of(&ancestor_digests),
        line_digests: ancestor_digests,
    });

    let decision = decide_sync(
        &ContentState::Ready(source),
        &ContentState::Ready(target),
        &baseline,
    );
    assert_eq!(decision.verdict, SyncVerdict::Diverge);
    assert_eq!(decision.common, 0, "两条都被改过，没有共同记录");
}

/// 验收 5：用户正文里提到同组另一个会话 id → 按等价处理（预期写死为 `identical`，且不崩）。
///
/// 这是**已知取舍**：遮蔽后这句话的 id 变成占位符，因此「这里提到的是 A 还是 B」不再可见。
/// 判定上等价、不写正文、不丢数据；用例把它固定下来，避免日后被当成新 bug 反复"修"。
#[test]
fn sibling_id_mentioned_in_user_text_is_masked() {
    let ids = group_ids();
    let mention = format!("顺带问一下，会话 {THIRD_ID} 里那个方案还可以用吗？");
    let source = masked_snapshot(
        &join_lines(&[
            baggage_record(SRC_ID, SRC_ID, &mention, 1_700_000_000_000),
            plain_record(SRC_ID, "可以", 1_700_000_001_000),
        ]),
        SRC_ID,
        &ids,
    );
    // 副本侧这句话是手动改过 id 的（同一句话，提到的是副本自己的会话 id）。
    let copy_mention = format!("顺带问一下，会话 {COPY_ID} 里那个方案还可以用吗？");
    let target = masked_snapshot(
        &join_lines(&[
            baggage_record(COPY_ID, SRC_ID, &copy_mention, 1_700_000_000_000),
            plain_record(COPY_ID, "可以", 1_700_000_001_000),
        ]),
        COPY_ID,
        &ids,
    );

    let decision = decide_sync(
        &ContentState::Ready(source),
        &ContentState::Ready(target),
        &BaselineState::Missing,
    );
    assert_eq!(
        decision.verdict,
        SyncVerdict::Identical,
        "正文提到同组 id 的行按等价处理（固化预期）"
    );

    // 写到另一个方向也一样：判定的对称性不能依赖谁是来源。
    let reverse = decide_sync(
        &ContentState::Ready(masked_snapshot(
            &join_lines(&[
                baggage_record(COPY_ID, SRC_ID, &copy_mention, 1_700_000_000_000),
                plain_record(COPY_ID, "可以", 1_700_000_001_000),
            ]),
            COPY_ID,
            &ids,
        )),
        &ContentState::Ready(masked_snapshot(
            &join_lines(&[
                baggage_record(SRC_ID, SRC_ID, &mention, 1_700_000_000_000),
                plain_record(SRC_ID, "可以", 1_700_000_001_000),
            ]),
            SRC_ID,
            &ids,
        )),
        &BaselineState::Missing,
    );
    assert_eq!(reverse.verdict, SyncVerdict::Identical);
}

/// 验收 7：手抄副本（文件名/会话 id 改名、`_meta` 仍带源 id、无配对基线）→ 不得 `unknown`。
///
/// 这是 rain298 那类用户的唯一出路：副本完全不经过 Shift 的写路径，A′ 对它无效。
/// 「部分字段改名」指用户手抄时改掉的**会话 id 与文件名**；记录本身的结构不变
/// （结构若变，那是真内容差异，任何口径都不该抹平——见 `sibling_mask_keeps_genuine_divergence`）。
#[test]
fn hand_copied_copy_without_baseline_is_not_unknown() {
    let ids = group_ids();
    let source = masked_snapshot(&source_body(), SRC_ID, &ids);
    // 手抄：新会话 id、`_meta.baggage` 原样保留源 id（手抄不会改 baggage 里的值）。
    let hand_copied = join_lines(&[
        baggage_record(COPY_ID, SRC_ID, "帮我写一封信", 1_700_000_000_000),
        plain_record(COPY_ID, "好的，先确认语气", 1_700_000_001_000),
        baggage_record(COPY_ID, SRC_ID, "正式一点", 1_700_000_002_000),
        plain_record(COPY_ID, "明白", 1_700_000_003_000),
    ]);
    let target = masked_snapshot(&hand_copied, COPY_ID, &ids);

    let decision = decide_sync(
        &ContentState::Ready(source),
        &ContentState::Ready(target),
        &BaselineState::Missing,
    );
    assert!(
        matches!(
            decision.verdict,
            SyncVerdict::Identical | SyncVerdict::FastForward
        ),
        "手抄副本不得判 unknown / diverge，实际是 {:?}（{}）",
        decision.verdict,
        decision.reason
    );
}

#[test]
fn copy_keeps_literal_uuid_suffix_equal_without_hiding_text_edits() {
    let ids = group_ids();
    let literal = format!("保留 {SRC_ID}-backup 和日志里的 e{SRC_ID}");
    let original = plain_record(SRC_ID, &literal, 1);
    let copy = crate::modules::rewrite::rewrite_ids_in_text(&original, SRC_ID, COPY_ID);
    let edited = plain_record(COPY_ID, &literal.replace(SRC_ID, THIRD_ID), 1);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&copy).unwrap()["text"],
        literal
    );

    let source = masked_snapshot(&original, SRC_ID, &ids);
    let target = masked_snapshot(&copy, COPY_ID, &ids);
    assert_eq!(
        source.normalized.line_digests,
        normalize_jsonl(&original, SRC_ID).unwrap().line_digests
    );
    assert_eq!(source.normalized.comparable(), target.normalized.comparable());
    let edited = masked_snapshot(&edited, COPY_ID, &ids);
    assert_ne!(source.normalized.comparable(), edited.normalized.comparable());
}

#[test]
fn copy_of_nested_metadata_with_embedded_uuid_compares_equal() {
    let original = serde_json::json!({
        "sessionId": SRC_ID,
        "text": format!("保留 {SRC_ID}-backup"),
        "extra": [{"_meta": {"reference": format!("cache-{SRC_ID}-backup")}}]
    })
    .to_string();
    let copy = crate::modules::rewrite::rewrite_ids_in_text(&original, SRC_ID, COPY_ID);
    let metadata = serde_json::from_str::<serde_json::Value>(&copy).unwrap();
    assert_eq!(
        metadata["extra"][0]["_meta"]["reference"],
        format!("cache-{COPY_ID}-backup")
    );
    let ids = group_ids();
    let source = masked_snapshot(&original, SRC_ID, &ids);
    let target = masked_snapshot(&copy, COPY_ID, &ids);
    assert_eq!(source.normalized.comparable(), target.normalized.comparable());
}

/// 验收 7 后半：判定是**只读**的——读一遍不得改写正文一个字节。
#[test]
fn masked_read_does_not_touch_the_body() {
    let dir = TempDir::new("mask-readonly");
    let path = dir.path().join("copy.jsonl");
    let body = dirty_copy_body();
    std::fs::write(&path, &body).expect("写入用例正文");

    let state = read_content_snapshot_masking(&path, COPY_ID, &group_ids());
    assert!(matches!(state, ContentState::Ready(_)));

    let after = std::fs::read_to_string(&path).expect("回读用例正文");
    assert_eq!(after, body, "读侧判定不得改写正文（比较口径只在内存里）");
}

/// 验收 8：残留 id 已不属于本组任何成员 → 只靠 `_meta` 键值归一就必须判一致。
#[test]
fn residue_from_removed_member_is_normalized_by_baggage_key() {
    // 成员集合里没有 GONE_ID：残留只能靠兜底规则收敛。
    // 注意两侧都用**同一份**组内 id 集合（生产路径就是这么传的），否则兜底会因为一侧
    // 「没有同级 id」而不启用，判定不对称。
    let ids = vec![SRC_ID.to_string(), COPY_ID.to_string()];
    let source = masked_snapshot(
        &join_lines(&[baggage_record(SRC_ID, GONE_ID, "同一句话", 1_700_000_000_000)]),
        SRC_ID,
        &ids,
    );
    let target = masked_snapshot(
        &join_lines(&[baggage_record(COPY_ID, GONE_ID, "同一句话", 1_700_000_000_000)]),
        COPY_ID,
        &ids,
    );
    assert_eq!(
        source.normalized.comparable(),
        target.normalized.comparable(),
        "baggage 里的残留 id 属于已移出组的成员时，键值归一后两侧必须等价"
    );
    let decision = decide_sync(
        &ContentState::Ready(source),
        &ContentState::Ready(target),
        &BaselineState::Missing,
    );
    assert_eq!(decision.verdict, SyncVerdict::Identical);
}

/// 验收 8 负向：`content[].text` 里出现同一串**不得**被键值归一改写（逐字参与摘要）。
#[test]
fn residue_in_user_text_is_never_rewritten() {
    let ids = vec![COPY_ID.to_string()];
    let with_residue = join_lines(&[plain_record(
        SRC_ID,
        &format!("日志里那行是 codebuddy.session_id={GONE_ID}，帮我看看"),
        1_700_000_000_000,
    )]);
    let with_other = join_lines(&[plain_record(
        SRC_ID,
        &format!("日志里那行是 codebuddy.session_id={THIRD_ID}，帮我看看"),
        1_700_000_000_000,
    )]);
    let left = masked_snapshot(&with_residue, SRC_ID, &ids);
    let right = masked_snapshot(&with_other, SRC_ID, &ids);
    assert_ne!(
        left.normalized.comparable(),
        right.normalized.comparable(),
        "正文里的同一串不得被 `_meta` 键值归一改写（#41 的成果由这条守着）"
    );

    // 同一份正文里的 `_meta.baggage` 反而必须被归一：两行只有 baggage 的 id 不同。
    let meta_left = masked_snapshot(
        &join_lines(&[baggage_record(SRC_ID, GONE_ID, "同一句话", 1)]),
        SRC_ID,
        &ids,
    );
    let meta_right = masked_snapshot(
        &join_lines(&[baggage_record(SRC_ID, THIRD_ID, "同一句话", 1)]),
        SRC_ID,
        &ids,
    );
    assert_eq!(
        meta_left.normalized.comparable(),
        meta_right.normalized.comparable(),
        "`_meta.baggage` 的 `codebuddy.session_id=` 值必须被归一成同一标记"
    );
}

/// 计划第 2 条：id 集合必须含**历史成员**（`stale` / `superseded` 也进集合）。
#[test]
fn mask_ids_include_historical_members() {
    let group = group_with_members(
        "g-history",
        vec![
            member("uid-a", SRC_ID, MemberState::Active),
            member("uid-b", COPY_ID, MemberState::Stale),
            member("uid-c", THIRD_ID, MemberState::Superseded),
        ],
    );
    let mask = GroupMask::of(&group);
    let ids = mask.ids().to_vec();
    assert!(ids.contains(&SRC_ID.to_string()));
    assert!(
        ids.contains(&COPY_ID.to_string()),
        "stale 成员的 id 必须留在遮蔽集合里"
    );
    assert!(
        ids.contains(&THIRD_ID.to_string()),
        "superseded 成员的 id 必须留在遮蔽集合里"
    );

    // 历史成员的 id 确实被遮住了：同一句话里引用它，与引用自己的 id 等价。
    let masked = masked_snapshot(
        &join_lines(&[plain_record(SRC_ID, &format!("见 {COPY_ID}"), 1)]),
        SRC_ID,
        mask.ids(),
    );
    let other = masked_snapshot(
        &join_lines(&[plain_record(SRC_ID, &format!("见 {SRC_ID}"), 1)]),
        SRC_ID,
        mask.ids(),
    );
    assert_eq!(
        masked.normalized.comparable(),
        other.normalized.comparable()
    );
}

/// 验收 6 的判定侧：指纹必须区分「换组员」与「只改历史成员状态」。
#[test]
fn mask_fingerprint_changes_with_members_and_states() {
    let base = group_with_members(
        "g-1",
        vec![
            member("uid-a", SRC_ID, MemberState::Active),
            member("uid-b", COPY_ID, MemberState::Active),
        ],
    );
    let added = group_with_members(
        "g-1",
        vec![
            member("uid-a", SRC_ID, MemberState::Active),
            member("uid-b", COPY_ID, MemberState::Active),
            member("uid-c", THIRD_ID, MemberState::Active),
        ],
    );
    let state_flipped = group_with_members(
        "g-1",
        vec![
            member("uid-a", SRC_ID, MemberState::Active),
            member("uid-b", COPY_ID, MemberState::Superseded),
        ],
    );
    // 成员顺序变化不代表语义变化：指纹必须稳定。
    let reordered = group_with_members(
        "g-1",
        vec![
            member("uid-b", COPY_ID, MemberState::Active),
            member("uid-a", SRC_ID, MemberState::Active),
        ],
    );

    let base_fp = GroupMask::of(&base).fingerprint();
    assert_ne!(
        base_fp,
        GroupMask::of(&added).fingerprint(),
        "新增成员必须换指纹"
    );
    assert_ne!(
        base_fp,
        GroupMask::of(&state_flipped).fingerprint(),
        "只改历史成员状态（active → superseded）也必须换指纹"
    );
    assert_eq!(
        base_fp,
        GroupMask::of(&reordered).fingerprint(),
        "成员顺序变化不得换指纹（否则缓存永不命中）"
    );
}

/// 计划第 1 条：传空集合时必须与改造前逐字相同（所有既有调用点零行为变化）。
#[test]
fn empty_mask_keeps_legacy_comparable_digests() {
    let body = dirty_copy_body();
    let legacy = normalize_jsonl_with_latest(&body, COPY_ID).expect("合法 JSONL");
    let masked = normalize_jsonl_masking_with_latest(&body, COPY_ID, &[]).expect("合法 JSONL");
    assert_eq!(legacy.0, masked.0);
    assert_eq!(legacy.1, masked.1);
}

/// 验收 3：三成员组（原件 / 脏副本 / 副本续聊）——两两判定里不得出现 `diverge`。
#[test]
fn three_member_group_has_no_divergence() {
    let ids = group_ids();
    let original = masked_snapshot(&source_body(), SRC_ID, &ids);
    let dirty_copy = masked_snapshot(&dirty_copy_body(), COPY_ID, &ids);
    let mut continued_body = dirty_copy_body();
    continued_body.push_str(&join_lines(&[
        plain_record(COPY_ID, "续聊一", 1_700_000_020_000),
        plain_record(COPY_ID, "续聊二", 1_700_000_021_000),
    ]));
    let continued = masked_snapshot(&continued_body, COPY_ID, &ids);

    let members = [
        (SRC_ID, &original),
        (COPY_ID, &dirty_copy),
        (THIRD_ID, &continued),
    ];
    for (left_id, left) in &members {
        for (right_id, right) in &members {
            if left_id == right_id {
                continue;
            }
            let decision = decide_sync(
                &ContentState::Ready((*left).clone()),
                &ContentState::Ready((*right).clone()),
                &BaselineState::Missing,
            );
            assert_ne!(
                decision.verdict,
                SyncVerdict::Diverge,
                "{left_id} → {right_id} 不应判分歧：{}",
                decision.reason
            );
            assert_ne!(
                decision.verdict,
                SyncVerdict::Unknown,
                "{left_id} → {right_id} 不应无法确认：{}",
                decision.reason
            );
        }
    }
    // 安全来源必须能选出来（`aggregate_group_state` 的 `safe_source` 判据）：
    // 存在一个成员，它对**每个**其它成员的判定都是 Identical 或 FastForward。
    let safe_sources: Vec<&str> = members
        .iter()
        .filter(|(left_id, left)| {
            members.iter().filter(|(right_id, _)| right_id != left_id).all(
                |(_, right)| {
                    matches!(
                        decide_sync(
                            &ContentState::Ready((*left).clone()),
                            &ContentState::Ready((*right).clone()),
                            &BaselineState::Missing,
                        )
                        .verdict,
                        SyncVerdict::Identical | SyncVerdict::FastForward
                    )
                },
            )
        })
        .map(|(id, _)| *id)
        .collect();
    assert!(
        !safe_sources.is_empty(),
        "三成员组必须能选出安全来源（否则「以此为准」仍然点不动）"
    );
    assert!(
        safe_sources.contains(&THIRD_ID),
        "续聊过的那一份应当是安全来源，实际：{safe_sources:?}"
    );
}

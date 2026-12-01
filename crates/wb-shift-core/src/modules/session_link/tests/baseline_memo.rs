// 基线读取备忘的用例（R11-B：关联会话列表性能）。
//
// 从 `link_store.rs` 拆出：那个片段已经接近结构门禁的 500 行上限，而这组用例关心的是
// 「同一份基线文件在一次组装配里只读一次」以及**失效必须正确**（写完立刻读到新值、
// 等长重写按 mtime 失效），与关联存储的读改写用例不是一个主题。

// 基线读取备忘（R11-B 关联会话列表性能）
//
// 列表的组矩阵是 active × active：一对成员被正反各查一次，多个成员对还可能共享同一份
// 基线文件。备忘保证「同一份基线文件在一次组装配里只读一次」，同时**不得**留下旧值——
// 拿旧基线判「可安全同步」是这条链路上最危险的错误，下面几条用例就是它的门禁。
// -----------------------------------------------------------------------

/// 指定记录的正文（每行一条 user 消息，文本可控，用来造「等长但内容不同」的两份基线）。
fn memo_body(cid: &str, texts: &[&str]) -> String {
    let lines: Vec<String> = texts
        .iter()
        .map(|text| format!(r#"{{"type":"user","sessionId":"{cid}","text":"{text}"}}"#))
        .collect();
    format!("{}\n", lines.join("\n"))
}

fn memo_normalized(cid: &str, texts: &[&str]) -> NormalizedContent {
    normalize_jsonl(&memo_body(cid, texts), cid).unwrap()
}

/// 一对成员的组（成员 id 形如 `m-uid-a-sess-a`）。
fn memo_group(baseline_ref: &str) -> LinkGroup {
    let mut group = group_with_members(
        "g-memo",
        vec![
            member("uid-a", "sess-a", MemberState::Active),
            member("uid-b", "sess-b", MemberState::Active),
        ],
    );
    set_pair_base(
        &mut group,
        "m-uid-a-sess-a",
        "m-uid-b-sess-b",
        baseline_ref,
        NORMALIZATION_VERSION,
    );
    group
}

/// 同一份基线文件在一次装配里只读一次：正反两个方向共用同一个条目。
#[test]
fn baseline_memo_reads_one_file_once_for_both_directions() {
    let dir = TempDir::new("baseline-memo-once");
    let paths = temp_paths(&dir);
    let own = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    let normalized = memo_normalized(own, &["一", "二", "三"]);
    save_baseline(&paths, "base-ab", &normalized).unwrap();
    let group = memo_group("base-ab");

    let mut memo = BaselineMemo::new();
    let forward = load_pair_baseline_cached(
        &paths,
        &group,
        "m-uid-a-sess-a",
        "m-uid-b-sess-b",
        &mut memo,
    );
    let backward = load_pair_baseline_cached(
        &paths,
        &group,
        "m-uid-b-sess-b",
        "m-uid-a-sess-a",
        &mut memo,
    );
    let again = load_pair_baseline_cached(
        &paths,
        &group,
        "m-uid-a-sess-a",
        "m-uid-b-sess-b",
        &mut memo,
    );

    assert!(matches!(forward, BaselineState::Ready(_)));
    assert_eq!(forward, backward, "无序对：两个方向必须同一结论");
    assert_eq!(forward, again);
    assert_eq!(memo.reads(), 1, "同一份基线只允许读一次文件");
    assert_eq!(memo.usage().0, 1, "只应留下一个条目");
    assert!(memo.usage().1 > 0, "字节计数必须跟着条目走");

    // 备忘是按装配持有的：换一个装配（新 memo）就必须重新读，不会跨调用留下旧值。
    let mut fresh = BaselineMemo::new();
    assert_eq!(
        load_pair_baseline_cached(
            &paths,
            &group,
            "m-uid-a-sess-a",
            "m-uid-b-sess-b",
            &mut fresh
        ),
        forward
    );
    assert_eq!(fresh.reads(), 1);

    // 无缓存的旧入口行为不变（每次真读）。
    assert_eq!(
        load_pair_baseline(&paths, &group, "m-uid-a-sess-a", "m-uid-b-sess-b"),
        forward
    );
}

/// 同一次装配内基线被重新写入：必须立刻读到新值（不能命中旧条目）。
#[test]
fn baseline_memo_sees_rewritten_baseline_immediately() {
    let dir = TempDir::new("baseline-memo-rewrite");
    let paths = temp_paths(&dir);
    let own = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    let short = memo_normalized(own, &["一", "二"]);
    save_baseline(&paths, "base-ab", &short).unwrap();
    let group = memo_group("base-ab");

    let mut memo = BaselineMemo::new();
    let before = load_pair_baseline_cached(
        &paths,
        &group,
        "m-uid-a-sess-a",
        "m-uid-b-sess-b",
        &mut memo,
    );
    assert_eq!(before.ready().unwrap().record_count, 2);

    // 同 ref 覆盖写：行数变了，长度与 mtime 都会变。
    let long = memo_normalized(own, &["一", "二", "三", "四"]);
    save_baseline(&paths, "base-ab", &long).unwrap();
    let after = load_pair_baseline_cached(
        &paths,
        &group,
        "m-uid-a-sess-a",
        "m-uid-b-sess-b",
        &mut memo,
    );
    let record = after.ready().unwrap();
    assert_eq!(record.record_count, 4, "写入后必须立刻读到新基线");
    assert_eq!(record.line_digests, long.line_digests);
    assert!(
        before.ready().unwrap() != record,
        "新基线不得与旧条目混为一谈"
    );
}

/// **等长重写**（只有 mtime 变、长度一模一样）：仍然不得命中旧条目。
///
/// 行摘要是定长的，因此「同一会话只改内容不改条数」时基线文件的字节数不变——
/// 只认长度的缓存会在这里静默拿到旧基线，这正是本用例要挡住的错误。
#[test]
fn baseline_memo_misses_when_only_mtime_changes() {
    let dir = TempDir::new("baseline-memo-mtime");
    let paths = temp_paths(&dir);
    let own = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    let first = memo_normalized(own, &["aaaa", "bbbb"]);
    let second = memo_normalized(own, &["cccc", "dddd"]);
    save_baseline(&paths, "base-ab", &first).unwrap();
    let baseline_file = paths.baselines_dir().join("base-ab.json");
    let first_len = std::fs::metadata(&baseline_file).unwrap().len();
    let group = memo_group("base-ab");

    let mut memo = BaselineMemo::new();
    let before = load_pair_baseline_cached(
        &paths,
        &group,
        "m-uid-a-sess-a",
        "m-uid-b-sess-b",
        &mut memo,
    );
    assert_eq!(before.ready().unwrap().line_digests, first.line_digests);

    // 两条记录的文本等长、条数相同 → 序列化结果等长。
    std::thread::sleep(Duration::from_millis(20));
    save_baseline(&paths, "base-ab", &second).unwrap();
    assert_eq!(
        std::fs::metadata(&baseline_file).unwrap().len(),
        first_len,
        "本用例的前提是「长度不变」，否则测不到只看 mtime 的失效路径"
    );

    let after = load_pair_baseline_cached(
        &paths,
        &group,
        "m-uid-a-sess-a",
        "m-uid-b-sess-b",
        &mut memo,
    );
    assert_eq!(
        after.ready().unwrap().line_digests,
        second.line_digests,
        "长度不变的等长重写必须按 mtime 失效"
    );
}

/// 不可验证的状态不进备忘：文件缺失 / 损坏时每次都要重新看盘（文件可能马上被修复）。
#[test]
fn baseline_memo_keeps_unverifiable_states_uncached() {
    let dir = TempDir::new("baseline-memo-unverifiable");
    let paths = temp_paths(&dir);
    let group = memo_group("base-absent");

    let mut memo = BaselineMemo::new();
    for _ in 0..2 {
        let state = load_pair_baseline_cached(
            &paths,
            &group,
            "m-uid-a-sess-a",
            "m-uid-b-sess-b",
            &mut memo,
        );
        assert!(matches!(state, BaselineState::Unverifiable(_)));
    }
    assert_eq!(memo.reads(), 2, "不可验证的状态不得进备忘");
    assert_eq!(memo.usage().0, 0);

    // 文件修好之后立刻可读：备忘里没有「读不出来」的残留结论。
    let own = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    let normalized = memo_normalized(own, &["一"]);
    save_baseline(&paths, "base-absent", &normalized).unwrap();
    let state = load_pair_baseline_cached(
        &paths,
        &group,
        "m-uid-a-sess-a",
        "m-uid-b-sess-b",
        &mut memo,
    );
    assert_eq!(state.ready().unwrap().line_digests, normalized.line_digests);
}

/// 「没有这一对基线」不读文件，命中与否都不产生 IO。
#[test]
fn baseline_memo_returns_missing_without_touching_disk() {
    let dir = TempDir::new("baseline-memo-pair-missing");
    let paths = temp_paths(&dir);
    let group = group_with_members(
        "g-memo-empty",
        vec![member("uid-a", "sess-a", MemberState::Active)],
    );
    let mut memo = BaselineMemo::new();
    assert!(matches!(
        load_pair_baseline_cached(&paths, &group, "m-uid-a-sess-a", "m-uid-b-sess-b", &mut memo),
        BaselineState::Missing
    ));
    assert_eq!(memo.reads(), 0);
}

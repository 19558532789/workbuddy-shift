// R12：分级校验与只读审计（从 link_store.rs 拆出，控制在 500 行内）。

// -----------------------------------------------------------------------
// R12 分级校验：只放宽「pair 引用本组不存在的成员」
// -----------------------------------------------------------------------

fn pair_base(a: &str, b: &str) -> PairBase {
    PairBase {
        member_ids: [a.to_string(), b.to_string()],
        baseline_ref: format!("base-{a}-{b}"),
        normalization_version: NORMALIZATION_VERSION,
    }
}

/// 摘除规则与 T1-b 逐字一致：只摘 `member_ids` 里存在「不在本组 members 中」的条目。
#[test]
fn sanitize_store_drops_only_dangling_pairs_and_keeps_the_rest() {
    let mut group = group_with_members(
        "g-1",
        vec![
            member("uid-a", "sess-1", MemberState::Active),
            member("uid-b", "sess-2", MemberState::Active),
            member("uid-c", "sess-3", MemberState::Stale),
        ],
    );
    let member_count = group.members.len();
    let valid_pair = pair_base("m-uid-a-sess-1", "m-uid-b-sess-2");
    group.pair_bases = vec![
        valid_pair.clone(),
        pair_base("m-uid-a-sess-1", "m-ghost"),
        pair_base("m-ghost", "m-uid-c-sess-3"),
    ];
    let mut store = LinkStore {
        version: LINK_STORE_VERSION,
        revision: 7,
        groups: vec![group],
    };

    assert_eq!(sanitize_store(&mut store), 2);
    assert_eq!(store.revision, 7, "内存清理不得推进 revision");
    let sanitized = &store.groups[0];
    assert_eq!(sanitized.members.len(), member_count, "成员一条都不能动");
    assert_eq!(sanitized.pair_bases.len(), 1);
    assert_eq!(sanitized.pair_bases[0].member_ids, valid_pair.member_ids);

    // 幂等：再跑一次不摘任何条目。
    assert_eq!(sanitize_store(&mut store), 0);
}

/// 读路径自愈：悬空 pair → Ready（只摘该 pair，同组其它成员/配对与其它组不变）。
#[test]
fn load_store_self_heals_dangling_pairs_in_memory_only() {
    let dir = TempDir::new("load-sanitize-dangling");
    let paths = temp_paths(&dir);
    std::fs::create_dir_all(&paths.store_root).unwrap();

    let mut dirty = group_with_members(
        "g-dirty",
        vec![
            member("uid-a", "sess-1", MemberState::Active),
            member("uid-b", "sess-2", MemberState::Active),
        ],
    );
    dirty.pair_bases = vec![
        pair_base("m-uid-a-sess-1", "m-uid-b-sess-2"),
        pair_base("m-uid-a-sess-1", "m-deleted-member"),
    ];
    let mut clean = group_with_members(
        "g-clean",
        vec![
            member("uid-c", "sess-3", MemberState::Active),
            member("uid-d", "sess-4", MemberState::Active),
        ],
    );
    clean.pair_bases = vec![pair_base("m-uid-c-sess-3", "m-uid-d-sess-4")];

    let content = json_store(vec![dirty, clean]);
    std::fs::write(paths.session_links_file(), &content).unwrap();
    let mtime_before = std::fs::metadata(paths.session_links_file())
        .unwrap()
        .modified()
        .unwrap();

    let store = match load_store(&paths) {
        StoreState::Ready(store) => store,
        other => panic!("悬空 pair 必须自愈为 Ready，实际 {other:?}"),
    };
    assert_eq!(store.revision, 1, "读路径不得推进 revision");
    assert_eq!(store.groups.len(), 2);
    let healed = store.groups.iter().find(|g| g.id == "g-dirty").unwrap();
    assert_eq!(healed.members.len(), 2);
    assert_eq!(healed.pair_bases.len(), 1, "只摘引用悬空成员的那一对");
    assert_eq!(
        healed.pair_bases[0].member_ids,
        ["m-uid-a-sess-1".to_string(), "m-uid-b-sess-2".to_string()]
    );
    let untouched = store.groups.iter().find(|g| g.id == "g-clean").unwrap();
    assert_eq!(untouched.pair_bases.len(), 1, "其它组一概不动");

    // 读路径不写盘：文件内容与 mtime 都不变。
    assert_eq!(
        std::fs::read_to_string(paths.session_links_file()).unwrap(),
        content
    );
    let mtime_after = std::fs::metadata(paths.session_links_file())
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(mtime_before, mtime_after, "读路径不得改 mtime");
}

/// 自愈只认「悬空 pair」：其余结构性坏仍然 Unavailable（保持原样）。
#[test]
fn load_store_keeps_structural_corruption_unavailable() {
    let dir = TempDir::new("load-structural");
    let paths = temp_paths(&dir);
    std::fs::create_dir_all(&paths.store_root).unwrap();

    let duplicate_group_id = vec![
        group_with_members("g-dup", vec![member("uid-a", "sess-1", MemberState::Active)]),
        group_with_members("g-dup", vec![member("uid-b", "sess-2", MemberState::Active)]),
    ];
    let cross_group_duplicate = vec![
        group_with_members("g-1", vec![member("uid-a", "sess-1", MemberState::Active)]),
        group_with_members("g-2", vec![member("uid-a", "sess-1", MemberState::Active)]),
    ];
    let multi_active = vec![group_with_members(
        "g-1",
        vec![
            member("uid-a", "sess-1", MemberState::Active),
            member("uid-a", "sess-2", MemberState::Active),
        ],
    )];

    for (name, groups) in [
        ("duplicate-group-id", duplicate_group_id),
        ("cross-group-duplicate", cross_group_duplicate),
        ("multi-active", multi_active),
    ] {
        std::fs::write(paths.session_links_file(), json_store(groups)).unwrap();
        match load_store(&paths) {
            StoreState::Unavailable(reason) => {
                assert!(
                    reason.starts_with("同步记录内容不一致："),
                    "{name}：文案应保持原口径，实际 {reason}"
                );
            }
            other => panic!("{name} 必须仍为 Unavailable，实际 {other:?}"),
        }
    }
}

/// 审计只读：给出三类问题的计数与所属组，不修改存储。
#[test]
fn audit_links_counts_each_category_and_reports_groups() {
    let mut dangling_group = group_with_members(
        "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee",
        vec![member("uid-a", "sess-1", MemberState::Active)],
    );
    dangling_group.pair_bases = vec![
        pair_base("m-uid-a-sess-1", "m-missing"),
        pair_base("m-missing-2", "m-uid-a-sess-1"),
    ];
    let multi_active_group = group_with_members(
        "g-multi",
        vec![
            member("uid-x", "sess-x1", MemberState::Active),
            member("uid-x", "sess-x2", MemberState::Active),
            member("uid-y", "sess-y1", MemberState::Active),
        ],
    );
    let duplicate_a =
        group_with_members("g-dup-a", vec![member("uid-z", "sess-z", MemberState::Active)]);
    let duplicate_b =
        group_with_members("g-dup-b", vec![member("uid-z", "sess-z", MemberState::Active)]);
    let store = LinkStore {
        version: LINK_STORE_VERSION,
        revision: 3,
        groups: vec![
            dangling_group,
            multi_active_group,
            duplicate_a,
            duplicate_b,
        ],
    };

    let audit = audit_links(&store);
    assert_eq!(audit.dangling_pairs, 2);
    assert_eq!(audit.dangling_group_ids, vec!["aaaaaaaa…".to_string()]);
    assert_eq!(audit.multi_active_per_uid, 1);
    assert_eq!(audit.multi_active_group_ids, vec!["g-multi".to_string()]);
    assert_eq!(audit.cross_group_duplicate_members, 2);
    let mut duplicate_groups = audit.cross_group_duplicate_group_ids.clone();
    duplicate_groups.sort();
    assert_eq!(duplicate_groups, vec!["g-dup-a", "g-dup-b"]);
    assert_eq!(store.revision, 3, "审计不得修改存储");
}


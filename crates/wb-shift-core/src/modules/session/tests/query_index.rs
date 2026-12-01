// 正文路径索引的用例（R11-B：关联会话列表性能）。
//
// 从 `query.rs` 拆出：那个片段已经接近结构门禁的 500 行上限，而这里锁的是
// 「单次扫描的索引与逐成员 `find_project_jsonl` 逐成员一致」这条口径。

// 正文路径索引（R11-B 关联会话列表性能）
// ---------------------------------------------------------------------------

/// 造一份两层布局的 `projects/`：根目录正文、各工作区正文、同名 id 出现在两个工作区。
fn index_paths(root: &Path) -> SessionPaths {
    SessionPaths {
        store_root: root.join("store"),
        data_root: root.join("data"),
        auth_file: root.join("auth.info"),
        link_namespace: LinkNamespace::WorkBuddy,
    }
}

fn touch_jsonl(path: &Path) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, "{}\n").unwrap();
}

/// 单次索引与逐条 `find_project_jsonl` **逐成员一致**：两层布局、根目录优先、
/// 找不到时都为 `None`。
///
/// 这条一致性是本次改造的前提——列表的「找不到就判 missing」语义不能因为换了定位方式
/// 而改变，否则用户会看到一整片「正文缺失」。
#[test]
fn project_index_matches_find_project_jsonl() {
    let root = temp_root("project_index");
    let paths = index_paths(&root);
    let projects = paths.projects_dir();

    // 唯一的 id：根目录一个、各工作区两个。
    touch_jsonl(&projects.join("root-only.jsonl"));
    touch_jsonl(&projects.join("ws-a").join("nested-a.jsonl"));
    touch_jsonl(&projects.join("ws-b").join("nested-b.jsonl"));
    // 根目录与工作区同名：根目录必须优先。
    touch_jsonl(&projects.join("root-beats-nested.jsonl"));
    touch_jsonl(&projects.join("ws-a").join("root-beats-nested.jsonl"));
    // 非 jsonl 文件不算正文。
    std::fs::write(projects.join("ws-a").join("ignore.txt"), "x").unwrap();
    // 空目录（没有正文的工作区）不得把索引带塌。
    std::fs::create_dir_all(projects.join("ws-empty")).unwrap();

    let index = ProjectIndex::scan(&paths);
    for id in [
        "root-only",
        "nested-a",
        "nested-b",
        "root-beats-nested",
        "absent",
        "ignore",
    ] {
        let expected = find_project_jsonl(&paths, id);
        let actual = index.path_of(id);
        assert_eq!(actual, expected.as_deref(), "id={id} 的两条定位必须一致");
    }
    assert!(
        index.path_of("root-beats-nested")
            .is_some_and(|path| path.parent() == Some(projects.as_path())),
        "根目录的正文必须优先于工作区里的同名文件"
    );
    assert!(index.path_of("absent").is_none(), "找不到时必须是 None");
    assert!(index.path_of("ignore").is_none(), "非 jsonl 不算正文");

    // 同名 id 出现在两个工作区：两边都必须能找到（取哪个工作区由遍历顺序决定，
    // 这里不与实现顺序绑定，只要求「都找到」）。
    touch_jsonl(&projects.join("ws-a").join("dup.jsonl"));
    touch_jsonl(&projects.join("ws-b").join("dup.jsonl"));
    let index = ProjectIndex::scan(&paths);
    assert_eq!(
        index.path_of("dup"),
        find_project_jsonl(&paths, "dup").as_deref()
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// `projects/` 不存在时索引为空，而不是 panic 或退化成「当前目录」。
#[test]
fn project_index_tolerates_a_missing_projects_dir() {
    let root = temp_root("project_index_missing");
    let paths = index_paths(&root); // 不建任何目录
    let index = ProjectIndex::scan(&paths);
    assert!(index.path_of("anything").is_none());
    assert!(find_project_jsonl(&paths, "anything").is_none());
    let _ = std::fs::remove_dir_all(&root);
}

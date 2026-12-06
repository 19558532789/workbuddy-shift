    // -----------------------------------------------------------------------
    // 目录枚举缓存（A14）：按目录 mtime 缓存子项列表。
    //
    // 计数走 `read_dir_count(path)`（按目录路径），只统计真实 `std::fs::read_dir`；
    // metadata / stat 不算在内。每个用例先 `clear_dir_cache()` + `clear_dir_read_counts()`，
    // 避免进程级全局缓存与并行用例互相污染。
    // -----------------------------------------------------------------------

    /// 造一个唯一临时根：pid + 纳秒，并行用例之间不撞路径。
    fn unique_dir_cache_root(tag: &str) -> PathBuf {
        let now = crate::modules::config::now_ms();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "workbuddy-shift-dir-cache-{tag}-{now}-{}-{nanos}",
            std::process::id()
        ))
    }

    fn write_fixture_jsonl(dir: &Path, name: &str) {
        fs::write(
            dir.join(name),
            "{\"message\":{\"usage\":{\"input_tokens\":1,\"output_tokens\":1}}}\n",
        )
        .expect("write dir-cache fixture");
    }

    fn total_read_dirs() -> usize {
        total_read_dir_count()
    }

    /// 把 `now` 推到稳定窗口之后，让测试目录被判定为「已稳定」。
    fn stable_now() -> SystemTime {
        SystemTime::now() + DIR_CACHE_STABLE_AGE + Duration::from_secs(1)
    }

    /// 目录内容不变：第二次扫描 `read_dir` 次数为 0，文件列表逐字一致。
    #[test]
    fn second_scan_without_changes_hits_cache_zero_read_dirs() {
        let root = unique_dir_cache_root("hit");
        let project = root.join("fixture-project");
        let nested = project.join("nested");
        fs::create_dir_all(&nested).expect("create fixture dirs");
        write_fixture_jsonl(&project, "session-a.jsonl");
        write_fixture_jsonl(&nested, "session-b.jsonl");
        // 非 jsonl 不进结果；subagents 子目录不递归。
        fs::write(project.join("note.txt"), "x").expect("write note fixture");
        let subagents = root.join("subagents");
        fs::create_dir_all(&subagents).expect("create subagents dir");
        write_fixture_jsonl(&subagents, "session-c.jsonl");

        let now = stable_now();
        let mut first = Vec::new();
        collect_files_at(&root, &mut first, true, now);
        assert_eq!(first.len(), 2, "只收两层 jsonl，排除 note.txt 与 subagents");

        clear_dir_read_counts();
        let mut second = Vec::new();
        collect_files_at(&root, &mut second, true, now);

        assert_eq!(
            total_read_dirs(),
            0,
            "目录未变时第二次扫描不得再 read_dir"
        );
        assert_eq!(first, second, "缓存命中的文件列表必须与首次一致");

        fs::remove_dir_all(&root).expect("remove dir-cache fixture");
    }

    /// 新增文件后父目录 mtime 变化 → 缓存自然失效，新文件必须仍能被发现。
    ///
    /// 这里刻意走真实 `SystemTime::now()`：目录刚创建时还在稳定窗口内，本就不该入缓存；
    /// 这条用例覆盖的正是「时间戳分辨率可能让新旧 mtime 相等」的现场。
    #[test]
    fn newly_created_file_after_cache_is_discovered() {
        let root = unique_dir_cache_root("newfile");
        let project = root.join("fixture-project");
        fs::create_dir_all(&project).expect("create fixture dirs");
        write_fixture_jsonl(&project, "session-a.jsonl");

        clear_dir_read_counts();

        let mut first = Vec::new();
        collect_files(&root, &mut first, true);
        assert_eq!(first.len(), 1);

        clear_dir_read_counts();
        write_fixture_jsonl(&project, "session-b.jsonl");

        let mut second = Vec::new();
        collect_files(&root, &mut second, true);

        assert_eq!(second.len(), 2, "新增的 jsonl 必须被发现");
        assert!(second.iter().any(|path| path.ends_with("session-b.jsonl")));
        assert!(
            read_dir_count(&project) >= 1,
            "父目录 mtime 变化后必须重新 read_dir"
        );

        fs::remove_dir_all(&root).expect("remove dir-cache fixture");
    }

    /// 取不到目录 mtime（网络盘 / metadata 失败）：不缓存，每次都走真实枚举。
    #[test]
    fn directory_without_mtime_is_not_cached() {
        let root = unique_dir_cache_root("nostamp");
        let project = root.join("fixture-project");
        fs::create_dir_all(&project).expect("create fixture dirs");
        write_fixture_jsonl(&project, "session-a.jsonl");

        clear_dir_read_counts();

        // 注入 `None` 模拟取不到 mtime：两次都必须真实 read_dir。
        let first = list_children_for_test(&project, true, None, SystemTime::now());
        let second = list_children_for_test(&project, true, None, SystemTime::now());
        assert_eq!(first, second);
        assert_eq!(
            read_dir_count(&project),
            2,
            "无 mtime 的目录不得入缓存"
        );

        // 对照：有 mtime 且目录已稳定时第二次命中缓存，read_dir 为 0。
        let stamp = std::fs::metadata(&project)
            .ok()
            .and_then(|metadata| metadata.modified().ok());
        let now = stable_now();
        clear_dir_read_counts();
        let _ = list_children_for_test(&project, true, stamp, now);
        let _ = list_children_for_test(&project, true, stamp, now);
        assert_eq!(read_dir_count(&project), 1, "有 mtime 时只在首次真实枚举");

        fs::remove_dir_all(&root).expect("remove dir-cache fixture");
    }

    /// 刚改过的目录不缓存：时间戳分辨率可能让新旧 mtime 相等，宁可多扫一次。
    #[test]
    fn freshly_modified_directory_is_not_cached() {
        let root = unique_dir_cache_root("fresh");
        let project = root.join("fixture-project");
        fs::create_dir_all(&project).expect("create fixture dirs");
        write_fixture_jsonl(&project, "session-a.jsonl");

        let stamp = std::fs::metadata(&project)
            .ok()
            .and_then(|metadata| metadata.modified().ok())
            .expect("fixture directory must have mtime");
        // 固定为 mtime 之后 100ms：无论 CI 多慢，都不会滑出 2s 稳定窗口。
        let now = stamp + Duration::from_millis(100);
        clear_dir_read_counts();
        let _ = list_children_for_test(&project, true, Some(stamp), now);
        let _ = list_children_for_test(&project, true, Some(stamp), now);
        assert_eq!(
            read_dir_count(&project),
            2,
            "稳定窗口内的目录不得入缓存"
        );

        fs::remove_dir_all(&root).expect("remove dir-cache fixture");
    }

    /// 开关关闭：完全走真实递归 `read_dir`，每次扫描都重新枚举。
    #[test]
    fn disabled_flag_scans_real_dir_every_time() {
        let root = unique_dir_cache_root("disabled");
        let project = root.join("fixture-project");
        fs::create_dir_all(&project).expect("create fixture dirs");
        write_fixture_jsonl(&project, "session-a.jsonl");

        clear_dir_read_counts();

        let mut first = Vec::new();
        collect_files(&root, &mut first, false);
        clear_dir_read_counts();

        let mut second = Vec::new();
        collect_files(&root, &mut second, false);

        assert_eq!(read_dir_count(&root), 1, "关闭缓存后每次都真实 read_dir");
        assert_eq!(read_dir_count(&project), 1);
        assert_eq!(first, second);

        fs::remove_dir_all(&root).expect("remove dir-cache fixture");
    }

    /// 缓存条目达到上限后不再收录新目录；已知路径覆盖不受上限影响。
    #[test]
    fn cache_capacity_rejects_new_dirs_at_limit() {
        let mut cache = DirCache::default();
        let stamp = std::time::SystemTime::now();
        let child = DirChild {
            path: PathBuf::from("/nonexistent/file.jsonl"),
            is_dir: false,
        };

        for index in 0..3 {
            let path = PathBuf::from(format!("/nonexistent/dir-{index}"));
            cache.store(&path, stamp, vec![child.clone()], 2);
        }
        assert_eq!(cache.entries.len(), 2, "封顶后不再缓存新目录");

        // 已知路径覆盖：条目数不增长，子项被替换。
        let known = PathBuf::from("/nonexistent/dir-0");
        let replacement = DirChild {
            path: PathBuf::from("/nonexistent/other.jsonl"),
            is_dir: false,
        };
        cache.store(&known, stamp, vec![replacement], 2);
        assert_eq!(cache.entries.len(), 2);
        assert_eq!(cache.entries[&known].children.len(), 1);
    }

    /// 不同根路径互不串用：扫过根 1 之后扫根 2，根 2 仍必须自己 miss 一次。
    #[test]
    fn different_roots_do_not_share_cache() {
        let root1 = unique_dir_cache_root("root1");
        let project1 = root1.join("projects");
        fs::create_dir_all(&project1).expect("create root1 dirs");
        write_fixture_jsonl(&project1, "session-a.jsonl");

        let root2 = unique_dir_cache_root("root2");
        let project2 = root2.join("projects");
        fs::create_dir_all(&project2).expect("create root2 dirs");
        write_fixture_jsonl(&project2, "session-b.jsonl");

        clear_dir_read_counts();

        let now = stable_now();
        let mut first = Vec::new();
        collect_files_at(&root1, &mut first, true, now);
        assert_eq!(first.len(), 1);

        clear_dir_read_counts();
        let mut second = Vec::new();
        collect_files_at(&root2, &mut second, true, now);

        assert_eq!(second.len(), 1);
        assert_eq!(read_dir_count(&root2), 1, "不同根不得共用缓存条目");
        assert_eq!(read_dir_count(&project2), 1);

        fs::remove_dir_all(&root1).expect("remove root1 fixture");
        fs::remove_dir_all(&root2).expect("remove root2 fixture");
    }

    /// 环境变量开关解析：显式关闭词才关，缺省开启。
    #[test]
    fn env_flag_parsing() {
        assert!(cache_enabled(None));
        assert!(cache_enabled(Some("1")));
        assert!(cache_enabled(Some("true")));
        assert!(cache_enabled(Some("on")));
        assert!(cache_enabled(Some("yes")));
        assert!(!cache_enabled(Some("0")));
        assert!(!cache_enabled(Some("false")));
        assert!(!cache_enabled(Some("OFF")));
        assert!(!cache_enabled(Some(" off ")));
    }

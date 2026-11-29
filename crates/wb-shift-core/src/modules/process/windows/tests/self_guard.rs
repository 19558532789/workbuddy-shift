    // ------------------------------------------------------------------
    // 关进程前的自我保护（`windows/self_guard.rs`）
    //
    // 判定是纯函数，所以「链尾 / 自指环 / A↔B 环 / 深度上限」这些真快照里造不出来的
    // 边界全都能在三个平台上单测；只有最后一条真实快照用例带 Windows cfg（只读进程表，
    // 不碰任何进程）。
    // ------------------------------------------------------------------

    /// 目标都不在祖先链上 → 可以关。
    #[test]
    fn clear_when_no_target_is_our_ancestor() {
        let ancestors = [4242, 1000, 4];
        assert_eq!(
            self_tree_risk(&[5001, 5002], Some(&ancestors)),
            SelfTreeRisk::Clear
        );
    }

    /// 目标就是我们的祖先 → 必须拒绝，且点名**第一个**命中的目标（顺序稳定可复现）。
    ///
    /// **守住 fail-closed 的用例之一**：`[9001, 4242, 4]` 里 4242 是祖先，判定必须落
    /// `InTargetTree`，`close_workbuddy_windows` 据此在动手前返回错误 —— 挡的就是
    /// 「WorkBuddy 与 WorkBuddy Shift 一起消失」。
    #[test]
    fn in_target_tree_names_the_first_hit() {
        let ancestors = [4242, 1000, 4];
        assert_eq!(
            self_tree_risk(&[9001, 4242, 4], Some(&ancestors)),
            SelfTreeRisk::InTargetTree { target_pid: 4242 }
        );
        assert_eq!(
            self_tree_risk(&[4, 4242], Some(&ancestors)),
            SelfTreeRisk::InTargetTree { target_pid: 4 }
        );
    }

    /// **守住 fail-closed 的主用例**：拿不到祖先链 / 拿到空集都不能当成「安全」。
    ///
    /// 第一条正是 `own_ancestor_pids()` 返回 `None`（快照句柄无效 / `Process32FirstW`
    /// 失败 / 遍历出错）时的分支：必须落 `Unknown` 而不是 `Clear`，`inspect_self` 据此
    /// 拒绝切号，而不是像旧实现那样静默按 `/T` 去杀。
    #[test]
    fn unknown_ancestors_never_mean_safe() {
        // 快照不可用（句柄无效 / 首条读不到 / 遍历出错）。
        assert!(matches!(
            self_tree_risk(&[9001], None),
            SelfTreeRisk::Unknown { .. }
        ));
        // 快照可用但一条父进程都没有：只可能是父记录被回收/权限异常。
        let empty: [u32; 0] = [];
        assert!(matches!(
            self_tree_risk(&[9001], Some(&empty)),
            SelfTreeRisk::Unknown { .. }
        ));
        // 两种 Unknown 都要带可读原因（用于 error.log 区分「证明不了」）。
        let risk = self_tree_risk(&[9001], None);
        assert!(matches!(risk, SelfTreeRisk::Unknown { .. }), "{risk:?}");
        if let SelfTreeRisk::Unknown { reason } = &risk {
            assert!(!reason.is_empty(), "{reason}");
        }
    }

    /// 没有要关的目标 → 直接 Clear（不存在破坏性动作，不必抓快照）。
    #[test]
    fn no_target_pids_is_clear_even_without_ancestors() {
        assert_eq!(self_tree_risk(&[], None), SelfTreeRisk::Clear);
        assert_eq!(self_tree_risk(&[], Some(&[])), SelfTreeRisk::Clear);
        assert_eq!(self_tree_risk(&[], Some(&[4242])), SelfTreeRisk::Clear);
    }

    /// `/T` 闸门：只有「证明安全 且 不在 Job 内」才允许连子树。
    #[test]
    fn tree_kill_requires_proven_safe_and_outside_job() {
        let clear = SelfTreeRisk::Clear;
        assert!(allow_tree_kill(&clear, false));
        assert!(!allow_tree_kill(&clear, true), "在 Job 内不许 /T");
        assert!(!allow_tree_kill(
            &SelfTreeRisk::InTargetTree { target_pid: 7 },
            false
        ));
        assert!(!allow_tree_kill(
            &SelfTreeRisk::Unknown {
                reason: "x".to_string()
            },
            false
        ));
    }

    /// `IsProcessInJob` 调用失败必须保守当成「在 Job 内」。
    #[test]
    fn job_probe_failure_is_treated_as_inside_job() {
        assert!(in_job_from_probe(false, false), "调用失败不等于安全");
        assert!(in_job_from_probe(false, true));
        assert!(in_job_from_probe(true, true));
        assert!(!in_job_from_probe(true, false), "明确不在 Job 内才放行 /T");
    }

    /// 正常链 + 链尾：向上走完为止；链尾（父 PID 为 0 / 起点已退出）返回已收集的链。
    ///
    /// 这是「链尾返还已收集的链」这条语义的回归用例：旧版本若把链尾也当失败返回 `None`，
    /// fail-closed 会让**所有**正常机器都切不了号。
    #[test]
    fn ancestor_chain_walks_up_and_stops_at_chain_end() {
        // 5001 → 4000 → 400 → 4，4 的父 PID 为 0（链尾）；9001 是无关进程。
        let snapshot = [(5001, 4000), (4000, 400), (400, 4), (4, 0), (9001, 4)];
        assert_eq!(ancestor_chain(5001, &snapshot), vec![4000, 400, 4]);
        // 起点不在快照里（进程已退出）→ 空链，且这**不是**探测失败。
        assert_eq!(ancestor_chain(7777, &snapshot), Vec::<u32>::new());
        // 直接父进程就是链尾。
        assert_eq!(ancestor_chain(6001, &[(6001, 0)]), Vec::<u32>::new());
        // 空快照不 panic。
        assert_eq!(ancestor_chain(6001, &[]), Vec::<u32>::new());
    }

    /// 环：自指 `P → P`、回边 `A → B → A`、长环 `A → B → C → A` 都必须停下来，
    /// 且**不能把起点写进链**（否则会把自身误判成待关目标，白拒绝一次切号）。
    #[test]
    fn ancestor_chain_stops_on_self_loop_and_cycles() {
        assert_eq!(ancestor_chain(1234, &[(1234, 1234)]), Vec::<u32>::new());
        assert_eq!(
            ancestor_chain(1234, &[(1234, 5678), (5678, 1234)]),
            vec![5678]
        );
        let ring = [(10, 20), (20, 30), (30, 10)];
        assert_eq!(ancestor_chain(10, &ring), vec![20, 30]);
        assert_eq!(ancestor_chain(20, &ring), vec![30, 10]);
    }

    /// 深度上限：1000 层线性链必须被 `MAX_ANCESTOR_DEPTH` 截断，不能无限走。
    #[test]
    fn ancestor_chain_respects_depth_cap() {
        let deep: Vec<(u32, u32)> = (0..1000u32).map(|i| (10_000 + i, 10_001 + i)).collect();
        let chain = ancestor_chain(10_000, &deep);
        assert_eq!(chain.len(), MAX_ANCESTOR_DEPTH);
        assert_eq!(chain.first(), Some(&10_001));
        assert_eq!(chain.last(), Some(&(10_000 + MAX_ANCESTOR_DEPTH as u32)));
    }

    /// 真实快照自检：**只读**进程表，不碰任何进程（可安全跑在本机与 CI）。
    ///
    /// 同时守住两件事：FFI 布局正确（能读出自家父进程），耗时是毫秒级 —— 一旦有人把
    /// 实现换回 PowerShell（本机实测 1220–1478 ms），1s 预算会直接失败。
    #[cfg(target_os = "windows")]
    #[test]
    fn own_ancestor_pids_reads_real_snapshot_in_milliseconds() {
        let started = std::time::Instant::now();
        let chain = own_ancestor_pids();
        let elapsed = started.elapsed();
        println!(
            "Toolhelp32 祖先链耗时 {elapsed:?}，链={:?}",
            chain.as_deref().unwrap_or(&[])
        );
        assert!(
            chain.is_some(),
            "进程内快照不应失败：不依赖外部进程与用户策略"
        );
        let chain = chain.unwrap_or_default();
        assert!(
            elapsed < std::time::Duration::from_secs(1),
            "祖先链探测必须毫秒级，实测 {elapsed:?}"
        );
        assert!(!chain.is_empty(), "测试进程一定有父进程：{chain:?}");
        assert!(chain.len() <= MAX_ANCESTOR_DEPTH, "{chain:?}");
        assert!(chain.iter().all(|pid| *pid != 0), "{chain:?}");
    }

    /// 祖先链的日志表示：空集也要可读，非空时按 PID 顺序紧凑输出。
    #[test]
    fn chain_text_is_readable_for_both_empty_and_filled() {
        assert_eq!(chain_text(&[]), "（空）");
        assert_eq!(chain_text(&[4242, 1000, 4]), "4242,1000,4");
    }

    /// 两种拒绝文案必须说清「已取消 / 未关闭未写入 / 怎么修」，且互相可区分。
    #[test]
    fn refusal_messages_are_actionable_and_distinguishable() {
        let in_tree = in_target_tree_message("WorkBuddy", 4242);
        assert!(in_tree.contains("已取消切换"), "{in_tree}");
        assert!(in_tree.contains("4242"), "{in_tree}");
        assert!(in_tree.contains("未关闭 WorkBuddy"), "{in_tree}");
        assert!(in_tree.contains("未改动认证文件"), "{in_tree}");
        assert!(in_tree.contains("桌面快捷方式"), "{in_tree}");

        let reason = "进程快照不可用（Toolhelp32 快照创建或遍历失败）";
        let unknown = unknown_ancestors_message("WorkBuddy", reason);
        assert!(unknown.contains("已取消切换"), "{unknown}");
        assert!(unknown.contains("无法确认"), "{unknown}");
        assert!(unknown.contains(reason), "{unknown}");
        assert!(unknown.contains("未改动认证文件"), "{unknown}");
        assert_ne!(in_tree, unknown, "两种失败必须能区分");
    }

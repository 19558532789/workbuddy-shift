// 会话归属兜底（「429 归因兜底收窄」）的用例：与日志扫描侧共用同一套启用判定。
//
// 单独成文件而不是塞进 attribution.rs：那份已经是 478 行的主题分组，再挂 140 行会越过
// 500 行阈值；这里只放「兜底什么时候启用」这一条判据的正反例，按职责本来也该独立。

    /// 会话库归属桩：把给定会话映射到 `UID_A`（账号库里的 `acc-cli`）。
    fn owner_stub(
        session: &'static str,
    ) -> impl Fn(&[String]) -> std::collections::HashMap<String, String> {
        move |asked| {
            asked
                .iter()
                .filter(|id| id.as_str() == session)
                .map(|id| (id.clone(), UID_A.to_string()))
                .collect()
        }
    }

    /// `state.json` **不存在** → 兜底生效：事件归到会话所属账号。
    ///
    /// 这是 0.7.0 补的那个真实缺口（从没切过 CLI 的机器上 429 会整条被丢掉）。
    #[test]
    fn missing_cli_state_falls_back_to_the_session_owner() {
        let fixture = Fixture::new();
        // 没有会话注册表、没有 transcript、也没有 state.json：只剩会话库这一条链。
        let stub = owner_stub(CLI_SESSION);
        let ctx =
            fixture.context_with_cli_uids(vec![cli_account()], &absent_lookup, &stub);

        let account = attribute(
            &cli_quota_event(&fixture, CLI_SESSION, T0 + 900),
            HookSource::Cli,
            &ctx,
            T0 + 10_000,
        );

        assert_eq!(account.as_deref(), Some("acc-cli"));
        std::fs::remove_dir_all(&fixture.root).ok();
    }

    /// `state.json` 存在、但**建立不起陈旧守卫**（进程快照与 transcript 首行都取不到）
    /// → 不兜底、丢弃。
    ///
    /// 即使会话库能查到归属也不许用：错误归因比丢事件更糟（兜底读的是
    /// `conversations.user_id` 的**当前值**，归属迁移会改这一列）。
    ///
    /// 注意这条覆盖的是 `attribute_cli` 里「`snap_at` 取不到」那条分支，**不是** `updatedAt`
    /// 分支：本 fixture 既没有会话注册表也没有 transcript，而 `write_cli_state` 写出的文件
    /// 一定带 `updatedAt`（生产形态）。`updatedAt` 那条分支由
    /// [`existing_cli_state_without_updated_at_is_dropped`] 直接钉住。
    #[test]
    fn missing_snapshot_evidence_with_existing_state_is_dropped() {
        let fixture = Fixture::new();
        fixture.write_cli_state("acc-cli"); // 生产形态的状态文件，但没有会话注册表
        let stub = owner_stub(CLI_SESSION);
        let ctx =
            fixture.context_with_cli_uids(vec![cli_account()], &absent_lookup, &stub);

        assert_eq!(
            attribute(
                &cli_quota_event(&fixture, CLI_SESSION, T0 + 900),
                HookSource::Cli,
                &ctx,
                T0 + 10_000
            ),
            None,
            "有更权威来源却建立不起陈旧守卫时，必须丢弃而不是兜底"
        );
        std::fs::remove_dir_all(&fixture.root).ok();
    }

    /// `state.json` 存在、`activeAccountId` 与进程快照都齐，**只缺 `updatedAt`**
    /// → 丢弃（即使会话库能查到归属）。
    ///
    /// 这是本轮修的那处真实分歧：同一个文件在 hook 侧曾被判成「可用」（它只看文件 mtime），
    /// 在日志扫描侧却被判成「不可用」（`account_for` 要求 `updatedAt`）。现在两侧都要求
    /// `updatedAt`：`codebuddy_cli::switch` 是唯一写入口且**总是**写它，缺字段只可能是被第三方
    /// 改写 / 手工编辑，那时「这份状态何时生效」无从证实 —— 宁可少归因，不可错归因。
    ///
    /// 去掉 `cli_state_snapshot` 里对 `updatedAt` 的检查，这条必须变红（已反证）。
    #[test]
    fn existing_cli_state_without_updated_at_is_dropped() {
        let fixture = Fixture::new();
        // 本工具写不出来的形态：有 `activeAccountId`、没有 `updatedAt`。
        fixture.write_raw_cli_state(&json!({ "activeAccountId": "acc-cli" }));
        // mtime 钉在「切换之后」的早期时刻：mtime 这条守卫本来就该放行，
        // 唯一缺的证据就是 `updatedAt`，所以丢弃只能由它触发。
        set_file_mtime(&fixture, T0 + 1);
        fixture.write_session_registry(4242, CLI_SESSION, T0 + 500);
        let stub = owner_stub(CLI_SESSION);
        let ctx = fixture.context_with_cli_uids(vec![cli_account()], &absent_lookup, &stub);

        assert_eq!(
            attribute(
                &cli_quota_event(&fixture, CLI_SESSION, T0 + 900),
                HookSource::Cli,
                &ctx,
                T0 + 10_000
            ),
            None,
            "缺 updatedAt 的状态文件不得用于归因，即使会话库能查到归属"
        );
        std::fs::remove_dir_all(&fixture.root).ok();
    }

    /// 对照：同一组输入，只要把 `updatedAt` 补上（其余一律不变）→ 归到状态文件里的账号。
    ///
    /// 有这条才能说明上一条的 `None` 是被 `updatedAt` 判掉的，而不是被别的门（mtime / 快照 /
    /// 账号库）挡掉的。
    #[test]
    fn the_same_state_with_updated_at_is_attributed() {
        let fixture = Fixture::new();
        fixture.write_raw_cli_state(&json!({
            "activeAccountId": "acc-cli",
            "updatedAt": T0 + 1,
        }));
        set_file_mtime(&fixture, T0 + 1);
        fixture.write_session_registry(4242, CLI_SESSION, T0 + 500);
        let stub = owner_stub(CLI_SESSION);
        let ctx = fixture.context_with_cli_uids(vec![cli_account()], &absent_lookup, &stub);

        assert_eq!(
            attribute(
                &cli_quota_event(&fixture, CLI_SESSION, T0 + 900),
                HookSource::Cli,
                &ctx,
                T0 + 10_000
            )
            .as_deref(),
            Some("acc-cli"),
            "补上 updatedAt 后必须归到状态文件里的账号（否则上一条的 None 无法归因于 updatedAt）"
        );
        std::fs::remove_dir_all(&fixture.root).ok();
    }

    /// `state.json` 存在且 `snap_at < mtime`（不变式被破坏）→ 丢弃，且不兜底。
    #[test]
    fn broken_invariant_never_falls_back_to_the_session_owner() {
        let fixture = Fixture::new();
        fixture.write_cli_state("acc-cli");
        set_state_mtime(&fixture, T0 + 5_000);
        fixture.write_session_registry(4242, CLI_SESSION, T0 + 500);
        let stub = owner_stub(CLI_SESSION);
        let ctx =
            fixture.context_with_cli_uids(vec![cli_account()], &absent_lookup, &stub);

        assert_eq!(
            attribute(
                &cli_quota_event(&fixture, CLI_SESSION, T0 + 900),
                HookSource::Cli,
                &ctx,
                T0 + 10_000
            ),
            None
        );
        std::fs::remove_dir_all(&fixture.root).ok();
    }

    /// 两处调用点（hook 实时侧 `parse::attribute` 与日志扫描侧 `resolve_by_uid`）
    /// 对**同一组输入**必须给出同一个结论（审计 F9：两处口径曾经不一致）。
    #[test]
    fn hook_and_scan_attribution_agree() {
        fn scan_side(fixture: &Fixture) -> Vec<limits::Resolved> {
            limits::resolve_by_uid_with(
                &[limits::Event {
                    session_id: Some(CLI_SESSION.to_string()),
                    model: None,
                    reset_at: T0 + 60_000,
                    first_seen_at: T0 + 900,
                    hit_count: 1,
                    uid: None,
                }],
                &std::collections::HashMap::from([(UID_A.to_string(), "acc-cli".to_string())]),
                &limits::ActiveAccount::load(&fixture.cli_state()),
                "codebuddy-cli",
                owner_stub(CLI_SESSION),
            )
        }

        // ① `state.json` 不存在 → 两侧都用会话库兜底，结论一致。
        let fixture = Fixture::new();
        let stub = owner_stub(CLI_SESSION);
        let ctx =
            fixture.context_with_cli_uids(vec![cli_account()], &absent_lookup, &stub);
        let from_hook = attribute(
            &cli_quota_event(&fixture, CLI_SESSION, T0 + 900),
            HookSource::Cli,
            &ctx,
            T0 + 10_000,
        );
        let from_scan = scan_side(&fixture);
        assert_eq!(from_hook.as_deref(), Some("acc-cli"));
        assert_eq!(
            from_scan.first().map(|item| item.account_id.as_str()),
            Some("acc-cli"),
            "两侧必须一致"
        );
        std::fs::remove_dir_all(&fixture.root).ok();

        // ② `state.json` 的写入时刻晚于事件时刻 → 两侧都丢弃，同样一致。
        let fixture = Fixture::new();
        fixture.write_cli_state_at("acc-cli", T0 + 5_000);
        set_file_mtime(&fixture, T0 + 5_000);
        let stub = owner_stub(CLI_SESSION);
        let ctx =
            fixture.context_with_cli_uids(vec![cli_account()], &absent_lookup, &stub);
        let from_hook = attribute(
            &cli_quota_event(&fixture, CLI_SESSION, T0 + 900),
            HookSource::Cli,
            &ctx,
            T0 + 10_000,
        );
        let from_scan = scan_side(&fixture);
        assert_eq!(from_hook, None, "hook 侧必须丢弃");
        assert!(from_scan.is_empty(), "扫描侧必须同样丢弃");
        std::fs::remove_dir_all(&fixture.root).ok();

        // ③ `state.json` 有 `activeAccountId`、进程快照也齐，**只缺 `updatedAt`**
        //    → 两侧都丢弃。这是本轮修的那处真实分歧（修前 hook 侧会归到 acc-cli）。
        let fixture = Fixture::new();
        fixture.write_raw_cli_state(&json!({ "activeAccountId": "acc-cli" }));
        set_file_mtime(&fixture, T0 + 1);
        fixture.write_session_registry(4242, CLI_SESSION, T0 + 500);
        let stub = owner_stub(CLI_SESSION);
        let ctx =
            fixture.context_with_cli_uids(vec![cli_account()], &absent_lookup, &stub);
        let from_hook = attribute(
            &cli_quota_event(&fixture, CLI_SESSION, T0 + 900),
            HookSource::Cli,
            &ctx,
            T0 + 10_000,
        );
        let from_scan = scan_side(&fixture);
        assert_eq!(from_hook, None, "缺 updatedAt：hook 侧必须丢弃");
        assert!(from_scan.is_empty(), "缺 updatedAt：扫描侧必须同样丢弃");
        std::fs::remove_dir_all(&fixture.root).ok();
    }

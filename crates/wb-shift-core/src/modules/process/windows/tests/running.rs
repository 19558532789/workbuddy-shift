    // ------------------------------------------------------------------
    // 「WorkBuddy 是否在运行」两段式判定（tasklist 优先 + PowerShell 兜底）
    //
    // 真实外部进程调用被注入成闭包，所以这些用例在三个平台上都能跑：
    // `workbuddy_running_with` 的判定逻辑与生产完全同源（同一份解析 + 精确过滤），
    // 差别只是 stdout 来自夹具而不是 PowerShell。
    // ------------------------------------------------------------------

    /// 一行 tasklist 命中的假数据：判定只看「集合是否为空」，exe 路径无关。
    fn running_hit_row(pid: u32, name: &str) -> WindowsProcessRow {
        WindowsProcessRow {
            pid,
            name: name.to_string(),
            exe_path: None,
        }
    }

    /// 本机真实存在、且**不是** WorkBuddy 客户端的相似映像。
    ///
    /// 必须始终保持「判为未运行」：误判成运行中会让页头常亮、切号去关别人的进程、
    /// 会话复制被误拦（客户端持锁的判定反了）。
    const LOOKALIKE_IMAGES: [&str; 8] = [
        "workbuddy-cu",
        "workbuddy-cua",
        "workbuddy-shift",
        "workbuddy-shift-desktop",
        "crashpad_handler",
        "MyWorkBuddy-app",
        "notworkbuddy-app",
        "WorkBuddy Helper",
    ];

    /// PowerShell stdout 夹具：`Id|ProcessName|Path`，一行一个进程。
    fn ps_stdout_fixture(rows: &[(u32, &str)]) -> String {
        rows.iter()
            .map(|(pid, name)| format!("{pid}|{name}|"))
            .collect::<Vec<String>>()
            .join("\r\n")
    }

    /// 情形 1（本次修复的目标）：tasklist 偶发返回空集，但 PowerShell 确认客户端在跑
    /// → 必须判为运行中。此前这里返回 false，页头误报「未运行」，切号还会跳过
    /// 「关闭客户端」，随后的会话文件复制在客户端持锁时失败。
    #[test]
    fn running_falls_back_to_ps_when_tasklist_is_empty() {
        let stdout = ps_stdout_fixture(&[
            // 国内版真正运行的是 versions\<ver>\WorkBuddy-app.exe（本机实测形态）。
            (9001, "WorkBuddy-app"),
            (9002, "WorkBuddy-app"),
        ]);
        let running = workbuddy_running_with(WbVariant::Cn, &[], || Some(stdout));
        assert!(
            running,
            "tasklist 空集 + PowerShell 命中必须判为运行中（假阴性修复点）"
        );

        // 另一档位不因国内版的进程而命中（两档位互不干扰）。
        let stdout = ps_stdout_fixture(&[(9001, "WorkBuddy-app")]);
        assert!(
            !workbuddy_running_with(WbVariant::Ai, &[], || Some(stdout)),
            "国际版不得因国内版进程命中"
        );
        // 国际版自己的运行名命中。
        let stdout = ps_stdout_fixture(&[(9003, "WorkBuddyAI")]);
        assert!(
            workbuddy_running_with(WbVariant::Ai, &[], || Some(stdout)),
            "国际版自己的进程必须命中"
        );
    }

    /// 情形 2：PowerShell 不可用 / 超时（`None`）/ 输出无法解析 → 回落 tasklist 的结论
    /// （未运行）。不返回 `Err`、不 panic、不阻塞调用方。
    #[test]
    fn running_falls_back_to_tasklist_conclusion_when_ps_fails() {
        // PowerShell 起不来或超时被 kill：`ps_output` 返回 None。
        assert!(
            !workbuddy_running_with(WbVariant::Cn, &[], || None),
            "PS 超时 / 不可用时必须回落 tasklist 的结论（未运行），且不 panic"
        );
        // 输出无法解析（PowerShell 报了本地化的错误文本、或被代码页搞成乱码）。
        assert!(
            !workbuddy_running_with(WbVariant::Cn, &[], || Some(
                "Get-Process : 找不到名为“WorkBuddy”的进程。".to_string()
            )),
            "无法解析的输出不得被当成运行中"
        );
        // 空输出（脚本正常返回但没有匹配进程）。
        assert!(
            !workbuddy_running_with(WbVariant::Cn, &[], || Some(String::new())),
            "空输出 = 没在运行"
        );
    }

    /// 情形 3：tasklist 已命中 → 运行中，且**根本不调用** PowerShell。
    ///
    /// 页头每几秒轮询一次；给每次轮询都挂一个 PowerShell 冷启动（实测 200~600ms）
    /// 会让页头明显变慢，所以这条路径必须一个字都不碰 PS。
    #[test]
    fn running_never_calls_ps_when_tasklist_hits() {
        let mut called = false;
        let running = workbuddy_running_with(
            WbVariant::Cn,
            &[running_hit_row(9101, "WorkBuddy-app.exe")],
            || {
                called = true;
                // 故意返回「没在运行」：若判定逻辑误用兜底结果，测试会失败。
                None
            },
        );
        assert!(running, "tasklist 命中即运行中");
        assert!(!called, "tasklist 命中时不得调用 PowerShell 兜底");

        // 非空集合的极端情况（只有一行）也走同一分支。
        let mut called = false;
        assert!(workbuddy_running_with(
            WbVariant::Ai,
            &[running_hit_row(9102, "WorkBuddyAI.exe")],
            || {
                called = true;
                Some(String::new())
            },
        ));
        assert!(!called, "tasklist 命中时不得调用 PowerShell 兜底");
    }

    /// 负向样本：PowerShell 兜底路径同样必须忽略相似映像。
    ///
    /// 8 条样本逐一混进一份「看起来很像」的 stdout：只要有一条被判成运行中，
    /// 页头就会常亮、切号会去关别人的进程。
    #[test]
    fn ps_fallback_never_matches_lookalike_images() {
        for variant in WbVariant::ALL {
            for name in LOOKALIKE_IMAGES {
                // 带 .exe 与不带 .exe 两种形态都要挡掉（PS 的 ProcessName 不带后缀，
                // 但路径里的文件名带）。
                for shaped in [name.to_string(), format!("{name}.exe")] {
                    let stdout = format!("7777|{shaped}|C:\\Tools\\{shaped}");
                    assert!(
                        !workbuddy_running_with(variant, &[], || Some(stdout.clone())),
                        "{shaped} 不得在 {variant:?} 的 PowerShell 兜底路径上命中"
                    );
                }
            }
        }
        // 混一批：相似映像 + 真实客户端，仍然只因真实客户端命中。
        let mut rows: Vec<(u32, &str)> = Vec::new();
        for (i, name) in LOOKALIKE_IMAGES.iter().enumerate() {
            rows.push((7000 + i as u32, name));
        }
        let only_lookalikes = ps_stdout_fixture(&rows);
        assert!(
            !workbuddy_running_with(WbVariant::Cn, &[], || Some(only_lookalikes)),
            "全部是相似映像时不得命中"
        );
        rows.push((8888, "WorkBuddy"));
        let mixed = ps_stdout_fixture(&rows);
        assert!(
            workbuddy_running_with(WbVariant::Cn, &[], || Some(mixed)),
            "相似映像混入真实客户端时必须命中（正向对照）"
        );
    }

    /// PowerShell 脚本必须用**精确名字**列表，不得出现通配 / 模糊匹配。
    ///
    /// 本机同时存在 `workbuddy-cu` / `workbuddy-cua` / `workbuddy-shift-desktop`，
    /// 一旦有人把 `-Name` 改成 `-like "workbuddy*"`，页头与切号会一起误判。
    #[test]
    fn ps_script_uses_exact_names_without_wildcards() {
        for variant in WbVariant::ALL {
            let script = windows_ps_process_rows_script(variant);
            for expected in variant.windows_process_image_names() {
                assert!(
                    script.contains(expected),
                    "{variant:?} 的脚本必须按名探测 {expected}: {script}"
                );
            }
            // `-Name` 的参数列表 = 精确名字，逗号分隔。
            assert!(
                script.contains(&format!(
                    "-Name {} ",
                    variant.windows_process_image_names().join(",")
                )),
                "脚本的 -Name 必须是精确名字列表: {script}"
            );
            assert!(
                !script.contains("-like"),
                "不得使用 -like 模糊匹配: {script}"
            );
            assert!(
                !script.contains("-match"),
                "不得使用 -match 正则匹配: {script}"
            );
            assert!(
                !script.contains('*'),
                "不得出现通配符（通配会命中 workbuddy-cu / workbuddy-shift）: {script}"
            );
            assert!(
                !script.to_ascii_lowercase().contains("workbuddy*"),
                "不得出现前缀通配: {script}"
            );
        }
    }

    // ------------------------------------------------------------------
    // Toolhelp32（issue #73 / T15）：不产生子进程的进程枚举
    //
    // 判定逻辑本身（映像名过滤、快照优先的决策）在 `toolhelp::tests` 里跨平台覆盖；
    // 这一组只在 Windows 上跑，测的是「真的调 Win32 时」的耗时与行为。
    // ------------------------------------------------------------------

    /// 耗时对比：Toolhelp32 快照（新）vs `tasklist` 逐个映像名（旧），并断言单次判定 < 50ms。
    ///
    /// 这条用例同时是 T15 的取证入口：`cargo test ... -- --nocapture` 会打印实测毫秒数，
    /// 直接落进证据 txt。**不依赖本机是否真的装了客户端**（快照与 tasklist 都不看命中）。
    #[cfg(target_os = "windows")]
    #[test]
    fn toolhelp_snapshot_is_far_cheaper_than_tasklist_and_under_50ms() {
        use std::time::Instant;

        // 预热：首次调用含 kernel32 相关初始化，不能算进稳态耗时。
        let warm = toolhelp::snapshot_image_rows().expect("Toolhelp32 快照必须可用");
        assert!(!warm.is_empty(), "进程快照至少要包含本进程");

        const ROUNDS: u32 = 3;
        let started = Instant::now();
        for _ in 0..ROUNDS {
            let rows = toolhelp::snapshot_image_rows().expect("Toolhelp32 快照必须可用");
            assert!(!rows.is_empty());
        }
        let toolhelp_ms = started.elapsed().as_secs_f64() * 1000.0 / f64::from(ROUNDS);

        // 旧实现：对每个运行名各起一次 `tasklist`（国内版两个名字）。
        let started = Instant::now();
        for exe in windows_process_exe_names(WbVariant::Cn) {
            let _ = windows_tasklist_image_rows(&exe);
        }
        let tasklist_ms = started.elapsed().as_secs_f64() * 1000.0;

        eprintln!(
            "[T15] 单次运行判定：Toolhelp32 {toolhelp_ms:.2} ms / tasklist（{} 个映像名）{tasklist_ms:.2} ms",
            windows_process_exe_names(WbVariant::Cn).len()
        );
        assert!(
            toolhelp_ms < 50.0,
            "Toolhelp32 单次判定必须 < 50ms（实测 {toolhelp_ms:.2} ms）"
        );
        assert!(
            toolhelp_ms < tasklist_ms,
            "Toolhelp32（{toolhelp_ms:.2} ms）必须快于 tasklist（{tasklist_ms:.2} ms）"
        );
    }

    /// 快照枚举在真机上认得出本进程自己（正向对照：不是「永远返回空表」的实现）。
    #[cfg(target_os = "windows")]
    #[test]
    fn toolhelp_snapshot_contains_this_process() {
        let rows = toolhelp::snapshot_image_rows().expect("Toolhelp32 快照必须可用");
        let self_pid = std::process::id();
        assert!(
            rows.iter().any(|(pid, _)| *pid == self_pid),
            "快照里必须有本进程 {self_pid}，否则后面所有过滤都建立在空表上"
        );
        // 过滤必须把本进程排除掉（映像名恰好是 WorkBuddy 时也不能算「客户端在跑」）。
        assert!(
            toolhelp::workbuddy_rows_from_images(&rows, WbVariant::Cn)
                .iter()
                .all(|row| row.pid != self_pid)
        );
    }

    /// `QueryFullProcessImageNameW`：对**本进程**必须能取到路径（权限一定够），
    /// 且路径指向一个真实存在的 exe。
    #[cfg(target_os = "windows")]
    #[test]
    fn toolhelp_full_path_of_self_is_resolvable() {
        let path = toolhelp::full_process_image_path(std::process::id())
            .expect("取本进程完整路径必须成功");
        assert!(path.is_file(), "取到的路径必须真实存在: {}", path.display());
        assert_eq!(
            path.extension().and_then(|ext| ext.to_str()).map(str::to_ascii_lowercase),
            Some("exe".to_string())
        );
        // 不存在的 PID：返回 None 而不是 panic / 假路径。
        assert!(toolhelp::full_process_image_path(u32::MAX).is_none());
    }

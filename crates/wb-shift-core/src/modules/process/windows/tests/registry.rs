    /// Uninstall 分支：DisplayName 命中档位匹配、DisplayIcon 指向自定义目录 exe
    /// （带 `,0` 图标索引形态）。
    #[cfg(target_os = "windows")]
    #[test]
    fn windows_registry_probe_resolves_custom_dir_uninstall_entry() {
        if !registry_tests_enabled() {
            return;
        }
        let _guard = REGISTRY_PROBE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut fx = RegistryProbeFixture::new("uninstall");
        let exe = fx.stub_exe(&fx.dir, "WorkBuddy.exe");
        let key = format!(
            r"{TEST_UNINSTALL_ROOT}\workbuddy-shift-probe-uninstall-{}",
            std::process::id()
        );
        fx.write_uninstall(&key, "WorkBuddy", &format!("\"{}\",0", exe.display()));

        let cands = probe_candidates_for_test(WbVariant::Cn);
        assert!(
            cands.iter().any(|p| p == &exe),
            "Uninstall DisplayIcon 未解析出自定义目录 exe（期望 {}）: 候选={cands:?}",
            exe.display()
        );

        fx.cleanup_and_verify(&[WbVariant::Cn]);
    }

    /// App Paths 分支：默认值指向自定义目录 exe。
    #[cfg(target_os = "windows")]
    #[test]
    fn windows_registry_probe_resolves_custom_dir_app_paths_entry() {
        if !registry_tests_enabled() {
            return;
        }
        let _guard = REGISTRY_PROBE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut fx = RegistryProbeFixture::new("app-paths");
        let exe = fx.stub_exe(&fx.dir, "WorkBuddy.exe");
        fx.write_app_paths("WorkBuddy.exe", &exe.to_string_lossy());

        let cands = probe_candidates_for_test(WbVariant::Cn);
        assert!(
            cands.iter().any(|p| p == &exe),
            "App Paths 默认值未解析出自定义目录 exe（期望 {}）: 候选={cands:?}",
            exe.display()
        );

        fx.cleanup_and_verify(&[WbVariant::Cn]);
    }

    /// 档位隔离：CN/AI 合成项并存时互不串档。
    #[cfg(target_os = "windows")]
    #[test]
    fn windows_registry_probe_isolates_variants() {
        if !registry_tests_enabled() {
            return;
        }
        let _guard = REGISTRY_PROBE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut fx = RegistryProbeFixture::new("variants");
        let cn_dir = fx.subdir("cn");
        let ai_dir = fx.subdir("ai");
        let cn_exe = fx.stub_exe(&cn_dir, "WorkBuddy.exe");
        let ai_exe = fx.stub_exe(&ai_dir, "WorkBuddyAI.exe");

        let pid = std::process::id();
        fx.write_uninstall(
            &format!(r"{TEST_UNINSTALL_ROOT}\workbuddy-shift-probe-cn-{pid}"),
            "WorkBuddy",
            &format!("\"{}\",0", cn_exe.display()),
        );
        fx.write_uninstall(
            &format!(r"{TEST_UNINSTALL_ROOT}\workbuddy-shift-probe-ai-{pid}"),
            "WorkBuddyAI",
            &format!("\"{}\",0", ai_exe.display()),
        );
        fx.write_app_paths("WorkBuddyAI.exe", &ai_exe.to_string_lossy());

        let cn = probe_candidates_for_test(WbVariant::Cn);
        assert!(
            cn.iter().any(|p| p == &cn_exe),
            "CN 未解析出自定义目录 exe: 候选={cn:?}"
        );
        assert!(
            !cn.iter().any(|p| p.starts_with(&ai_dir)),
            "CN 档位串到国际版合成目录: 候选={cn:?}"
        );

        let ai = probe_candidates_for_test(WbVariant::Ai);
        assert!(
            ai.iter().any(|p| p == &ai_exe),
            "AI 未解析出自定义目录 exe: 候选={ai:?}"
        );
        assert!(
            !ai.iter().any(|p| p.starts_with(&cn_dir)),
            "AI 档位串到国内版合成目录: 候选={ai:?}"
        );

        fx.cleanup_and_verify(&WbVariant::ALL);
    }

    /// 自排除：指向 workbuddy-shift.exe 的条目不得被命中。
    #[cfg(target_os = "windows")]
    #[test]
    fn windows_registry_probe_excludes_self_entries() {
        if !registry_tests_enabled() {
            return;
        }
        let _guard = REGISTRY_PROBE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut fx = RegistryProbeFixture::new("self");
        let self_exe = fx.stub_exe(&fx.dir, "workbuddy-shift.exe");
        let real_exe = fx.stub_exe(&fx.dir, "WorkBuddy.exe");

        let pid = std::process::id();
        // DisplayName 故意写成档位名：确保条目被探测脚本输出，由解析层的自排除拦截。
        fx.write_uninstall(
            &format!(r"{TEST_UNINSTALL_ROOT}\workbuddy-shift-probe-self-{pid}"),
            "WorkBuddy",
            &self_exe.to_string_lossy(),
        );
        fx.write_uninstall(
            &format!(r"{TEST_UNINSTALL_ROOT}\workbuddy-shift-probe-real-{pid}"),
            "WorkBuddy",
            &real_exe.to_string_lossy(),
        );

        let cn = probe_candidates_for_test(WbVariant::Cn);
        assert!(
            cn.iter().any(|p| p == &real_exe),
            "对照组条目未被命中，无法证明探测链路工作: 候选={cn:?}"
        );
        assert!(
            !cn.iter().any(|p| p == &self_exe),
            "自排除失效，命中 workbuddy-shift.exe: 候选={cn:?}"
        );

        fx.cleanup_and_verify(&[WbVariant::Cn]);
    }

    // ------------------------------------------------------------------
    // R7-01：版本目录里的运行程序 → 启动器映射（纯逻辑 + 临时目录，三平台可跑）
    // ------------------------------------------------------------------

    /// 每个用例独立的临时目录，Drop 时删除（不会互相踩）。
    struct TempLayout {
        dir: PathBuf,
    }

    impl TempLayout {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "wb-shift-r7-launcher-{tag}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("创建临时目录失败");
            Self { dir }
        }
    }

    impl Drop for TempLayout {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn launcher_from_running_exe_maps_versioned_app_back_to_launcher() {
        let fx = TempLayout::new("hit");
        let ver_dir = fx.dir.join("versions").join("5.12.1");
        std::fs::create_dir_all(&ver_dir).expect("创建 versions 目录失败");
        let app = ver_dir.join("WorkBuddy-app.exe");
        std::fs::write(&app, b"").expect("写入合成 -app 失败");
        let launcher = fx.dir.join("WorkBuddy.exe");
        std::fs::write(&launcher, b"").expect("写入合成启动器失败");

        assert_eq!(
            launcher_from_running_exe(&app),
            Some(launcher),
            "versions 布局必须映射回启动器（否则缓存被写成 -app，绕过版本管理）"
        );
    }

    #[test]
    fn launcher_from_running_exe_returns_none_when_launcher_or_layout_missing() {
        let fx = TempLayout::new("miss");
        let ver_dir = fx.dir.join("versions").join("5.12.1");
        std::fs::create_dir_all(&ver_dir).expect("创建 versions 目录失败");
        let app = ver_dir.join("WorkBuddy-app.exe");
        std::fs::write(&app, b"").expect("写入合成 -app 失败");
        // 启动器不存在 → 返回 None（调用方回退到缓存 / 注册表 / 兜底候选）。
        assert_eq!(launcher_from_running_exe(&app), None, "启动器缺失必须回退，不得返回 -app");

        // 非 versions 布局（程序直接放在根目录）。
        let flat = fx.dir.join("WorkBuddy-app.exe");
        std::fs::write(&flat, b"").expect("写入合成 -app 失败");
        assert_eq!(launcher_from_running_exe(&flat), None, "非 versions 布局不映射");

        // 非 -app 后缀一律不映射（本机真实存在的近似名）。
        assert_eq!(launcher_from_running_exe(&fx.dir.join("WorkBuddy.exe")), None);
        assert_eq!(launcher_from_running_exe(&fx.dir.join("workbuddy-cua.exe")), None);
        assert_eq!(
            launcher_from_running_exe(&fx.dir.join("workbuddy-shift-desktop.exe")),
            None
        );
    }

    /// 多字节文件名不得触发字节切片 panic（零 panic 约束）。
    ///
    /// 映像名来自外部进程列表，理论上可以是任意 UTF-8；旧实现用 `[len - 4..]`
    /// 直接切片，「日日.exe」这类名字会 panic 在 char boundary 上。
    #[test]
    fn launcher_from_running_exe_tolerates_multibyte_names() {
        let fx = TempLayout::new("utf8");
        let ver_dir = fx.dir.join("versions").join("1.0.0");
        std::fs::create_dir_all(&ver_dir).expect("创建 versions 目录失败");
        for name in ["日日.exe", "日日-app.exe", "日日-app", "app", "-app"] {
            let p = ver_dir.join(name);
            std::fs::write(&p, b"").expect("写入合成文件失败");
            assert_eq!(
                launcher_from_running_exe(&p),
                None,
                "{name} 不得映射（也没有对应启动器）"
            );
        }
    }

    // ------------------------------------------------------------------
    // R7-04：注册表测试残留判定与清理决策（纯函数，三平台可跑）
    // ------------------------------------------------------------------

    #[test]
    fn probe_leftover_requires_both_temp_prefix_and_probe_dir_name() {
        let temp = Path::new(r"C:\Users\DELL\AppData\Local\Temp");
        let real_leftover = r"C:\Users\DELL\AppData\Local\Temp\workbuddy-shift-registry-probe-app-paths-47220\WorkBuddy.exe";
        assert!(is_probe_leftover_at(real_leftover, temp), "本机实测的残留形态必须命中");
        assert!(
            is_probe_leftover_at(&real_leftover.replace('\\', "/").to_ascii_lowercase(), temp),
            "分隔符与大小写要归一"
        );
        assert!(
            !is_probe_leftover_at(r#""C:\Users\DELL\AppData\Local\Temp\x\WorkBuddy.exe""#, temp),
            "无 probe 目录名的带引号值不算残留"
        );

        // 只满足一个条件都不算：真实安装目录、非系统 TEMP、无 probe 前缀。
        for not_leftover in [
            r"C:\Program Files\WorkBuddy\WorkBuddy.exe",
            r"D:\WorkBuddy\WorkBuddy.exe",
            r"C:\Users\DELL\AppData\Local\Temp2\workbuddy-shift-registry-probe-x\WorkBuddy.exe",
            r"D:\Temp\workbuddy-shift-registry-probe-x\WorkBuddy.exe",
            r"C:\Users\DELL\AppData\Local\Temp\WorkBuddy\WorkBuddy.exe",
        ] {
            assert!(
                !is_probe_leftover_at(not_leftover, temp),
                "不得误判为残留: {not_leftover}"
            );
        }

        // 非 Windows 宿主（CI ubuntu）的 TEMP 是 /tmp，同一套规则要成立。
        assert!(is_probe_leftover_at(
            "/tmp/workbuddy-shift-registry-probe-x/WorkBuddy.exe",
            Path::new("/tmp")
        ));
        assert!(!is_probe_leftover_at(
            "/tmp/WorkBuddy/WorkBuddy.exe",
            Path::new("/tmp")
        ));
    }

    #[test]
    fn probe_leftover_uses_system_temp_dir_by_default() {
        let probe_dir = std::env::temp_dir().join("workbuddy-shift-registry-probe-default");
        let inside = probe_dir.join("WorkBuddy.exe");
        assert!(
            is_probe_leftover(&inside.to_string_lossy()),
            "默认入口必须用系统 TEMP 判定: {}",
            inside.display()
        );
    }

    #[test]
    fn cleanup_deletes_key_instead_of_restoring_leftover_default() {
        let probe = std::env::temp_dir()
            .join("workbuddy-shift-registry-probe-x")
            .join("WorkBuddy.exe");
        let probe_s = probe.to_string_lossy().into_owned();
        assert!(is_probe_leftover(&probe_s));

        assert_eq!(app_paths_cleanup_action(None), AppPathsCleanup::DeleteKey);
        assert_eq!(
            app_paths_cleanup_action(Some(&probe_s)),
            AppPathsCleanup::DeleteKey,
            "把残留写回去等于把垃圾永久传给下一轮"
        );
        assert_eq!(
            app_paths_cleanup_action(Some("   ")),
            AppPathsCleanup::DeleteKey
        );
        assert_eq!(
            app_paths_cleanup_action(Some(r"C:\Program Files\WorkBuddy\WorkBuddy.exe")),
            AppPathsCleanup::Restore(
                r"C:\Program Files\WorkBuddy\WorkBuddy.exe".to_string()
            ),
            "真实安装的原值必须写回，不能一删了之"
        );
    }

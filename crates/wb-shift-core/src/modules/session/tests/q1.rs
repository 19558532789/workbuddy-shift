// Q1：大文件流式化 / FastForward 追加写 / 崩溃注入（2026-12-08）。
//
// 默认测试只覆盖纯函数与小文件状态机；1.98 GB 实测与真实 kill 注入是 `#[ignore]`，
// 由 `deliverables/qa-2026-12-08/q1/run-bench.ps1` 单独拉起，避免日常 `cargo test` 写 4 GB 临时文件。

use std::path::PathBuf;
use std::process::{Command, Stdio};

/// 逐行改写与整篇改写必须逐字节一致（含 CRLF、末尾换行、末行无换行）。
#[test]
fn q1_rewrite_line_by_line_matches_whole_text() {
    let old = "11111111-2222-3333-4444-555555555555";
    let new = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    let text = [
        format!(
            r#"{{"type":"message","role":"assistant","sessionId":"{old}","timestamp":1,"content":"正文里有 {old} 但不能改"}}"#
        ),
        format!(
            r#"{{"type":"message","role":"user","sessionId":"{old}","timestamp":2,"_meta":{{"baggage":"codebuddy.session_id={old}"}}}}"#
        ),
        format!(
            r#"{{"type":"message","role":"assistant","sessionId":"{old}","timestamp":3,"status":"incomplete","content":"x"}}"#
        ),
    ]
    .join("\r\n")
        + "\r\n";

    let whole = crate::modules::rewrite::rewrite_ids_in_text(&text, old, new);
    let mut line_by_line = String::new();
    for segment in text.split_inclusive('\n') {
        let (core, suffix) = if let Some(core) = segment.strip_suffix("\r\n") {
            (core, "\r\n")
        } else if let Some(core) = segment.strip_suffix('\n') {
            (core, "\n")
        } else {
            (segment, "")
        };
        line_by_line.push_str(&crate::modules::rewrite::rewrite_ids_in_line(core, old, new));
        line_by_line.push_str(suffix);
    }
    assert_eq!(whole.as_ref(), line_by_line, "逐行改写必须与整篇改写逐字节一致");
    // 非 _meta 的正文里出现的 id 不得被改。
    assert!(line_by_line.contains(&format!("正文里有 {old} 但不能改")));
    // _meta 内的子串必须改。
    assert!(line_by_line.contains(&format!("codebuddy.session_id={new}")));
}

/// 空正文 / 末尾多个空行：流式读取必须与整份读取同口径（末尾空行不算记录）。
#[test]
fn q1_stream_ignores_trailing_blank_lines_like_full_read() {
    let cid = "11111111-2222-3333-4444-555555555555";
    let text = format!(
        "{}\n{}\n\n\n",
        json!({"type":"user","sessionId":cid,"text":"a"}),
        json!({"type":"assistant","sessionId":cid,"text":"b","status":"completed"})
    );
    let dir = std::env::temp_dir().join(format!("q1_trailing_{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("body.jsonl");
    std::fs::write(&path, &text).unwrap();
    let streamed = session_link::read_content_digests(&path, cid);
    let full = session_link::read_content_snapshot(&path, cid);
    let _ = std::fs::remove_dir_all(&dir);
    let (ContentState::Ready(a), ContentState::Ready(b)) = (streamed, full) else {
        panic!("两种读取都必须成功");
    };
    assert_eq!(a.normalized, b.normalized);
    assert_eq!(a.full_digest, b.full_digest);
}

/// 追加清单的三种现场：覆盖前长度 → PreSync；写入后完整长度 → Ours；半截尾段 → Unknown。
#[test]
fn q1_append_classify_distinguishes_three_crash_states() {
    let env = ready_env("q1-append-classify");
    let (group_id, token, target_id) = fast_forward_scene(&env);
    let prefix = body_bytes(&env, &target_id);
    install_block_update_trigger(&env);
    let report = sync(
        &env,
        "uid-b",
        &[selection(&group_id, &token, SyncMode::FastForward)],
    );
    assert_eq!(report["needsRecovery"], true, "{report}");
    drop_block_update_trigger(&env);

    let operation = session_link::pending_operations(&env.paths, WbVariant::Cn)
        .into_iter()
        .next()
        .expect("故障后必须保留未完成操作");
    let manifest_file = PathBuf::from(operation.backup.clone().expect("必须记录备份位置"));
    let backup_dir = manifest_file.parent().unwrap().to_path_buf();
    let manifest = load_sync_manifest(&backup_dir).expect("清单必须可读");
    let original_len = manifest.original_len.expect("追加清单必须记录覆盖前长度");
    let expected_len = manifest.expected_len.expect("追加清单必须记录写入后长度");
    let target = env.body_path(&target_id);

    // 完整新内容 = Ours。
    assert_eq!(
        std::fs::metadata(&target).unwrap().len(),
        expected_len,
        "DB 失败前正文已完整写入"
    );
    assert!(matches!(
        classify_sync_body(&target, &backup_dir, &manifest, ""),
        SyncBodyState::Ours
    ));

    // 覆盖前长度 = PreSync（模拟 seek 前 kill）。
    let file = std::fs::OpenOptions::new().write(true).open(&target).unwrap();
    file.set_len(original_len).unwrap();
    drop(file);
    assert!(matches!(
        classify_sync_body(&target, &backup_dir, &manifest, ""),
        SyncBodyState::PreSync
    ));
    assert_eq!(std::fs::read(&target).unwrap(), prefix);

    // 半截尾段 = Unknown，恢复必须拒绝覆盖，只能先回滚到 originalLen。
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&target)
        .unwrap();
    file.set_len(original_len + 7).unwrap();
    drop(file);
    assert!(matches!(
        classify_sync_body(&target, &backup_dir, &manifest, ""),
        SyncBodyState::Unknown(_)
    ));
    restore_sync_backup_body(&env.paths(), &backup_dir, &manifest).expect("追加回滚必须成功");
    assert_eq!(std::fs::read(&target).unwrap(), prefix, "回滚后必须逐字节等于覆盖前内容");
}

/// 追加崩溃：子进程在指定阶段挂起，父进程 kill 后恢复，目标只允许「完整旧版」或「完整新版」。
#[test]
fn q1_append_crash_injection_three_points() {
    for stage in ["before-seek", "mid-tail", "after-sync-all"] {
        crash_one_stage(stage);
    }
}

fn crash_one_stage(stage: &str) {
    let env = ready_env(&format!("q1-crash-{stage}"));
    let (_group_id, _token, target_id) = fast_forward_scene(&env);
    // 追加 3 MB 尾段：mid-tail 在写完第一个 1 MB 后挂起，kill 后必然是半截。
    append_padding_records(&env.body_path("sess-1"), "sess-1", 1000, 300, 10_000);
    let prefix = std::fs::read(env.body_path(&target_id)).unwrap();
    let full_source = std::fs::read(env.body_path("sess-1")).unwrap();
    let expected = crate::modules::rewrite::rewrite_ids_in_text(
        std::str::from_utf8(&full_source).unwrap(),
        "sess-1",
        &target_id,
    )
    .into_owned()
    .into_bytes();

    let preview = preview(&env, "uid-b");
    let group = &preview["groups"][0];
    assert_eq!(group["verdict"], "fastForward", "{preview}");
    let token = group["previewToken"].as_str().unwrap().to_string();
    let group_id = group["groupId"].as_str().unwrap().to_string();

    let exe = std::env::current_exe().expect("测试可执行文件路径");
    let mut child = Command::new(exe)
        .args([
            "--exact",
            "modules::session::tests::q1_crash_child",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("WB_SHIFT_Q1_ENV_ROOT", env.root.to_string_lossy().to_string())
        .env("WB_SHIFT_Q1_GROUP", &group_id)
        .env("WB_SHIFT_Q1_TOKEN", &token)
        .env("WB_SHIFT_Q1_TARGET", &target_id)
        .env("WB_SHIFT_Q1_CRASH_STAGE", stage)
        .env("WB_SHIFT_SYNC_LARGE_CONFIRM", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("启动崩溃注入子进程");

    let stdout = child.stdout.take().expect("子进程 stdout");
    let mut reader = std::io::BufReader::new(stdout);
    let mut line = String::new();
    let mut ready = false;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while std::time::Instant::now() < deadline {
        line.clear();
        use std::io::BufRead;
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        if line.contains(&format!("Q1_CRASH_READY {stage}")) {
            ready = true;
            break;
        }
    }
    child.kill().expect("kill 子进程");
    let _ = child.wait();
    assert!(ready, "子进程没有到达崩溃注入点 {stage}");

    // 目标此刻要么是完整旧版（seek 前 / 半截尾段），要么是完整新版（sync_all 后）。
    let now = std::fs::metadata(env.body_path(&target_id)).unwrap().len();
    assert!(
        now == prefix.len() as u64
            || now == expected.len() as u64
            || (stage == "mid-tail" && now > prefix.len() as u64 && now < expected.len() as u64),
        "kill 后目标长度只能是旧版 / 新版 / 半截尾段（{now}）"
    );

    let report = recover_pending_session_operations_at(&env.paths(), WbVariant::Cn);
    assert!(
        report.needs_recovery.is_empty(),
        "恢复后不得仍需要人工处理：{report:?}"
    );
    let after = std::fs::read(env.body_path(&target_id)).unwrap();
    if stage == "after-sync-all" {
        assert_eq!(after, expected, "sync_all 后 kill：恢复必须保留完整新版");
    }
    // 写入前/写入中 kill：恢复可以回滚到旧版，也可以把尾段补完到新版；两者都合法，
    // 但绝不允许半截尾行或重复尾行——下面按字节全等断言。
    assert!(
        after == prefix || after == expected,
        "恢复后只允许完整旧版或完整新版（stage={stage}, len={}, old={}, new={}）",
        after.len(),
        prefix.len(),
        expected.len()
    );
}

/// 子进程：只执行一次 FastForward 同步，并在指定阶段挂起等父进程 kill。
/// 正常不会跑到打印 DONE；父进程必须用 `--ignored --exact` 单独拉起。
#[test]
#[ignore = "崩溃注入子进程入口，由父测试拉起"]
fn q1_crash_child() {
    let root = PathBuf::from(std::env::var("WB_SHIFT_Q1_ENV_ROOT").expect("缺少环境根"));
    let group_id = std::env::var("WB_SHIFT_Q1_GROUP").expect("缺少 group");
    let token = std::env::var("WB_SHIFT_Q1_TOKEN").expect("缺少 token");
    let target_id = std::env::var("WB_SHIFT_Q1_TARGET").expect("缺少 target");
    let env = Env::from_root(root);
    let report = sync(
        &env,
        "uid-b",
        &[selection(&group_id, &token, SyncMode::FastForward)],
    );
    println!("Q1_CRASH_CHILD_DONE target={target_id} {report}");
}

fn append_padding_records(path: &std::path::Path, cid: &str, from: usize, count: usize, pad: usize) {
    use std::io::Write;
    // 目标前缀按夹具约定以 `\n` 结尾，直接追加即可；绝不能把 1.95 GB 读进内存再写回，
    // 那会把 P0 的内存峰值算成测试脚手架，而不是被测代码。
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .unwrap();
    for index in from..from + count {
        let line = json!({
            "type": "assistant",
            "sessionId": cid,
            "index": index,
            "text": "x".repeat(pad),
            "status": "completed"
        })
        .to_string();
        writeln!(file, "{line}").unwrap();
    }
    file.sync_all().unwrap();
}

/// 旧清单（没有 originalLen / expectedLen / originalRawDigest / preSyncLen）必须继续走整写恢复。
#[test]
fn q1_old_manifest_without_append_fields_still_restores_full_body() {
    let env = ready_env("q1-old-manifest");
    let report = copy(&env, "uid-b", &["sess-1"]);
    let target_id = env.first_copy_id(&report);
    append_records(&env.body_path("sess-1"), "sess-1", 10, 2);
    append_records(&env.body_path(&target_id), &target_id, 20, 2);
    let target_before = body_bytes(&env, &target_id);
    let group = preview(&env, "uid-b")["groups"][0].clone();
    let group_id = group["groupId"].as_str().unwrap();
    let token = group["previewToken"].as_str().unwrap();

    install_block_update_trigger(&env);
    let applied = sync(
        &env,
        "uid-b",
        &[selection(group_id, token, SyncMode::Overwrite)],
    );
    assert_eq!(applied["needsRecovery"], true, "{applied}");
    drop_block_update_trigger(&env);

    let operation = session_link::pending_operations(&env.paths, WbVariant::Cn)
        .into_iter()
        .next()
        .expect("故障后必须保留未完成操作");
    let manifest_file = PathBuf::from(operation.backup.clone().expect("必须记录备份位置"));
    let backup_dir = manifest_file.parent().unwrap().to_path_buf();
    let text = std::fs::read_to_string(&manifest_file).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    for key in ["originalLen", "originalRawDigest", "expectedLen", "preSyncLen"] {
        value.as_object_mut().unwrap().remove(key);
    }
    std::fs::write(&manifest_file, serde_json::to_string_pretty(&value).unwrap()).unwrap();
    let manifest = load_sync_manifest(&backup_dir).expect("旧清单必须能解析");
    assert_eq!(manifest.original_len, None);
    assert_eq!(manifest.expected_len, None);
    assert!(manifest.target.body_file.is_some(), "旧清单必须保留整份目标备份");

    restore_sync_backup_body(&env.paths(), &backup_dir, &manifest)
        .expect("旧清单必须按整写路径恢复");
    assert_eq!(
        std::fs::read(env.body_path(&target_id)).unwrap(),
        target_before,
        "旧清单恢复必须还原覆盖前全文"
    );
}

// ---------------------------------------------------------------------------
// 1.98 GB 实测（#[ignore]，由 run-bench.ps1 单独执行并采样 private bytes）
// ---------------------------------------------------------------------------

/// 1.98 GB / 252,219 行 FastForward：目标只追加约 27 MB，计时只包住 `sync`。
#[test]
#[ignore = "1.98GB 实测：由 run-bench.ps1 单独执行"]
fn q1_big_fast_forward_bench() {
    run_big_bench("fastForward");
}

/// 1.98 GB 全量覆盖：P0 流式写，计时只包住 `sync`。
#[test]
#[ignore = "1.98GB 实测：由 run-bench.ps1 单独执行"]
fn q1_big_overwrite_bench() {
    run_big_bench("overwrite");
}

fn run_big_bench(mode: &str) {
    unsafe {
        std::env::set_var("WB_SHIFT_SYNC_LARGE_CONFIRM", "1");
        // 默认 64MB 流式阈值已足够；显式写死，避免外部环境把开关关掉。
        std::env::set_var("WB_SHIFT_STREAM_VERIFY", "1");
    }
    let fixture_dir = PathBuf::from(
        std::env::var("WB_SHIFT_Q1_FIXTURE").expect("需要 WB_SHIFT_Q1_FIXTURE 指向 q1/fixture"),
    );
    let out = std::env::var("WB_SHIFT_Q1_OUT").unwrap_or_else(|_| "q1-bench.json".to_string());
    let target_fixture = fixture_dir.join("target-prefix-1.95gb.jsonl");
    let tail_fixture = fixture_dir.join("tail-3414.jsonl");

    let env = ready_env(&format!("q1-big-{mode}"));
    let report = copy(&env, "uid-b", &["sess-1"]);
    let target_id = env.first_copy_id(&report);
    let source_path = env.body_path("sess-1");
    let target_path = env.body_path(&target_id);

    // 目标 = 1.95 GB 前缀；来源 = 前缀 + 27 MB 尾段。
    std::fs::copy(&target_fixture, &target_path).unwrap();
    std::fs::copy(&target_fixture, &source_path).unwrap();
    {
        let mut source = std::fs::OpenOptions::new().append(true).open(&source_path).unwrap();
        let mut tail = std::fs::File::open(&tail_fixture).unwrap();
        std::io::copy(&mut tail, &mut source).unwrap();
        source.sync_all().unwrap();
    }

    // 目标前缀成为新的配对基线（copy 时代基线还指向小文件）。
    let t = std::time::Instant::now();
    let target_state = session_link::read_content_summary_masking(&target_path, &target_id, &[]);
    let ContentState::Ready(target_summary) = target_state else {
        panic!("目标前缀摘要读取失败：{target_state:?}");
    };
    eprintln!("Q1_STAGE baseline_target {:.1}s", t.elapsed().as_secs_f64());
    let pair_ref = env.store().groups[0].pair_bases[0].baseline_ref.clone();
    session_link::save_baseline(&env.paths(), &pair_ref, &target_summary.normalized).unwrap();
    eprintln!("Q1_STAGE baseline_saved {:.1}s", t.elapsed().as_secs_f64());

    if mode == "overwrite" {
        // 目标在基线之后又多了一条自己的记录：预览必须是 diverge，才允许「以此为准」。
        append_padding_records(&target_path, &target_id, 999_999, 1, 7000);
    }

    let preview_report = preview(&env, "uid-b");
    eprintln!("Q1_STAGE preview {:.1}s", t.elapsed().as_secs_f64());
    let group = &preview_report["groups"][0];
    let expected_verdict = if mode == "fastForward" { "fastForward" } else { "diverge" };
    assert_eq!(group["verdict"], expected_verdict, "{preview_report}");
    let group_id = group["groupId"].as_str().unwrap().to_string();
    let token = group["previewToken"].as_str().unwrap().to_string();

    let source_bytes = std::fs::metadata(&source_path).unwrap().len();
    let target_bytes_before = std::fs::metadata(&target_path).unwrap().len();
    let env_bytes_before = dir_size(&env.root);
    let started = std::time::Instant::now();
    let sync_peak = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let sync_running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let watcher = {
        let peak = sync_peak.clone();
        let running = sync_running.clone();
        std::thread::spawn(move || {
            use std::sync::atomic::Ordering;
            while running.load(Ordering::Relaxed) {
                let current = current_private_bytes();
                peak.fetch_max(current, Ordering::Relaxed);
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        })
    };
    let sync_mode = if mode == "fastForward" {
        SyncMode::FastForward
    } else {
        SyncMode::Overwrite
    };
    let report = sync(
        &env,
        "uid-b",
        &[selection(&group_id, &token, sync_mode)],
    );
    sync_running.store(false, std::sync::atomic::Ordering::Relaxed);
    let _ = watcher.join();
    let elapsed = started.elapsed();
    let sync_peak_mb = sync_peak.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1048576.0;
    eprintln!("Q1_STAGE sync {:.1}s", elapsed.as_secs_f64());
    assert!(
        report["errors"].as_array().unwrap().is_empty(),
        "同步失败：{report}"
    );
    assert_eq!(report["synced"].as_array().unwrap().len(), 1, "{report}");

    let target_bytes_after = std::fs::metadata(&target_path).unwrap().len();
    let target_lines = count_lines(&target_path);
    let last_timestamp = last_timestamp_of(&target_path);
    let after = preview(&env, "uid-b");
    assert_eq!(after["groups"][0]["verdict"], "identical", "{after}");
    assert_eq!(target_bytes_after, source_bytes, "改写后字节数应与来源一致（id 等长）");
    assert_eq!(target_lines, 252_219, "目标行数必须与来源一致");
    assert_eq!(last_timestamp, Some(1_700_000_000_000 + 252_218_i64 * 1000));

    let written = target_bytes_after.saturating_sub(target_bytes_before);
    let env_bytes_after = dir_size(&env.root);
    let expected_write = if mode == "fastForward" {
        written
    } else {
        target_bytes_after
    };
    let metric = json!({
        "mode": mode,
        "elapsedSeconds": elapsed.as_secs_f64(),
        "sourceBytes": source_bytes,
        "targetBytesBefore": target_bytes_before,
        "targetBytesAfter": target_bytes_after,
        "targetBytesWritten": written,
        "effectiveWriteBytes": expected_write,
        "envRootBytesBefore": env_bytes_before,
        "envRootBytesAfter": env_bytes_after,
        "targetLines": target_lines,
        "verdict": report["synced"][0]["verdict"],
        "syncStatus": report["synced"][0]["status"],
        "peakWorkingSetMB": peak_working_set_mb(),
        "syncPeakPrivateMB": sync_peak_mb,
    });
    std::fs::create_dir_all(std::path::Path::new(&out).parent().unwrap_or(std::path::Path::new(".")))
        .ok();
    std::fs::write(&out, serde_json::to_string_pretty(&metric).unwrap()).unwrap();
    println!("Q1_BENCH {}", serde_json::to_string(&metric).unwrap());
}

fn count_lines(path: &std::path::Path) -> usize {
    use std::io::BufRead;
    let file = std::fs::File::open(path).unwrap();
    std::io::BufReader::with_capacity(1024 * 1024, file)
        .lines()
        .count()
}

fn dir_size(root: &std::path::Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(meta) = entry.metadata() {
                total += meta.len();
            }
        }
    }
    total
}

fn last_timestamp_of(path: &std::path::Path) -> Option<i64> {
    use std::io::{BufRead, Seek, SeekFrom};
    let mut file = std::fs::File::open(path).unwrap();
    let len = file.metadata().unwrap().len();
    let seek = len.saturating_sub(16 * 1024);
    file.seek(SeekFrom::Start(seek)).unwrap();
    let mut reader = std::io::BufReader::new(file);
    let mut line = String::new();
    let mut last = None;
    while reader.read_line(&mut line).unwrap_or(0) > 0 {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) {
            if let Some(ts) = value.get("timestamp").and_then(|value| value.as_i64()) {
                if ts > 0 {
                    last = Some(ts);
                }
            }
        }
        line.clear();
    }
    last
}

#[cfg(windows)]
fn current_private_bytes() -> u64 {
    // SAFETY: 只读本进程内存计数；失败时返回 0。
    unsafe {
        let mut counters = Q1ProcessMemoryCounters {
            cb: std::mem::size_of::<Q1ProcessMemoryCounters>() as u32,
            ..Default::default()
        };
        let ok = K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut counters,
            std::mem::size_of::<Q1ProcessMemoryCounters>() as u32,
        );
        if ok == 0 {
            0
        } else {
            counters.pagefile_usage as u64
        }
    }
}

#[cfg(not(windows))]
fn current_private_bytes() -> u64 {
    0
}

#[cfg(windows)]
fn peak_working_set_mb() -> f64 {
    // SAFETY: 只读本进程内存计数；失败时返回 0。
    unsafe {
        let mut counters = Q1ProcessMemoryCounters {
            cb: std::mem::size_of::<Q1ProcessMemoryCounters>() as u32,
            ..Default::default()
        };
        let ok = K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut counters,
            std::mem::size_of::<Q1ProcessMemoryCounters>() as u32,
        );
        if ok == 0 {
            0.0
        } else {
            counters.peak_working_set_size as f64 / 1048576.0
        }
    }
}

#[cfg(not(windows))]
fn peak_working_set_mb() -> f64 {
    0.0
}

#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct Q1ProcessMemoryCounters {
    cb: u32,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> *mut core::ffi::c_void;
    fn K32GetProcessMemoryInfo(
        process: *mut core::ffi::c_void,
        counters: *mut Q1ProcessMemoryCounters,
        cb: u32,
    ) -> i32;
}

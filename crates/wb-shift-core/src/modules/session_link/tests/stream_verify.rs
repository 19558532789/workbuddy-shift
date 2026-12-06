// A7 / D7：大文件流式写后校验的 parity 与失败用例。
//
// 目标：`stream_digests` 与 `read_content_snapshot` 在同一条正文上必须给出**逐字相同**的
// `full_digest` 与 `normalized`（含 `line_digests` / `comparable_line_digests`）；否则写后
// 校验会把刚写好的副本判成损坏。这里不构造 64MB 文件：阈值只决定「走哪条路径」，
// parity 与文件大小无关，小文件同样能覆盖逐行口径。

fn write_stream_file(name: &str, text: &str) -> (TempDir, std::path::PathBuf) {
    let dir = TempDir::new(name);
    let path = dir.path().join("body.jsonl");
    std::fs::write(&path, text).expect("写正文");
    (dir, path)
}

fn assert_parity(text: &str, own_id: &str) {
    let (_dir, path) = write_stream_file("stream_parity", text);
    let snapshot = match read_content_snapshot(&path, own_id) {
        ContentState::Ready(snapshot) => snapshot,
        other => panic!("整份读取失败：{other:?}"),
    };
    let streamed = stream_digests(&path, own_id).expect("流式读取失败");
    assert_eq!(streamed.full_digest, snapshot.full_digest, "full_digest 必须一致");
    assert_eq!(streamed.normalized, snapshot.normalized, "归一化摘要必须一致");
}

#[test]
fn stream_digests_matches_snapshot_on_plain_body() {
    let cid = "11111111-2222-3333-4444-555555555555";
    assert_parity(&sample_body(cid), cid);
}

#[test]
fn stream_digests_matches_snapshot_with_crlf_and_trailing_newlines() {
    let cid = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    let text = format!(
        "{}\r\n{}\r\n",
        r#"{"type":"user","sessionId":"CID","text":"第一行"}"#.replace("CID", cid),
        r#"{"type":"assistant","sessionId":"CID","text":"第二行","status":"completed"}"#
            .replace("CID", cid)
    );
    assert_parity(&text, cid);
}

#[test]
fn stream_digests_rejects_blank_crlf_line_like_full_read() {
    let cid = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    let text = format!(
        "{}\r\n\r\n{}\r\n",
        r#"{"type":"user","sessionId":"CID","text":"第一行"}"#.replace("CID", cid),
        r#"{"type":"assistant","sessionId":"CID","text":"第二行"}"#.replace("CID", cid)
    );
    let (_dir, path) = write_stream_file("stream_blank_crlf", &text);
    assert!(stream_digests(&path, cid).is_err());
    assert!(matches!(
        read_content_snapshot(&path, cid),
        ContentState::Unavailable(_)
    ));
}

#[test]
fn stream_digests_matches_snapshot_with_meta_and_incomplete_signature() {
    let cid = "99999999-8888-7777-6666-555555555555";
    let text = [
        format!(
            r#"{{"type":"user","sessionId":"{cid}","text":"hi","_meta":{{"baggage":"codebuddy.session_id={cid}"}}}}"#
        ),
        format!(
            r#"{{"type":"message","role":"assistant","sessionId":"{cid}","status":"incomplete","text":"思考中"}}"#
        ),
        format!(
            r#"{{"type":"message","role":"assistant","sessionId":"{cid}","status":"completed","text":"完成","_meta":{{"incompleteNormalized":{{"reason":"copy normalize","at":"20260101-000000"}}}}}}"#
        ),
    ]
    .join("\n");
    assert_parity(&text, cid);
}

#[test]
fn stream_digests_rejects_broken_middle_line() {
    let cid = "11111111-2222-3333-4444-555555555555";
    let text = format!(
        "{}\n{{not-json}}\n{}\n",
        r#"{"type":"user","sessionId":"CID","text":"a"}"#.replace("CID", cid),
        r#"{"type":"assistant","sessionId":"CID","text":"b"}"#.replace("CID", cid)
    );
    let (_dir, path) = write_stream_file("stream_broken", &text);
    let streamed = stream_digests(&path, cid);
    assert!(streamed.is_err(), "坏行必须报错，不能静默成功");
    // 与整份读取同一类失败（都是 Unavailable），文案骨架包含行号。
    match read_content_snapshot(&path, cid) {
        ContentState::Unavailable(reason) => assert!(reason.contains("第 2 行"), "{reason}"),
        other => panic!("整份读取应失败：{other:?}"),
    }
}

#[test]
fn stream_digests_rejects_empty_body() {
    let (_dir, path) = write_stream_file("stream_empty", "\n\n");
    assert!(stream_digests(&path, "cid").is_err());
}

#[test]
fn read_content_digests_keeps_digests_but_drops_text() {
    let cid = "11111111-2222-3333-4444-555555555555";
    let text = sample_body(cid);
    let (_dir, path) = write_stream_file("stream_compact", &text);
    let full = match read_content_snapshot(&path, cid) {
        ContentState::Ready(snapshot) => snapshot,
        other => panic!("整份读取失败：{other:?}"),
    };
    match read_content_digests(&path, cid) {
        ContentState::Ready(digests) => {
            assert!(digests.text.is_empty(), "紧凑读取不得保留正文");
            assert_eq!(digests.full_digest, full.full_digest);
            assert_eq!(digests.normalized, full.normalized);
        }
        other => panic!("紧凑读取失败：{other:?}"),
    }
}

// ---------------------------------------------------------------------------
// A18 / A6 / A7 实测夹具：500MB 正文的流式摘要内存峰值。
//
// `#[ignore]`：默认测试不跑（会写 500MB 临时文件，约几十秒）。手动：
//   cargo test -p wb-shift-core --lib a18_measure_500mb -- --ignored --nocapture --test-threads=1
// 结果用于判断 A18 的触发条件：行摘要占用是否 >= 峰值的 30%。
// ---------------------------------------------------------------------------

#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct ProcessMemoryCounters {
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
        counters: *mut ProcessMemoryCounters,
        cb: u32,
    ) -> i32;
}

#[cfg(windows)]
fn process_memory() -> ProcessMemoryCounters {
    let mut counters = ProcessMemoryCounters {
        cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
        ..Default::default()
    };
    // SAFETY: 传本进程伪句柄与合法缓冲；失败时返回全 0，调用方按 0 处理。
    unsafe {
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut counters,
            std::mem::size_of::<ProcessMemoryCounters>() as u32,
        );
    }
    counters
}

#[test]
#[ignore = "500MB 实测：手动 --ignored 运行"]
#[cfg(windows)]
fn a18_measure_500mb_streaming_digest_peak() {
    use std::io::Write;

    let dir = TempDir::new("a18-500mb");
    let path = dir.path().join("body.jsonl");
    let cid = "11111111-2222-3333-4444-555555555555";
    // 每行约 1KB（贴近真实 jsonl 记录），约 50 万行 = 500MB。
    let filler = "x".repeat(900);
    let line = format!(
        r#"{{"type":"assistant","sessionId":"{cid}","text":"{filler}","status":"completed"}}"#
    );
    let target_bytes: u64 = 500 * 1024 * 1024;
    let baseline = process_memory();
    {
        let mut file = std::io::BufWriter::new(std::fs::File::create(&path).expect("建文件"));
        let mut written = 0u64;
        while written < target_bytes {
            file.write_all(line.as_bytes()).expect("写行");
            file.write_all(b"\n").expect("写换行");
            written += line.len() as u64 + 1;
        }
        file.flush().expect("flush");
    }
    let size = std::fs::metadata(&path).expect("metadata").len();

    let started = std::time::Instant::now();
    let digests = read_content_digests(&path, cid);
    let elapsed = started.elapsed();
    let after = process_memory();
    let ContentState::Ready(snapshot) = digests else {
        panic!("读取失败");
    };
    let digests = snapshot.normalized;
    let digest_bytes: usize = digests
        .line_digests
        .iter()
        .chain(digests.comparable_line_digests.iter().flatten())
        .map(|digest| digest.len() + std::mem::size_of::<String>())
        .sum();
    let peak_delta = after
        .peak_working_set_size
        .saturating_sub(baseline.peak_working_set_size);
    println!(
        "A18_MEASURE size_mb={:.1} lines={} elapsed_ms={} peak_delta_mb={:.1} digest_mb={:.1} digest_share={:.1}% ratio_to_body={:.2}",
        size as f64 / 1048576.0,
        digests.line_digests.len(),
        elapsed.as_millis(),
        peak_delta as f64 / 1048576.0,
        digest_bytes as f64 / 1048576.0,
        digest_bytes as f64 * 100.0 / peak_delta.max(1) as f64,
        peak_delta as f64 / size as f64,
    );
    assert!(
        peak_delta as f64 <= size as f64 * 1.5,
        "500MB 流式读取峰值必须 <= 1.5x 正文"
    );
    let _ = std::fs::remove_dir_all(dir.path());
}

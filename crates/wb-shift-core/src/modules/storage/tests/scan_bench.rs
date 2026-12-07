//! 存储扫描规模基准（手动，`#[ignore]`，需 `WB_SHIFT_SCAN_BENCH=1`）。
//!
//! 设计目的：在**同一台机器、同一块盘、同一份合成树**上对照 issue 报告里的
//! 「约 13,074 / 190,000 / 1,000,000 个文件项」三种规模，验证 `DirEntry` 元数据复用
//! 之后前台 scan 与受保护目录后台补算的真实耗时、文件/目录/字节计数与语义。
//!
//! 与 `bench.rs` 的区别：那个是「同屏多次遍历」的旧口径对照（20,301 文件、约 38s）；
//! 本文件只量 P0 的目录遍历与完整 `scan_at`，规模更大、结果可复用（构建一次、测多次）。
//!
//! 跑法（构建一次，改前/改后各测一轮）：
//! ```text
//! $env:WB_SHIFT_SCAN_BENCH = 1
//! $env:WB_SHIFT_SCAN_BENCH_MODE = "build"
//! $env:WB_SHIFT_SCAN_BENCH_SCALE = "190k"
//! $env:WB_SHIFT_SCAN_BENCH_ROOT = "D:\wb-shift-qa\2026-12-08\item4\fixtures"
//! cargo test -p wb-shift-core --lib storage_scan_scale_bench -- --ignored --nocapture --test-threads=1
//! （再把 MODE 改成 measure 重跑；同一夹具不删除）
//! ```
//!
//! 结果以 `BENCH_JSON ` 前缀打印一行 JSON，便于脚本采集；另打印人类可读摘要。
//! 夹具不自动删除（AGENTS/交接要求）：清理需先列清单并征得确认。

use super::super::protected::{self, SizeCache, SizeEntry};
use super::super::roots::{usage_of, StorageRoots, Usage};
use super::super::sessions_scan::{asset_ids, project_index};
use super::super::{invalidate_scan_cache, scan_at, sessions_payload};
use crate::modules::variant::WbVariant;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

const GATE_ENV: &str = "WB_SHIFT_SCAN_BENCH";
const MODE_ENV: &str = "WB_SHIFT_SCAN_BENCH_MODE";
const SCALE_ENV: &str = "WB_SHIFT_SCAN_BENCH_SCALE";
const ROOT_ENV: &str = "WB_SHIFT_SCAN_BENCH_ROOT";

const HINT: &str = "\
storage_scan_scale_bench 是手动规模基准，需要显式开关才会执行。
$env:WB_SHIFT_SCAN_BENCH = 1
$env:WB_SHIFT_SCAN_BENCH_MODE = \"build\"   # 或 measure
$env:WB_SHIFT_SCAN_BENCH_SCALE = \"13k\"    # 或 190k / 1m
$env:WB_SHIFT_SCAN_BENCH_ROOT = \"D:\\wb-shift-qa\\2026-12-08\\item4\\fixtures\"
cargo test -p wb-shift-core --lib storage_scan_scale_bench -- --ignored --nocapture --test-threads=1
没设开关直接失败（静默跳过会把 --ignored 报成通过而没量任何数字）。";

/// 一次合成树的计划：真实文件数、目录数、逻辑字节数、受保护目录清单。
struct Fixture {
    roots: StorageRoots,
    files: u64,
    dirs: u64,
    bytes: u64,
    protected: Vec<(String, PathBuf, u64, u64)>, // name, path, files, bytes
    build_ms: u128,
}

fn temp_root() -> PathBuf {
    std::env::var(ROOT_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            std::env::temp_dir().join(format!("wb-shift-scan-bench-{}", std::process::id()))
        })
}

fn scale() -> String {
    std::env::var(SCALE_ENV).unwrap_or_else(|_| "190k".to_string())
}

fn marker_path(base: &Path) -> PathBuf {
    base.join(".fixture-done.json")
}

fn create_session_assets(client: &Path) {
    // 190k 夹具的会话资产：file-history 13,000 个、artifact-index / changes-index /
    // changes-detail 各 1,000 个，目录/文件名都用会话 id，保证 22,000 个正文之外不产生
    // 额外的孤儿 id（真实客户端也是按会话 id 命名）。
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 12);
    let ids: Vec<String> = (0..22_000).map(project_id).collect();
    for name in [
        "artifact-index",
        "changes-index",
        "changes-detail",
        "file-history",
    ] {
        std::fs::create_dir_all(client.join(name)).expect("建会话资产目录");
    }
    let per_thread = ids.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for slice in ids.chunks(per_thread) {
            let client = client.to_path_buf();
            scope.spawn(move || {
                for id in slice {
                    if id.starts_with("p000-")
                        || id.starts_with("p001-")
                        || id.starts_with("p002-")
                        || id.starts_with("p003-")
                        || id.starts_with("p004-")
                    {
                        // 前 1,000 个（p000-000 … p004-199）：四类索引各一份。
                        std::fs::write(
                            client.join("artifact-index").join(format!("{id}.json")),
                            vec![b'a'; 512],
                        )
                        .expect("写产物索引");
                        std::fs::write(
                            client.join("changes-index").join(format!("{id}.json")),
                            vec![b'c'; 512],
                        )
                        .expect("写变更索引");
                        let detail = client.join("changes-detail").join(id);
                        std::fs::create_dir_all(&detail).expect("建变更明细");
                        std::fs::write(detail.join("f00000.bin"), vec![b'd'; 512])
                            .expect("写变更明细");
                    }
                }
            });
        }
    });
    // file-history：前 13,000 个会话，每个一个文件。
    let history_ids: Vec<String> = (0..13_000).map(project_id).collect();
    let per_thread = history_ids.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for slice in history_ids.chunks(per_thread) {
            let client = client.to_path_buf();
            scope.spawn(move || {
                for id in slice {
                    let dir = client.join("file-history").join(id);
                    std::fs::create_dir_all(&dir).expect("建文件历史");
                    std::fs::write(dir.join("f00000.bin"), vec![b'h'; 1_000]).expect("写文件历史");
                }
            });
        }
    });
}

fn create_projects(client: &Path, groups: usize, per_group: usize) {
    // 真实客户端按 `<项目>/<会话id>.jsonl` 命名，id 全局唯一；不能用 f00000 这种
    // 每目录重名的名字（`project_index` 的 map 按 stem 去重，会只剩一份）。
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 12);
    let chunk = groups.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for slice in (0..groups).collect::<Vec<_>>().chunks(chunk) {
            let client = client.to_path_buf();
            let slice: Vec<usize> = slice.to_vec();
            scope.spawn(move || {
                for group in slice {
                    let dir = client.join("projects").join(format!("d{group:04}"));
                    std::fs::create_dir_all(&dir).expect("建项目目录");
                    for index in 0..per_group {
                        let id = format!("p{group:03}-{index:03}");
                        write_sized(&dir.join(format!("{id}.jsonl")), 280_000);
                    }
                }
            });
        }
    });
}

/// 并行创建 `groups: (父目录, 子目录数, 每目录文件数, 文件字节, 扩展名)`。
fn create_groups(groups: &[(PathBuf, usize, usize, u64, &str)]) {
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 12);
    let chunk = groups.len().div_ceil(threads.max(1)).max(1);
    std::thread::scope(|scope| {
        for slice in groups.chunks(chunk) {
            scope.spawn(move || {
                for (dir, sub_dirs, per_dir, size, ext) in slice {
                    for sub in 0..*sub_dirs {
                        let parent = if *sub_dirs == 1 {
                            dir.clone()
                        } else {
                            dir.join(format!("d{sub:04}"))
                        };
                        std::fs::create_dir_all(&parent).expect("建目录");
                        for index in 0..*per_dir {
                            let path = parent.join(format!("f{index:05}.{ext}"));
                            write_sized(&path, *size);
                        }
                    }
                }
            });
        }
    });
}

fn write_sized(path: &Path, size: u64) {
    let file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(path)
        .expect("建文件");
    file.set_len(size).expect("设文件长度");
}

fn write_text(path: &Path, text: &str) {
    let mut file = File::create(path).expect("建文本文件");
    file.write_all(text.as_bytes()).expect("写文本");
}

fn create_db(path: &Path, session_count: u64) {
    let conn = Connection::open(path).expect("建库");
    conn.execute_batch(
        "CREATE TABLE sessions (
            id TEXT PRIMARY KEY, cwd TEXT NOT NULL, user_id TEXT NOT NULL,
            title TEXT, custom_title TEXT, status TEXT NOT NULL DEFAULT 'Completed',
            created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
            deleted_at INTEGER, is_playground INTEGER NOT NULL DEFAULT 0
        );",
    )
    .expect("建表");
    let tx = conn.unchecked_transaction().expect("开事务");
    for index in 0..session_count {
        let id = format!("p{:03}-{:03}", index / 200, index % 200);
        tx.execute(
            "INSERT INTO sessions (id, cwd, user_id, title, custom_title, created_at, updated_at, is_playground)
             VALUES (?1, 'D:/proj', 'u1', ?2, NULL, 1, 2, 0)",
            rusqlite::params![id, format!("标题 {index}")],
        )
        .expect("写行");
    }
    tx.commit().expect("提交");
}

fn project_id(index: u64) -> String {
    format!("p{:03}-{:03}", index / 200, index % 200)
}

fn build_fixture(base: &Path, scale: &str) -> Fixture {
    let started = Instant::now();
    std::fs::create_dir_all(base).expect("建夹具根");
    let store = base.join(".workbuddy-shift");
    let client = base.join(".workbuddy");
    let ai = base.join(".workbuddy-ai");
    std::fs::create_dir_all(&store).expect("建工具根");
    std::fs::create_dir_all(&client).expect("建客户端根");

    let mut groups: Vec<(PathBuf, usize, usize, u64, &str)> = Vec::new();
    let mut protected: Vec<(String, PathBuf, u64, u64)> = Vec::new();

    let (files, bytes) = match scale {
        "13k" => {
            // 13,074：100 个目录 × 130 + 74 个顶层文件；全部落在 `logs`（快扫保留目录）下，
            // 这样 `usage_index_deferred` 也会真实遍历，而不是把顶层目录整体延迟。
            let root = client.join("logs");
            std::fs::create_dir_all(&root).expect("建 logs");
            groups.push((root.clone(), 100, 130, 512, "bin"));
            for index in 0..74 {
                write_sized(&root.join(format!("top{index:03}.bin")), 512);
            }
            (13_074u64, 13_074u64 * 512)
        }
        "190k" => {
            // 形状对齐用户截图：projects 22,000 个正文（约 6 GB 逻辑大小）、file-history
            // 13,000、受保护目录 150,000、快扫保留目录 5,000。
            create_projects(&client, 110, 200); // file-history / 四类索引按会话 id 生成（见 create_session_assets）。
            for name in ["app", "binaries", "plugins"] {
                let path = client.join(name);
                groups.push((path.clone(), 250, 200, 1_000, "bin"));
                protected.push((name.to_string(), path, 50_000, 50_000 * 1_000));
            }
            groups.push((client.join("logs"), 20, 50, 512, "bin"));
            groups.push((client.join("traces"), 20, 50, 512, "bin"));
            // artifact-index / changes-index / changes-detail / file-history 由
            // create_session_assets 按会话 id 生成，不能再按 fNNNNN 建一套（会多出孤儿 id）。
            create_session_assets(&client);
            let total = 22_000u64 + 13_000 + 150_000 + 5_000;
            let total_bytes = 22_000u64 * 280_000
                + 13_000 * 1_000
                + 150_000 * 1_000
                + 1_000 * 512
                + 1_000 * 512
                + 1_000 * 512
                + 1_000 * 512
                + 1_000 * 512;
            (total, total_bytes)
        }
        "1m" => {
            // 百万项：200 个目录 × 5,000 个文件，全部在 `projects` 下（快扫保留目录）；
            // 文件名不是 `.jsonl`，`project_index` 只枚举、不建正文索引，专测遍历规模。
            groups.push((client.join("projects"), 200, 5_000, 128, "bin"));
            (1_000_000u64, 1_000_000u64 * 128)
        }
        other => panic!("未知 scale：{other}（支持 13k / 190k / 1m）"),
    };
    create_groups(&groups);
    // 目录数按实际遍历统计一次（只在构建阶段，不参与计时）。
    let mut dirs = 0_u64;
    let mut stack = vec![client.clone()];
    while let Some(dir) = stack.pop() {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    dirs += 1;
                    stack.push(entry.path());
                }
            }
        }
    }
    let mut files = files;
    let mut bytes = bytes;
    if scale == "190k" {
        create_db(&client.join("workbuddy.db"), 22_000);
        // SQLite 文件本身也是客户端根里的一个文件项，扫描会计入；期望值必须包含它。
        let meta = std::fs::metadata(client.join("workbuddy.db")).expect("读库元数据");
        files += 1;
        bytes += meta.len();
    }

    // 工具数据：关联主表 + 回收站少量文件（不属于客户端根 190k 计数）。
    write_text(&store.join("session_links.json"), "{\"groups\":[]}");
    let trash = store.join("trash/20260101-000000");
    std::fs::create_dir_all(&trash).expect("建回收站");
    for index in 0..10 {
        write_sized(&trash.join(format!("t{index:02}.bin")), 64);
    }

    let roots = StorageRoots::new(store, client, ai);
    Fixture {
        roots,
        files,
        dirs,
        bytes,
        protected,
        build_ms: started.elapsed().as_millis(),
    }
}

fn read_cache(fixture: &Fixture) -> SizeCache {
    let mut cache = SizeCache {
        at: protected::now_secs(),
        variant: "cn".to_string(),
        sizes: BTreeMap::new(),
    };
    for (name, _path, files, bytes) in &fixture.protected {
        cache.sizes.insert(
            protected::key("cn", name),
            SizeEntry {
                bytes: *bytes,
                files: *files,
            },
        );
    }
    cache
}

fn expect_usage(usage: Usage, fixture: &Fixture, label: &str) {
    assert_eq!(
        usage.files, fixture.files,
        "{label} 文件数不符：实际 {} 期望 {}",
        usage.files, fixture.files
    );
    assert_eq!(
        usage.bytes, fixture.bytes,
        "{label} 字节数不符：实际 {} 期望 {}",
        usage.bytes, fixture.bytes
    );
}

#[test]
#[ignore = "手动夹具诊断：需 WB_SHIFT_SCAN_BENCH=1 且夹具已 build"]
fn storage_scan_fixture_probe() {
    if std::env::var(GATE_ENV).ok().as_deref() != Some("1") {
        panic!("{HINT}");
    }
    let scale = scale();
    let base = temp_root().join(&scale);
    let marker_text = std::fs::read_to_string(marker_path(&base)).expect("夹具标记缺失");
    let marker: Value = serde_json::from_str(&marker_text).expect("夹具标记 JSON");
    let fixture = build_fixture_meta(&base, &marker);

    let projects = project_index(&fixture.roots.client_cn);
    let artifact = asset_ids(&fixture.roots.client_cn, "artifact-index", Some(".json"));
    let history = asset_ids(&fixture.roots.client_cn, "file-history", None);
    let changes_index = asset_ids(&fixture.roots.client_cn, "changes-index", Some(".json"));
    let changes_detail = asset_ids(&fixture.roots.client_cn, "changes-detail", None);
    let rows = Connection::open(fixture.roots.client_cn.join("workbuddy.db"))
        .ok()
        .and_then(|conn| {
            conn.query_row("SELECT COUNT(*) FROM sessions", [], |row| {
                row.get::<_, i64>(0)
            })
            .ok()
        })
        .unwrap_or(0);

    let mut ids: std::collections::HashSet<String> = projects.bodies.keys().cloned().collect();
    ids.extend(projects.sidecars.keys().cloned());
    ids.extend(artifact.iter().cloned());
    ids.extend(history.iter().cloned());
    ids.extend(changes_index.iter().cloned());
    ids.extend(changes_detail.iter().cloned());

    let extra: Vec<&String> = ids
        .iter()
        .filter(|id| history.contains(*id))
        .take(10)
        .collect();
    println!(
        "PROBE rows={rows} bodies={} sidecars={} artifact={} history={} changes_index={} changes_detail={} union={} sample_history={extra:?}",
        projects.bodies.len(),
        projects.sidecars.len(),
        artifact.len(),
        history.len(),
        changes_index.len(),
        changes_detail.len(),
        ids.len(),
    );
}

#[test]
#[ignore = "手动规模基准：需 WB_SHIFT_SCAN_BENCH=1，跑法见文件头"]
fn storage_scan_scale_bench() {
    if std::env::var(GATE_ENV).ok().as_deref() != Some("1") {
        panic!("{HINT}");
    }
    let mode = std::env::var(MODE_ENV).unwrap_or_else(|_| "measure".to_string());
    let scale = scale();
    let base = temp_root().join(&scale);
    println!("BENCH_SCALE {scale} MODE {mode} ROOT {}", base.display());

    if mode == "build" {
        let _ = std::fs::remove_dir_all(&base);
        let fixture = build_fixture(&base, &scale);
        // 记录实际计数：measure 阶段据此核对，且不重复遍历（遍历本身会污染缓存）。
        let marker = json!({
            "scale": scale,
            "files": fixture.files,
            "dirs": fixture.dirs,
            "bytes": fixture.bytes,
            "protected": fixture.protected.iter().map(|(name, _p, files, bytes)| {
                json!({"name": name, "files": files, "bytes": bytes})
            }).collect::<Vec<_>>(),
        });
        write_text(&marker_path(&base), &marker.to_string());
        println!(
            "BUILD_OK files={} dirs={} bytes={} elapsed_ms={}",
            fixture.files, fixture.dirs, fixture.bytes, fixture.build_ms
        );
        return;
    }

    let marker_text = std::fs::read_to_string(marker_path(&base)).expect(
        "夹具标记缺失：先跑 MODE=build（或用同一个 WB_SHIFT_SCAN_BENCH_ROOT 指向已建夹具）",
    );
    let marker: Value = serde_json::from_str(&marker_text).expect("夹具标记 JSON");
    assert_eq!(
        marker["scale"].as_str(),
        Some(scale.as_str()),
        "夹具规模与当前 scale 不一致"
    );
    let fixture = build_fixture_meta(&base, &marker);

    // 0) 冷启动前台口径：作废受保护项缓存后首次 `scan_at`。此时受保护大目录按 0 计并
    //    标 `protectedPending=true`，页面拿到的是可立即渲染的部分和；后台补算与最终完整
    //    结果分两步计时，对应现有 `protectedPending` 语义。
    let cold_clock = Instant::now();
    let cold_scan = scan_at(
        &fixture.roots,
        WbVariant::Cn,
        &fixture.roots.client_cn,
        true,
    );
    let cold_scan_ms = cold_clock.elapsed().as_millis();
    assert_eq!(
        cold_scan["protectedPending"], true,
        "冷启动首扫必须标注受保护项计算中"
    );
    println!("COLD_SCAN cold_scan_ms={cold_scan_ms} protectedPending=true");

    let cache = read_cache(&fixture);
    protected::save(&fixture.roots.store, &cache).expect("写受保护项缓存");

    // 三种口径：纯目录遍历（P0 的核心）、完整 scan_at（GET /api/storage/scan）、
    // 会话资产 payload（POST /api/storage/sessions，序列化全部 bundles）。
    let mut usage_best = u128::MAX;
    let mut scan_best = u128::MAX;
    let mut sessions_best = u128::MAX;
    let mut background_best = u128::MAX;
    let mut scan_value = Value::Null;
    let mut session_value = Value::Null;

    for round in 0..3 {
        // 1) 全部客户端根（含受保护目录）的一次单线程用量遍历。
        let clock = Instant::now();
        let usage = usage_of(&fixture.roots.client_cn);
        let ms = clock.elapsed().as_millis();
        usage_best = usage_best.min(ms);
        expect_usage(usage, &fixture, "usage_of(client)");

        // 2) 受保护目录的后台补算口径：`usage_of` 逐个顶层目录（与 protected 同调用）。
        let clock = Instant::now();
        let mut background = Usage::default();
        for (name, path, files, bytes) in &fixture.protected {
            let found = usage_of(path);
            assert_eq!(found.files, *files, "{name} 后台补算文件数");
            assert_eq!(found.bytes, *bytes, "{name} 后台补算字节数");
            background.add(found);
        }
        let bg_ms = clock.elapsed().as_millis();
        background_best = background_best.min(bg_ms);
        let expected_bg: u64 = fixture
            .protected
            .iter()
            .map(|(_, _, files, _)| *files)
            .sum();
        assert_eq!(background.files, expected_bg);

        // 3) 完整 scan（受保护项缓存已就绪，pending=false）。
        invalidate_scan_cache();
        let clock = Instant::now();
        let scan = scan_at(
            &fixture.roots,
            WbVariant::Cn,
            &fixture.roots.client_cn,
            false,
        );
        let scan_ms = clock.elapsed().as_millis();
        scan_best = scan_best.min(scan_ms);
        assert_eq!(
            scan["protectedPending"], false,
            "受保护项缓存必须就绪，否则总量是部分和"
        );
        let client_files = scan["roots"][1]["files"].as_u64().unwrap_or(0);
        assert!(
            client_files >= fixture.files,
            "scan 客户端根文件数少于夹具：{client_files} < {}",
            fixture.files
        );
        scan_value = scan;

        // 4) 会话资产 payload（包含全部 bundle 的序列化，前端拿到的就是这个）。
        let clock = Instant::now();
        let sessions = sessions_payload(&fixture.roots, WbVariant::Cn, &fixture.roots.client_cn);
        let sessions_ms = clock.elapsed().as_millis();
        sessions_best = sessions_best.min(sessions_ms);
        session_value = sessions;

        println!(
            "ROUND {round} usage_ms={ms} background_ms={bg_ms} scan_ms={scan_ms} sessions_ms={sessions_ms}"
        );
    }

    let scan_timings = &scan_value["timings"];
    let session_count = session_value["sessions"]
        .as_array()
        .map(|items| items.len())
        .unwrap_or(0);
    let expected_sessions = if scale == "190k" { 22_000 } else { 0 };
    assert_eq!(session_count, expected_sessions, "会话资产条数与夹具不符");

    println!(
        "BENCH_JSON {}",
        json!({
            "scale": scale,
            "root": base,
            "files": fixture.files,
            "dirs": fixture.dirs,
            "bytes": fixture.bytes,
            "usageMs": usage_best,
            "coldScanMs": cold_scan_ms,
            "coldProtectedPending": cold_scan["protectedPending"],
            "backgroundMs": background_best,
            "scanMs": scan_best,
            "sessionsMs": sessions_best,
            "scanTimings": scan_timings,
            "sessionCount": session_count,
            "protectedPending": scan_value["protectedPending"],
            "clientFiles": scan_value["roots"][1]["files"],
            "clientBytes": scan_value["roots"][1]["bytes"],
        })
    );
}

fn build_fixture_meta(base: &Path, marker: &Value) -> Fixture {
    let store = base.join(".workbuddy-shift");
    let client = base.join(".workbuddy");
    let ai = base.join(".workbuddy-ai");
    assert!(
        client.is_dir() && store.is_dir(),
        "夹具目录不存在：{}",
        base.display()
    );
    let files = marker["files"].as_u64().expect("files");
    let dirs = marker["dirs"].as_u64().expect("dirs");
    let bytes = marker["bytes"].as_u64().expect("bytes");
    let protected = marker["protected"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    (
                        item["name"].as_str().unwrap_or("").to_string(),
                        client.join(item["name"].as_str().unwrap_or("")),
                        item["files"].as_u64().unwrap_or(0),
                        item["bytes"].as_u64().unwrap_or(0),
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Fixture {
        roots: StorageRoots::new(store, client, ai),
        files,
        dirs,
        bytes,
        protected,
        build_ms: 0,
    }
}

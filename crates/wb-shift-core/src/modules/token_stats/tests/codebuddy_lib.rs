// ---------------------------------------------------------------------
// R10-02a：CodeBuddy 新库（`~/.codebuddy`，IDE 与 CLI 共用）的 Token 归因管道
//
// 覆盖三件事：
// 1. `conversations(id, user_id)` → 会话 uid 索引，且**任何读取失败都只返回空表**；
// 2. 单根扫描入口把 uid 表 + `cb:library` 命名空间接进归因（记录不再整段落「未归属」）；
// 3. 回归：WorkBuddy 两个档位的归因口径不变（同一份 fixture 里两个来源各归各的账号）。
// ---------------------------------------------------------------------

/// 临时「CodeBuddy 用户目录」：`<tmp>/codebuddy-home-<tag>-<pid>-<now>`。
///
/// 生产上它就是 `~/.codebuddy`（账号表与 `projects/` 同目录），所以 fixture 也照这个形状造。
fn codebuddy_home(tag: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!(
        "workbuddy-shift-token-stats-codebuddy-{tag}-{}-{}",
        std::process::id(),
        crate::modules::config::now_ms()
    ));
    fs::create_dir_all(&base).expect("create codebuddy fixture home");
    base
}

/// 一条可计入的 CodeBuddy JSONL 记录（`input` 固定，便于按数字断言）。
fn codebuddy_record(timestamp: i64, input: u64) -> String {
    json!({
        "timestamp": timestamp,
        "model": "model-cb",
        "cwd": "/fixture/codebuddy-project",
        "message": { "usage": { "input_tokens": input, "output_tokens": 1 } }
    })
    .to_string()
        + "\n"
}

/// 在 CodeBuddy 用户目录下建 `projects/<项目>/<会话>.jsonl`，返回会话根。
fn codebuddy_projects(home: &Path) -> PathBuf {
    let projects = home.join("projects");
    fs::create_dir_all(projects.join("cb-project")).expect("create codebuddy project dir");
    projects
}

/// 在 CodeBuddy 用户目录下建 `codebuddy.db` 的 `conversations` 表并写入 (id, user_id) 行。
///
/// `rows` 里 `None` 表示 `user_id IS NULL`（客户端还没写归属的会话）。
fn seed_codebuddy_conversations(home: &Path, rows: &[(&str, Option<&str>)]) {
    let conn = rusqlite::Connection::open(home.join("codebuddy.db")).expect("create codebuddy db");
    conn.execute_batch("CREATE TABLE conversations (id TEXT PRIMARY KEY, user_id TEXT)")
        .expect("create conversations table");
    for (id, uid) in rows {
        conn.execute(
            "INSERT INTO conversations (id, user_id) VALUES (?1, ?2)",
            rusqlite::params![id, uid],
        )
        .expect("seed conversations row");
    }
}

/// 会话 id → uid 索引直接读 `codebuddy.db`：有表逐行读回，`user_id` 为空/NULL 的行不参与。
#[test]
fn codebuddy_uid_index_reads_conversations_table() {
    let home = codebuddy_home("index");
    // 库还不存在：空表，不报错。
    assert!(session_uid_index_at_codebuddy(&home).is_empty());

    seed_codebuddy_conversations(
        &home,
        &[
            ("cb-conv-1", Some("uid-a")),
            ("cb-conv-2", Some("uid-b")),
            ("cb-conv-3", None),
        ],
    );

    let index = session_uid_index_at_codebuddy(&home);
    assert_eq!(index.get("cb-conv-1").map(String::as_str), Some("uid-a"));
    assert_eq!(index.get("cb-conv-2").map(String::as_str), Some("uid-b"));
    assert!(
        !index.contains_key("cb-conv-3"),
        "没有 user_id 的会话不参与归因（落「未归属」）"
    );

    fs::remove_dir_all(home).expect("remove fixture");
}

/// fail-open：缺表 / 库被写锁独占时都返回**空表**，不 panic、不重试、不让统计失败。
#[test]
fn codebuddy_uid_index_fails_open_on_missing_table_and_lock() {
    // (a) 有库但没有 `conversations` 表（旧版 CLI / 半初始化的库）。
    let home = codebuddy_home("no-table");
    let conn = rusqlite::Connection::open(home.join("codebuddy.db")).expect("create db");
    conn.execute_batch("CREATE TABLE unrelated (id TEXT)")
        .expect("create unrelated table");
    drop(conn);
    assert!(
        session_uid_index_at_codebuddy(&home).is_empty(),
        "缺表必须退化成空表"
    );

    // (b) 库被另一个连接用排他事务占住（模拟客户端正在写）：只读连接拿不到锁，
    //     150ms 后放弃，返回空表。
    let locked = codebuddy_home("locked");
    seed_codebuddy_conversations(&locked, &[("cb-conv-1", Some("uid-a"))]);
    let holder = rusqlite::Connection::open(locked.join("codebuddy.db")).expect("open holder");
    holder
        .execute_batch("BEGIN EXCLUSIVE; UPDATE conversations SET user_id = 'uid-a';")
        .expect("take exclusive lock");
    let index = session_uid_index_at_codebuddy(&locked);
    assert!(
        index.is_empty(),
        "库被写锁独占时只能返回空表（统计继续跑，落「未归属」）"
    );
    holder.execute_batch("ROLLBACK;").expect("release lock");
    drop(holder);
    // 锁释放后能正常读到，证明上一轮是「锁导致的空表」而不是别的原因。
    assert_eq!(
        session_uid_index_at_codebuddy(&locked)
            .get("cb-conv-1")
            .map(String::as_str),
        Some("uid-a")
    );

    fs::remove_dir_all(home).expect("remove fixture");
    fs::remove_dir_all(locked).expect("remove fixture");
}

/// fail-open：库文件存在但读不出结构（损坏 / 不是 sqlite / 半截写入）时返回空表。
///
/// `codebuddy.db` 是**别人的**数据库文件：客户端升级中途、磁盘写满、复制到一半都会
/// 留下这种文件。统计侧唯一允许的结果是「这一段落未归属」，绝不是统计失败或 panic。
#[test]
fn codebuddy_uid_index_fails_open_on_unreadable_db_file() {
    let home = codebuddy_home("corrupt");
    fs::write(home.join("codebuddy.db"), b"\x00not a sqlite database\x00")
        .expect("write corrupt codebuddy db");
    assert!(
        session_uid_index_at_codebuddy(&home).is_empty(),
        "读不出结构的库必须退化成空表"
    );

    // 空路径（家目录取不到）也不许 panic：直接空表。
    assert!(session_uid_index_at_codebuddy(Path::new("")).is_empty());

    fs::remove_dir_all(home).expect("remove fixture");
}

/// uid 表命中 → 该会话的记录按账号拆分，且会话快照与存活键都带 `cb:library` 命名空间。
#[test]
fn codebuddy_source_attributes_records_by_conversation_uid() {
    let home = codebuddy_home("attributed");
    let projects = codebuddy_projects(&home);
    let session = projects.join("cb-project").join("cb-conv-1.jsonl");
    let base = 1_700_000_000_000i64;
    fs::write(&session, codebuddy_record(base, 100) + &codebuddy_record(base + 1, 200))
        .expect("write codebuddy session");
    seed_codebuddy_conversations(&home, &[("cb-conv-1", Some("uid-cb"))]);

    let uids = session_uid_index_at_codebuddy(&home);
    let mut attribution = Attribution::empty();
    let (value, sessions) = source_with_sessions_attributed(
        projects.clone(),
        "codebuddy-cli",
        None,
        true,
        &uids,
        &mut attribution,
        Some(usage_origin::NS_CODEBUDDY_LIB),
    );

    // 归因前（空表）这段用量整段落「未归属」；命中 conversations 后按账号拆分。
    assert_eq!(value["summary"]["records"], 2);
    let accounts = value["accounts"].as_array().expect("accounts");
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0]["uid"], "uid-cb");
    assert_eq!(accounts[0]["summary"]["records"], 2);
    assert_eq!(accounts[0]["summary"]["input"], 300);

    // 会话快照与明细行同样带账号（前端切号过滤靠它）。
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].uid, "uid-cb");
    assert_eq!(sessions[0].session_id, "cb-conv-1");
    assert_eq!(value["requests"][0]["uid"], "uid-cb");

    // 存活键：GC 必须看到这个会话「还在」，否则每轮统计都会把它的归属边界清掉。
    assert!(attribution
        .alive_keys
        .contains(&key_of(usage_origin::NS_CODEBUDDY_LIB, "cb-conv-1")));

    fs::remove_dir_all(home).expect("remove fixture");
}

/// 命名空间只用于归因键：`cb:library` 的边界段能让「复制/迁移前的历史」归另一个账号，
/// 复制后自己新增的记录仍归文件账号（这就是 R10-02b 要写入的那种边界）。
#[test]
fn codebuddy_source_attributes_history_segments_in_library_namespace() {
    let home = codebuddy_home("segments");
    let projects = codebuddy_projects(&home);
    let session = projects.join("cb-project").join("cb-conv-copy.jsonl");
    let base = 1_700_000_000_000i64;
    fs::write(
        &session,
        codebuddy_record(base, 100)
            + &codebuddy_record(base + 1_000, 200)
            + &codebuddy_record(base + 60_000, 400),
    )
    .expect("write codebuddy copy");
    // 文件级归属 = 复制后的目标账号 B。
    seed_codebuddy_conversations(&home, &[("cb-conv-copy", Some("uid-b"))]);
    let uids = session_uid_index_at_codebuddy(&home);

    // boundary 之前的两条是继承来的历史（来源账号 A），之后那条是目标自己新增的。
    let mut index = usage_origin::OriginIndex::empty();
    assert!(
        index.inherit(
            usage_origin::NS_CODEBUDDY_LIB,
            "cb-conv-copy",
            usage_origin::NS_CODEBUDDY_LIB,
            "cb-conv-src",
            base + 2_000,
            "uid-a",
        ),
        "边界段应当写入成功"
    );
    let mut attribution = Attribution::new(index);
    let (value, sessions) = source_with_sessions_attributed(
        projects.clone(),
        "codebuddy-cli",
        None,
        false,
        &uids,
        &mut attribution,
        Some(usage_origin::NS_CODEBUDDY_LIB),
    );

    // `accounts` 按总量倒序，所以按 uid 取行而不是按下标。
    let accounts = value["accounts"].as_array().expect("accounts");
    assert_eq!(accounts.len(), 2);
    let by_uid = |uid: &str| -> serde_json::Value {
        accounts
            .iter()
            .find(|account| account["uid"] == uid)
            .unwrap_or_else(|| panic!("缺少账号 {uid} 的分组"))
            .clone()
    };
    assert_eq!(by_uid("uid-a")["summary"]["input"], 300, "历史两条归来源账号 A");
    assert_eq!(
        by_uid("uid-b")["summary"]["input"],
        400,
        "边界之后的新增归文件账号 B"
    );

    // 同一个会话文件按账号拆成两行快照（历史库写入与前端切号都靠它）。
    assert_eq!(sessions.len(), 2);
    let mut uids_in_sessions: Vec<&str> = sessions.iter().map(|row| row.uid.as_str()).collect();
    uids_in_sessions.sort_unstable();
    assert_eq!(uids_in_sessions, vec!["uid-a", "uid-b"]);
    assert!(sessions.iter().all(|row| row.session_id == "cb-conv-copy"));

    fs::remove_dir_all(home).expect("remove fixture");
}

/// 没有 uid 表（或会话不在表里）时行为不变：整段进「未归属」，明细行照旧收集。
#[test]
fn codebuddy_source_without_uid_index_keeps_unassigned_bucket() {
    let home = codebuddy_home("unassigned");
    let projects = codebuddy_projects(&home);
    fs::write(
        projects.join("cb-project").join("cb-orphan.jsonl"),
        codebuddy_record(1_700_000_000_000, 7),
    )
    .expect("write orphan codebuddy session");

    // 库不存在 → 空表。
    let uids = session_uid_index_at_codebuddy(&home);
    assert!(uids.is_empty());
    let mut attribution = Attribution::empty();
    let (value, _) = source_with_sessions_attributed(
        projects.clone(),
        "codebuddy-cli",
        None,
        true,
        &uids,
        &mut attribution,
        Some(usage_origin::NS_CODEBUDDY_LIB),
    );

    let accounts = value["accounts"].as_array().expect("accounts");
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0]["uid"], "");
    assert_eq!(accounts[0]["summary"]["records"], 1);
    assert_eq!(value["requests"].as_array().map(Vec::len), Some(1));
    assert_eq!(value["requests"][0]["uid"], "");

    fs::remove_dir_all(home).expect("remove fixture");
}

/// 全链路：`get_statistics_at` 里 `codebuddy-cli` 来源按 `conversations` 归账，
/// 同时 WorkBuddy 来源仍按 `sessions` 归账（两个来源各归各的账号，互不串味）。
#[test]
fn statistics_attribute_codebuddy_library_without_touching_workbuddy() {
    let _guard = memo_test_guard();
    clear_statistics_memo();
    let home = codebuddy_home("pipeline");
    let now = crate::modules::config::now_ms();

    // WorkBuddy 国内版：一条会话，账号在 `workbuddy.db`。
    let wb_project = home.join(".workbuddy").join("projects").join("wb-project");
    fs::create_dir_all(&wb_project).expect("create workbuddy project dir");
    fs::write(
        wb_project.join("wb-session.jsonl"),
        codebuddy_record(now, 10),
    )
    .expect("write workbuddy session");
    let wb_db = home.join(".workbuddy").join("workbuddy.db");
    let wb_conn = rusqlite::Connection::open(&wb_db).expect("create workbuddy db");
    wb_conn
        .execute_batch(
            "CREATE TABLE sessions (id TEXT PRIMARY KEY, user_id TEXT);
             INSERT INTO sessions (id, user_id) VALUES ('wb-session', 'uid-wb');",
        )
        .expect("seed workbuddy db");
    drop(wb_conn);

    // CodeBuddy 新库：一条会话，账号在 `codebuddy.db` 的 `conversations`。
    let cb_projects = codebuddy_projects(&home.join(".codebuddy"));
    fs::write(
        cb_projects.join("cb-project").join("cb-conv-9.jsonl"),
        codebuddy_record(now, 20),
    )
    .expect("write codebuddy session");
    seed_codebuddy_conversations(&home.join(".codebuddy"), &[("cb-conv-9", Some("uid-cb"))]);

    let value = get_statistics_at(&home, None);
    let codebuddy_cli = value["sources"]
        .as_array()
        .expect("sources")
        .iter()
        .find(|source| source["source"] == "codebuddy-cli")
        .expect("codebuddy-cli source")
        .clone();
    let workbuddy = value["sources"]
        .as_array()
        .expect("sources")
        .iter()
        .find(|source| source["source"] == "workbuddy")
        .expect("workbuddy source")
        .clone();

    // 归因后：codebuddy-cli 的来源账号 = conversations.user_id，且不再有「未归属」桶。
    assert_eq!(codebuddy_cli["summary"]["input"], 20);
    assert_eq!(codebuddy_cli["accounts"].as_array().map(Vec::len), Some(1));
    assert_eq!(codebuddy_cli["accounts"][0]["uid"], "uid-cb");
    assert_eq!(codebuddy_cli["requests"][0]["uid"], "uid-cb");

    // 回归：WorkBuddy 归因口径不变（仍按 `sessions.user_id`）。
    assert_eq!(workbuddy["summary"]["input"], 10);
    assert_eq!(workbuddy["accounts"][0]["uid"], "uid-wb");

    clear_statistics_memo();
    fs::remove_dir_all(home).expect("remove fixture");
}

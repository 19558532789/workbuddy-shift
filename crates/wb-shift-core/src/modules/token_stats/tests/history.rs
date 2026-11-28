    // -----------------------------------------------------------------------
    // R9-01：Token 历史库（已删除会话的统计保留）
    //
    // 这一组用例只走**生产入口**（`collect_statistics`），因为要锁定的契约是
    // 「扫描 → 落盘 → 下次合并」整条链路，而不是 `Recorder` 的某个方法。每个用例
    // 用独立临时家目录（历史库跟着 `history_path_at(home)` 走），互不干扰。
    //
    // 口径提醒：`sessions` 表按 `(source, session_id)` 唯一，日/模型行按会话先删后写，
    // 所以「重复累加」在这三条断言里会直接暴露：`summary.records` 与 `daily` 行数。
    // -----------------------------------------------------------------------

    /// 造一个最小家目录：`<home>/.workbuddy/projects/fixture-project/`。
    fn history_home(tag: &str) -> PathBuf {
        let now = crate::modules::config::now_ms();
        let home = std::env::temp_dir().join(format!(
            "workbuddy-shift-token-history-{tag}-{}-{now}",
            std::process::id()
        ));
        fs::create_dir_all(history_project_dir(&home)).expect("create history fixture dirs");
        home
    }

    fn history_project_dir(home: &Path) -> PathBuf {
        home.join(".workbuddy")
            .join("projects")
            .join("fixture-project")
    }

    /// 写一个会话正文：每条记录 `(timestamp, input_tokens, model)`。
    fn write_history_session(home: &Path, session_id: &str, records: &[(i64, u64, &str)]) {
        let mut text = String::new();
        for (timestamp, input, model) in records {
            text.push_str(
                &json!({
                    "timestamp": timestamp,
                    "cwd": "/fixture/fixture-project",
                    "model": model,
                    "message": { "usage": { "input_tokens": input, "output_tokens": 1 } }
                })
                .to_string(),
            );
            text.push('\n');
        }
        fs::write(
            history_project_dir(home).join(format!("{session_id}.jsonl")),
            text,
        )
        .expect("write history fixture");
    }

    /// 删掉会话正文（模拟 WorkBuddy 里删除会话：正文与索引一起没了）。
    fn remove_history_session(home: &Path, session_id: &str) {
        fs::remove_file(history_project_dir(home).join(format!("{session_id}.jsonl")))
            .expect("remove history fixture");
    }

    /// 从响应里挑出来源（顺序固定，但按名找更耐改动）。
    fn history_source<'a>(value: &'a Value, name: &str) -> &'a Value {
        value["sources"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["source"] == json!(name)))
            .expect("source present in statistics")
    }

    fn history_conn(home: &Path) -> rusqlite::Connection {
        rusqlite::Connection::open(history_path_at(home)).expect("open token history db")
    }

    fn history_count(home: &Path, sql: &str) -> i64 {
        history_conn(home)
            .query_row(sql, [], |row| row.get::<_, i64>(0))
            .expect("count token history rows")
    }

    /// 某会话的 `deleted_at`：`None` = 仍存活（或从未记录）。
    fn history_deleted_at(home: &Path, session_id: &str) -> Option<i64> {
        history_conn(home)
            .query_row(
                "SELECT deleted_at FROM sessions WHERE source = 'workbuddy' AND session_id = ?1",
                [session_id],
                |row| row.get::<_, Option<i64>>(0),
            )
            .expect("read deleted_at")
    }

    /// 重复扫描同一批会话：会话行只一条，日/模型行不重复累加。
    ///
    /// 这是历史库最容易写错的地方：`INSERT OR REPLACE` 累加式实现会让「每次打开
    /// Token 页数字都在涨」。这里跑两遍完全相同的扫描，比对总量与行数。
    #[test]
    fn rescanning_the_same_session_never_double_counts() {
        let home = history_home("upsert");
        let now = crate::modules::config::now_ms();
        let day = 86_400_000;
        write_history_session(
            &home,
            "session-a",
            &[
                (now - 2 * day, 10, "model-x"),
                (now - day, 20, "model-y"),
                (now, 30, "model-x"),
            ],
        );

        let first = collect_statistics(&home, None);
        let first_summary = history_source(&first, "workbuddy")["summary"].clone();
        assert_eq!(first_summary["records"], json!(3));
        assert_eq!(first_summary["input"], json!(60));
        assert_eq!(
            first["sources"][0]["historicalSessions"], json!(0),
            "首次扫描没有任何历史会话可合并"
        );

        // 第二次扫描：同一批记录必须落成同一行，且日/模型行先删后写而不是追加。
        let second = collect_statistics(&home, None);
        let second_summary = history_source(&second, "workbuddy")["summary"].clone();
        assert_eq!(
            second_summary, first_summary,
            "重复扫描不得改变总量（历史库不能反向污染实时统计）"
        );
        assert_eq!(
            history_count(&home, "SELECT COUNT(*) FROM sessions"),
            1,
            "同一 (source, session_id) 只能有一行"
        );
        assert_eq!(
            history_count(&home, "SELECT COUNT(*) FROM daily"),
            3,
            "按日行必须是「本轮的 3 天」，不能累加成 6 行"
        );
        assert_eq!(
            history_count(&home, "SELECT COUNT(*) FROM models"),
            2,
            "按模型行同上"
        );
        assert_eq!(
            history_count(&home, "SELECT COUNT(*) FROM daily_models"),
            3
        );

        fs::remove_dir_all(home).expect("remove history fixture");
    }

    /// 会话被删除后仍出现在统计里，标 `historical`，并且只计一次。
    #[test]
    fn deleted_session_is_merged_as_historical_once() {
        let home = history_home("deleted");
        let now = crate::modules::config::now_ms();
        add_history_session(&home, "session-gone", now);

        let live = collect_statistics(&home, None);
        assert_eq!(history_source(&live, "workbuddy")["summary"]["records"], json!(2));

        remove_history_session(&home, "session-gone");
        let after = collect_statistics(&home, None);
        let source = history_source(&after, "workbuddy");

        assert_eq!(
            source["summary"]["records"],
            json!(2),
            "会话消失后用量仍在（这正是 R9-01 的目的）"
        );
        assert_eq!(source["summary"]["input"], json!(30));
        assert_eq!(source["historicalSessions"], json!(1));

        let rows = source["sessions"].as_array().expect("sessions array");
        assert_eq!(rows.len(), 1, "实时 0 条 + 历史 1 条 = 1 行，不能重复");
        assert_eq!(rows[0]["sessionId"], json!("session-gone"));
        assert_eq!(
            rows[0]["historical"],
            json!(true),
            "历史行必须带 historical 标记（前端徽标与 CSV 列都靠它）"
        );
        assert!(
            history_deleted_at(&home, "session-gone").is_some(),
            "该会话应在历史库里被标为已删除"
        );
        // 趋势与模型分组也要拿到历史会话的量，否则徽标有了、图却少一截。
        assert_eq!(source["daily"].as_array().map(Vec::len), Some(1));
        assert_eq!(source["models"].as_array().map(Vec::len), Some(1));
        assert_eq!(source["projects"][0]["key"], json!("fixture-project"));

        fs::remove_dir_all(home).expect("remove history fixture");
    }

    /// `add_history_session(home, id, now)`：两条记录，合计 input 30。
    fn add_history_session(home: &Path, session_id: &str, now: i64) {
        write_history_session(
            home,
            session_id,
            &[(now - 60_000, 10, "model-x"), (now - 30_000, 20, "model-x")],
        );
    }

    /// 实时 + 历史只算一次：会话仍在磁盘上时，即使历史库里有它的删除标记也必须跳过。
    ///
    /// 删除标记可能来自「扫描期间文件恰好在动」这类瞬时状态，也可能来自上一版留下的
    /// 陈旧行；只要实时扫描命中同一 `(source, session_id)`，就以实时为准。
    #[test]
    fn live_session_is_never_double_counted_from_history() {
        let home = history_home("live-and-history");
        let now = crate::modules::config::now_ms();
        add_history_session(&home, "session-live", now);
        collect_statistics(&home, None);

        // 人为制造一条「陈旧删除标记」（模拟上次扫描后崩溃，没走到清标记那一步）。
        history_conn(&home)
            .execute(
                "UPDATE sessions SET deleted_at = ?1 WHERE session_id = 'session-live'",
                [now],
            )
            .expect("plant stale deleted_at");

        let value = collect_statistics(&home, None);
        let source = history_source(&value, "workbuddy");
        assert_eq!(
            source["historicalSessions"],
            json!(0),
            "实时命中的会话不得再当成历史行合并"
        );
        assert_eq!(
            source["summary"]["records"],
            json!(2),
            "实时 2 条 + 历史 2 条若都算就是 4，这里必须是 2"
        );
        let rows = source["sessions"].as_array().expect("sessions array");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["total"], json!(32));
        assert_eq!(
            rows[0].get("historical"),
            None,
            "实时行不该带 historical 标记"
        );
        assert_eq!(
            history_deleted_at(&home, "session-live"),
            None,
            "实时命中应清掉删除标记（云端回拉 / 副本恢复后会话又回来了）"
        );

        fs::remove_dir_all(home).expect("remove history fixture");
    }

    /// 关闭保留：不再给「未出现」的会话打删除标记，已有历史行保留到手动清空。
    #[test]
    fn disabling_keep_deleted_stops_new_markers_only() {
        let home = history_home("disabled");
        let now = crate::modules::config::now_ms();
        add_history_session(&home, "session-a", now);
        add_history_session(&home, "session-b", now + 1);
        collect_statistics(&home, None);
        assert_eq!(history_count(&home, "SELECT COUNT(*) FROM sessions"), 2);

        // 关开关 + 删掉 b：两条都不能被标记（开关关闭时「未出现」不作判定）。
        write_history_keep_deleted(&home, false);
        remove_history_session(&home, "session-b");
        let value = collect_statistics(&home, None);
        let source = history_source(&value, "workbuddy");
        assert_eq!(source["historicalSessions"], json!(0), "关开关后历史行不参与合并");
        assert_eq!(source["summary"]["records"], json!(2), "只剩 a 的 2 条");
        assert_eq!(
            history_deleted_at(&home, "session-b"),
            None,
            "关闭保留后不得新增删除标记"
        );
        assert_eq!(
            history_count(&home, "SELECT COUNT(*) FROM sessions"),
            2,
            "已有历史行必须保留（用户还能手动清空，不能偷偷丢）"
        );

        // 重新打开：下一次完整扫描才补上标记，历史行立刻恢复展示。
        write_history_keep_deleted(&home, true);
        let restored = collect_statistics(&home, None);
        let source = history_source(&restored, "workbuddy");
        assert_eq!(source["historicalSessions"], json!(1));
        assert_eq!(source["summary"]["records"], json!(4), "a + b 各 2 条");
        assert!(
            history_deleted_at(&home, "session-b").is_some(),
            "重新打开后应补标删除"
        );

        fs::remove_dir_all(home).expect("remove history fixture");
    }

    fn write_history_keep_deleted(home: &Path, keep: bool) {
        let path = home.join(".workbuddy-shift");
        fs::create_dir_all(&path).expect("create store dir");
        fs::write(
            path.join("token_history.json"),
            json!({ "keepDeleted": keep }).to_string(),
        )
        .expect("write token history config");
    }

    /// 清空只删「已删除」的行：仍在磁盘上的会话必须完好无损。
    #[test]
    fn clearing_removes_only_deleted_rows() {
        let home = history_home("clear");
        let now = crate::modules::config::now_ms();
        add_history_session(&home, "session-live", now);
        add_history_session(&home, "session-gone", now + 1);
        collect_statistics(&home, None);

        remove_history_session(&home, "session-gone");
        let marked = collect_statistics(&home, None);
        assert_eq!(history_source(&marked, "workbuddy")["historicalSessions"], json!(1));

        let removed = clear_deleted_at(&home).expect("clear deleted history");
        assert_eq!(removed, 1, "只应删掉那一条已删除会话");

        assert_eq!(
            history_count(&home, "SELECT COUNT(*) FROM sessions"),
            1,
            "存活会话的行不能被清空"
        );
        assert_eq!(
            history_count(
                &home,
                "SELECT COUNT(*) FROM sessions WHERE session_id = 'session-live'"
            ),
            1
        );
        assert_eq!(
            history_count(&home, "SELECT COUNT(*) FROM sessions WHERE deleted_at IS NOT NULL"),
            0
        );
        // 明细表按 (source, session_id) 孤立，清空时必须一并清掉孤儿行。
        assert_eq!(
            history_count(
                &home,
                "SELECT COUNT(*) FROM daily WHERE session_id = 'session-gone'"
            ),
            0,
            "已删除会话的按日行必须一起清掉"
        );
        assert_eq!(
            history_count(
                &home,
                "SELECT COUNT(*) FROM models WHERE session_id = 'session-gone'"
            ),
            0
        );
        assert_eq!(
            history_count(
                &home,
                "SELECT COUNT(*) FROM daily_models WHERE session_id = 'session-gone'"
            ),
            0
        );
        assert_eq!(
            history_count(
                &home,
                "SELECT COUNT(*) FROM daily WHERE session_id = 'session-live'"
            ),
            1,
            "存活会话的按日行必须保留"
        );

        // 清空后页面只剩实时数据，且不报错。
        let after = collect_statistics(&home, None);
        assert_eq!(history_source(&after, "workbuddy")["historicalSessions"], json!(0));
        assert_eq!(history_status_at(&home)["deletedSessions"], json!(0));

        fs::remove_dir_all(home).expect("remove history fixture");
    }

    /// fail-open：数据根整个不见了（未安装 / 盘符掉线 / 权限）时不得判定任何会话已删除。
    ///
    /// 一次失败就标删会把整个来源的历史打成「已删除」，用户第二天打开看到的全是
    /// 「已删除（历史）」——比少显示更糟，所以根缺失一律不判定。
    #[test]
    fn missing_data_root_never_marks_sessions_deleted() {
        let home = history_home("fail-open");
        let now = crate::modules::config::now_ms();
        add_history_session(&home, "session-a", now);
        collect_statistics(&home, None);

        // 整个 projects 根消失（不是单个会话被删）。
        fs::remove_dir_all(home.join(".workbuddy").join("projects"))
            .expect("remove data root");

        let value = collect_statistics(&home, None);
        let source = history_source(&value, "workbuddy");
        assert_eq!(
            history_deleted_at(&home, "session-a"),
            None,
            "扫描不完整时不得标记删除（fail-open）"
        );
        assert_eq!(source["historicalSessions"], json!(0));
        assert_eq!(source["summary"]["records"], json!(0), "实时没有数据");

        fs::remove_dir_all(home).expect("remove history fixture");
    }

    /// `parseErrors > 0` 仍算「扫描完整」：个别坏文件被跳过，不代表其它会话被删了。
    ///
    /// 反过来断言：坏文件所在来源**其他**已消失的会话仍要能标删，否则一个坏文件就能
    /// 让该来源的历史永久停在「不判定」状态。
    #[test]
    fn parse_errors_still_allow_marking_other_missing_sessions() {
        let home = history_home("parse-errors");
        let now = crate::modules::config::now_ms();
        add_history_session(&home, "session-gone", now);
        write_history_session(&home, "session-kept", &[(now, 5, "model-x")]);
        collect_statistics(&home, None);

        // 坏文件：内容不是合法 JSON，解析必然失败（parseErrors += 1）。
        fs::write(
            history_project_dir(&home).join("session-broken.jsonl"),
            "{not json}\n",
        )
        .expect("write broken fixture");
        remove_history_session(&home, "session-gone");

        let value = collect_statistics(&home, None);
        let source = history_source(&value, "workbuddy");
        assert!(
            source["parseErrors"].as_u64().unwrap_or(0) > 0,
            "坏文件必须被记成 parseErrors"
        );
        assert!(
            history_deleted_at(&home, "session-gone").is_some(),
            "parseErrors 不影响「扫描完整」判定，已消失的会话仍应标删"
        );
        assert_eq!(
            history_deleted_at(&home, "session-kept"),
            None,
            "仍在磁盘上的会话不得被标删"
        );

        fs::remove_dir_all(home).expect("remove history fixture");
    }

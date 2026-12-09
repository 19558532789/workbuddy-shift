    /// 回归 issue #94：信封凭据的旅行请求应在入口短路并返回可读错误，
    /// 不发出空 Bearer。
    #[tokio::test]
    async fn envelope_credentials_short_circuit_before_request() {
        let account = json!({
            "id": "envelope-only",
            "access_token": {"$wbEncrypted": true, "envelope": "…"},
            "refresh_token": {"$wbEncrypted": true, "envelope": "…"},
        });
        let resp = travel_request("/whatever", "POST", Some(json!({})), &account).await;
        assert_eq!(resp["code"], -2);
        let msg = resp["message"].as_str().expect("message 应为字符串");
        assert!(msg.contains("信封"), "错误文案应可读：{msg}");
    }

    #[test]
    fn retryable_skips_are_not_terminal() {
        assert!(is_retryable_skip(Some("no-buddy")));
        assert!(is_retryable_skip(Some("error")));
        assert!(is_retryable_skip(Some("config-error")));
        assert!(is_retryable_skip(Some("no-location")));
        assert!(is_retryable_skip(Some("location-unavailable")));
        assert!(is_retryable_skip(Some("status-error")));
        assert!(!is_retryable_skip(Some("daily-limit")));
        assert!(!is_retryable_skip(None));
    }

    #[test]
    fn display_defaults_to_untraveled_when_no_cache() {
        let value = travel_display("no-such-account");
        assert_eq!(value["label"], "untraveled");
    }

    /// 国际版账号：depart 直接短路，不发请求、不写缓存。
    #[tokio::test]
    async fn ai_account_depart_is_skipped_without_request() {
        let ai = json!({"id": "ai-1", "uid": "u-1", "variant": "ai", "access_token": "t"});
        let result = depart_travel_for_account(&ai).await;
        assert_eq!(result["status"], "skipped");
        assert_eq!(result["reason"], "unsupported_variant");
        assert_eq!(result["ok"], Value::Null);

        // 国内版账号（缺档位字段）不会走短路。
        let cn = json!({"id": "cn-1", "uid": "u-2", "access_token": ""});
        assert!(variant_of(&cn).supports_travel());
    }

    /// 档位过滤：国际版账号不进入旅行周期候选。
    #[test]
    fn travel_capable_accounts_exclude_unsupported_variants() {
        let accounts = vec![
            json!({"id": "cn-1"}),
            json!({"id": "ai-1", "variant": "ai"}),
            json!({"id": "ai-2", "domain": "www.workbuddy.ai"}),
        ];
        let kept = travel_capable_accounts(accounts);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0]["id"], "cn-1");
    }

    #[test]
    fn unsupported_skip_shape_is_stable() {
        assert_eq!(
            unsupported_variant_skip(),
            json!({"status": "skipped", "reason": "unsupported_variant"})
        );
    }

    #[test]
    fn truncate_message_caps_length() {
        assert_eq!(truncate_message("a"), "a");
        let long: String = "x".repeat(200);
        assert_eq!(truncate_message(&long).chars().count(), 80);
    }

    #[test]
    fn parse_travel_state_accepts_known_case_insensitive() {
        assert_eq!(parse_travel_state(Some("idle")), Some("idle"));
        assert_eq!(parse_travel_state(Some("Arrived")), Some("arrived"));
        assert_eq!(parse_travel_state(Some(" TRAVELING ")), Some("traveling"));
        assert_eq!(parse_travel_state(None), None);
        assert_eq!(parse_travel_state(Some("")), None);
        assert_eq!(parse_travel_state(Some("unknown")), None);
    }

    #[test]
    fn classify_depart_does_not_treat_http_429_as_daily_limit() {
        assert_eq!(
            classify_depart_error(429, "too many requests"),
            DepartClass::Other
        );
        assert_eq!(
            classify_depart_error(429, "daily limit reached"),
            DepartClass::DailyLimit
        );
        assert_eq!(
            classify_depart_error(0, "daily_limit_reached"),
            DepartClass::DailyLimit
        );
        assert_eq!(
            classify_depart_error(0, "already traveling"),
            DepartClass::AlreadyTraveling
        );
    }

    #[test]
    fn merge_keeps_prior_credit_when_new_claim_lacks_it() {
        let prior = json!({
            "claimed": true, "rewardCredit": 6, "claimedAt": 100, "state": "idle",
        });
        let new = json!({
            "claimed": true, "rewardCredit": null, "claimedAt": 200,
            "message": "已领取（网页端）",
        });
        let merged = merge_claim_state(&prior, &new);
        assert_eq!(merged["claimed"], true);
        assert_eq!(merged["rewardCredit"], 6);
        assert_eq!(merged["claimedAt"], 100);
        assert_eq!(merged["state"], "idle");
    }

    #[test]
    fn merge_does_not_cover_new_trip_with_old_claim() {
        let prior = json!({
            "claimed": true, "rewardCredit": 8, "claimedAt": 100, "state": "idle",
        });
        let new = json!({
            "ok": true, "already": true, "claimed": false, "rewardCredit": null,
            "claimedAt": 0, "state": "traveling", "message": "已在旅行中",
        });
        let merged = merge_claim_state(&prior, &new);
        assert_eq!(merged["claimed"], false);
        assert_eq!(merged["state"], "traveling");
        assert_eq!(merged["already"], true);
        assert_eq!(merged["rewardCredit"], Value::Null);
    }

    #[test]
    fn merge_keeps_claimed_without_credit() {
        let prior = json!({
            "claimed": true, "rewardCredit": null, "claimedAt": 100, "state": "idle",
        });
        let new = json!({
            "ok": false, "claimed": false, "rewardCredit": null, "state": "idle",
        });
        let merged = merge_claim_state(&prior, &new);
        assert_eq!(merged["claimed"], true);
        assert_eq!(merged["rewardCredit"], Value::Null);
        assert_eq!(merged["state"], "idle");
    }

    #[test]
    fn official_status_decides_whether_to_depart() {
        assert_eq!(decide_travel_action("idle", false), TravelAction::Depart);
        assert_eq!(
            decide_travel_action("idle", true),
            TravelAction::SkipDailyLimit
        );
        assert_eq!(
            decide_travel_action("traveling", true),
            TravelAction::WaitTraveling
        );
        assert_eq!(decide_travel_action("arrived", true), TravelAction::Claim);
    }

    #[test]
    fn merge_keeps_new_credit_over_prior_null() {
        let prior = json!({
            "claimed": true, "rewardCredit": null, "claimedAt": 100,
        });
        let new = json!({
            "claimed": true, "rewardCredit": 7, "claimedAt": 200,
        });
        let merged = merge_claim_state(&prior, &new);
        assert_eq!(merged["rewardCredit"], 7);
        assert_eq!(merged["claimedAt"], 200);
    }

    #[test]
    fn merge_noop_when_prior_unclaimed() {
        let prior = json!({ "claimed": false, "rewardCredit": null });
        let new = json!({ "claimed": false, "rewardCredit": null });
        let merged = merge_claim_state(&prior, &new);
        assert_eq!(merged["claimed"], false);
    }

    #[test]
    fn roll_cache_keeps_in_flight_and_drops_claimed() {
        let mut cache = json!({
            "date": "2026-09-08",
            "completed": true,
            "results": {
                "a": { "ok": true, "claimed": false, "state": "traveling" },
                "b": { "ok": true, "claimed": true, "rewardCredit": 4, "state": "idle" },
                "c": { "ok": false, "skip": "no-buddy" },
            }
        });
        roll_cache_to_today(&mut cache, "2026-09-09");
        assert_eq!(cache["date"], "2026-09-09");
        assert_eq!(cache["completed"], false);
        assert_eq!(cache["results"]["a"]["state"], "traveling");
        assert!(cache["results"].get("b").is_none());
        assert!(cache["results"].get("c").is_none());
    }

    #[test]
    fn in_flight_due_when_arrive_at_passed_or_missing() {
        let traveling = json!({ "ok": true, "claimed": false, "arriveAt": 100 });
        assert!(in_flight_due(&traveling, 100));
        assert!(in_flight_due(&traveling, 101));
        assert!(!in_flight_due(&traveling, 99));
        assert!(in_flight_due(&json!({ "ok": true, "claimed": false }), 1));
        assert!(!in_flight_due(
            &json!({ "ok": true, "claimed": true, "arriveAt": 1 }),
            100
        ));
        let millis = json!({
            "ok": true,
            "claimed": false,
            "arriveAt": 1_788_964_568_000_i64,
        });
        assert!(in_flight_due(&millis, 1_788_964_568));
        assert!(!in_flight_due(&millis, 1_788_964_567));
    }

    #[test]
    fn daily_limit_marks_finished_and_keeps_trip_details() {
        let mut result = json!({
            "ok": true,
            "claimed": false,
            "state": "traveling",
            "message": "已在旅行中",
            "locationName": "咖啡馆",
            "rewardCredit": 9,
            "arriveAt": 1788964568_i64,
        });
        apply_daily_limit_reached(
            &mut result,
            &json!({
                "locationName": "",
                "rewardCredit": 0,
                "arriveAt": 0,
            }),
        );
        assert_eq!(result["claimed"], true);
        assert_eq!(result["skip"], "daily-limit");
        assert_eq!(result["state"], "idle");
        assert_eq!(result["message"], "今日已派");
        assert_eq!(result["locationName"], "咖啡馆");
        assert_eq!(result["rewardCredit"], 9);
        assert_eq!(display_label(true, &result), "finished");
        assert_eq!(
            display_label(
                true,
                &json!({
                    "ok": true,
                    "claimed": false,
                    "state": "traveling",
                    "locationName": "咖啡馆",
                    "rewardCredit": 9,
                })
            ),
            "traveling"
        );
    }

    struct SandboxHome(std::path::PathBuf, Option<std::ffi::OsString>);

    impl SandboxHome {
        fn new() -> Self {
            let root = std::env::temp_dir()
                .join(format!("wb-shift-tr-{}", uuid::Uuid::new_v4().simple()));
            std::fs::create_dir_all(&root).expect("sandbox dir");
            let prev = std::env::var_os(crate::modules::config::HOME_ENV_VAR);
            std::env::set_var(crate::modules::config::HOME_ENV_VAR, &root);
            Self(root, prev)
        }

        fn set_endpoint(&self, id: &str, ep: String) {
            *crate::modules::locks::recover(&TRAVEL_ENDPOINT_OVERRIDE) = Some((id.into(), ep));
        }

        fn write_live(&self, uid: &str, at: &str, refreshed_at: i64, expires_at: i64) {
            let p = crate::modules::variant::WbVariant::Cn.auth_file_path();
            std::fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
            let body = json!({
                "account": {"uid": uid},
                "auth": {
                    "accessToken": at,
                    "refreshToken": "RT2",
                    "lastRefreshTime": refreshed_at,
                    "expiresAt": expires_at,
                }
            });
            std::fs::write(p, body.to_string()).expect("write live");
        }
    }

    impl Drop for SandboxHome {
        fn drop(&mut self) {
            *crate::modules::locks::recover(&TRAVEL_ENDPOINT_OVERRIDE) = None;
            match &self.1 {
                Some(v) => std::env::set_var(crate::modules::config::HOME_ENV_VAR, v),
                None => std::env::remove_var(crate::modules::config::HOME_ENV_VAR),
            }
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    async fn spawn_travel_stub<F>(
        mut handler: F,
    ) -> (
        String,
        std::sync::Arc<std::sync::Mutex<Vec<(String, String, String)>>>,
        tokio::task::JoinHandle<()>,
    )
    where
        F: FnMut(usize, &str, &str, &str) -> (u16, Value) + Send + 'static,
    {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log_ref = std::sync::Arc::clone(&log);
        let handle = tokio::spawn(async move {
            for idx in 0..16 {
                let Ok((mut s, _)) = listener.accept().await else {
                    break;
                };
                let (mut buf, mut ch) = (Vec::with_capacity(1024), [0u8; 1024]);
                let end = loop {
                    if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break p + 4;
                    }
                    let n = s.read(&mut ch).await.unwrap_or(0);
                    if n == 0 {
                        break buf.len();
                    }
                    buf.extend_from_slice(&ch[..n]);
                };
                let hdr = String::from_utf8_lossy(&buf[..end]).to_string();
                let mut lines = hdr.lines();
                let mut parts = lines.next().unwrap_or("").split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("").to_string();
                let (mut auth, mut len) = (String::new(), 0usize);
                for l in lines {
                    if let Some((k, v)) = l.split_once(':') {
                        if k.eq_ignore_ascii_case("authorization") {
                            auth = v.trim().to_string();
                        } else if k.eq_ignore_ascii_case("content-length") {
                            len = v.trim().parse().unwrap_or(0);
                        }
                    }
                }
                while buf.len() < end + len {
                    let n = s.read(&mut ch).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&ch[..n]);
                }
                crate::modules::locks::recover(&log_ref).push((
                    method.clone(),
                    path.clone(),
                    auth.clone(),
                ));
                let (status, body) = handler(idx, &method, &path, &auth);
                let payload = body.to_string();
                let reply = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                    payload.len()
                );
                let _ = s.write_all(reply.as_bytes()).await;
                let _ = s.shutdown().await;
            }
        });
        (format!("http://{addr}"), log, handle)
    }

    #[tokio::test]
    async fn travel_request_skips_401_refresh_when_in_relogin_cooldown() {
        let _env = crate::modules::TEST_ENV_LOCK.lock().await;
        let sb = SandboxHome::new();
        let now = now_ms();
        let account = json!({
            "id": "acc-travel-cooldown",
            "uid": "uid-travel-cooldown",
            "variant": "cn",
            "access_token": "AT1",
            "refresh_token": "RT1",
            "needs_relogin": true,
            "needs_relogin_fail_count": 1,
            "needs_relogin_checked_at": now - 10_000,
        });
        account::save_accounts(std::slice::from_ref(&account)).expect("save");
    seed_owner_shift_for_saved_accounts();
        sb.write_live("uid-travel-cooldown", "AT2", now - 1_000, now + 7_200_000);
        let (ep, log, srv) =
            spawn_travel_stub(|_, _, _, _| (401, json!({"code": 401, "message": "unauthorized"})))
                .await;
        sb.set_endpoint("acc-travel-cooldown", ep);

        let resp =
            travel_request("/activity/growth/buddy/travel/status", "GET", None, &account).await;
        srv.abort();
        assert_eq!(resp["code"], 401);
        let seen = crate::modules::locks::recover(&log).clone();
        assert_eq!(seen.len(), 1, "冷却期内遇到 401 不得刷新或重试：{seen:?}");
        assert_eq!(seen[0].2, "Bearer AT1");
    }

    #[tokio::test]
    async fn sync_account_for_dispatch_passes_refreshed_token_to_claim_and_depart() {
        let _env = crate::modules::TEST_ENV_LOCK.lock().await;
        let sb = SandboxHome::new();
        let now = now_ms();
        let live_path = crate::modules::variant::WbVariant::Cn.auth_file_path();

        // 场景 A：Claim 路径（ensure_fresh_token 预刷新后进入 claim_travel_for_account，不重发旧 AT1）
        let stale_claim = json!({
            "id": "acc-travel-claim",
            "uid": "uid-travel-claim",
            "variant": "cn",
            "access_token": "AT1",
            "refresh_token": "RT1",
            "expiresAt": now - 10_000,
            "refreshedAt": now - 120_000,
        });
        account::save_accounts(std::slice::from_ref(&stale_claim)).expect("save claim");
    seed_owner_shift_for_saved_accounts();
        sb.write_live("uid-travel-claim", "AT2", now - 5_000, now + 48 * 3600 * 1000);
        let (ep, log_claim, srv) = spawn_travel_stub(|_, _, path, _| {
            if path.ends_with("/status") {
                (
                    200,
                    json!({"code": 0, "data": {"state": "arrived", "record_id": 77}}),
                )
            } else {
                (200, json!({"code": 0, "data": {"reward_credit": 12}}))
            }
        })
        .await;
        sb.set_endpoint("acc-travel-claim", ep);
        let claim_res = sync_account_for_dispatch(&stale_claim, None).await;
        srv.abort();
        assert_eq!(claim_res["claimed"], true);
        assert_eq!(claim_res["rewardCredit"], 12);
        let claim_reqs = crate::modules::locks::recover(&log_claim).clone();
        assert_eq!(claim_reqs.len(), 3, "{claim_reqs:?}");
        assert!(claim_reqs.iter().all(|(_, _, auth)| auth == "Bearer AT2"), "{claim_reqs:?}");

        // 场景 B：Depart 路径（fetch_travel_status 遇 401 刷新 AT1->AT2，随后 depart_travel_for_account 全链路复用 AT2）
        let fresh_depart = json!({
            "id": "acc-travel-depart",
            "uid": "uid-travel-depart",
            "variant": "cn",
            "access_token": "AT1",
            "refresh_token": "RT1",
            "expiresAt": now + 48 * 3600 * 1000,
            "refreshedAt": now - 120_000,
        });
        account::save_accounts(std::slice::from_ref(&fresh_depart)).expect("save depart");
    seed_owner_shift_for_saved_accounts();
        let _ = std::fs::remove_file(&live_path);
        let live_for_stub = live_path.clone();
        let (ep, log_depart, srv) = spawn_travel_stub(move |idx, _, path, auth| {
            if idx == 0 {
                let _ = std::fs::create_dir_all(live_for_stub.parent().expect("parent"));
                let body = json!({
                    "account": {"uid": "uid-travel-depart"},
                    "auth": {"accessToken": "AT2", "refreshToken": "RT2", "lastRefreshTime": now - 2_000, "expiresAt": now + 48 * 3600 * 1000}
                });
                let _ = std::fs::write(&live_for_stub, body.to_string());
                return (401, json!({"code": 401, "message": "unauthorized"}));
            }
            if path.ends_with("/config") {
                (200, json!({"code": 0, "data": {"enabled": true, "locations": [{"id": 1, "name": "森之谷"}]}}))
            } else if path.ends_with("/depart") {
                (200, json!({"code": 0, "data": {"state": "traveling"}}))
            } else {
                let state = if auth == "Bearer AT2" && idx == 1 { "idle" } else { "traveling" };
                (200, json!({"code": 0, "data": {"state": state, "arrive_at": 1_700_000_000}}))
            }
        })
        .await;
        sb.set_endpoint("acc-travel-depart", ep);
        let depart_res = sync_account_for_dispatch(&fresh_depart, None).await;
        srv.abort();
        assert_eq!(depart_res["ok"], true);
        assert_eq!(depart_res["state"], "traveling");
        let depart_reqs = crate::modules::locks::recover(&log_depart).clone();
        assert_eq!(depart_reqs.len(), 5, "{depart_reqs:?}");
        assert_eq!(depart_reqs[0].2, "Bearer AT1");
        assert!(depart_reqs[1..].iter().all(|(_, _, auth)| auth == "Bearer AT2"), "{depart_reqs:?}");
    }

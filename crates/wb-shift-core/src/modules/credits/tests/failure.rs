    // 结构化失败透传（需求 A：错误提示可行动化）。
    //
    // 这组用例单独成文件是因为 `tests/resources.rs` / `tests/http.rs` 已经接近 500 行硬线
    // （超线要登记豁免，而它们只是测试集合，拆开比登记更清楚）。全部由 `mod tests` 的
    // `include!` 引入，作用域与其它测试文件相同。

    /// 上游失败带档位时必须原样透传：前端据此给「重新登录 / 检查代理 / 复制诊断」。
    #[test]
    fn credit_failure_result_copies_structured_fields() {
        let account = json!({"id": "acc-1", "nickname": "账号一"});
        let response = json!({
            "code": 401,
            "message": "登录已失效，需要重新登录",
            "failureKind": "login_expired",
            "httpStatus": 401,
        });

        let result = credit_failure_result(&account, &response);
        assert_eq!(result["ok"], false);
        assert_eq!(result["accountId"], "acc-1");
        assert_eq!(
            result[crate::modules::config::FAILURE_KIND_FIELD],
            "login_expired"
        );
        assert_eq!(result[crate::modules::config::HTTP_STATUS_FIELD], 401);
        // 文案一个字都不变：与既有构造器逐字相同。
        let expected = credit_error_result(&account, response_error(&response));
        assert_eq!(result["error"], expected["error"]);
        assert_eq!(result["error"], "登录已失效，需要重新登录");
    }

    /// 没有结构化字段时**不写这些键**：纯本地错误 / 老服务端的形状与改造前逐字段相同。
    #[test]
    fn credit_failure_result_omits_fields_when_absent() {
        let account = json!({"id": "acc-1"});
        let response = json!({"code": 10085, "msg": "请求不合法，如有疑问请联系客服"});

        let result = credit_failure_result(&account, &response);
        assert_eq!(result["ok"], false);
        assert!(result.get("failureKind").is_none(), "不得塞 null 占位");
        assert!(result.get("httpStatus").is_none(), "不得塞 null 占位");
        // 键集与既有构造器完全一致（只多出「有值时才有」的结构化字段）。
        let expected = credit_error_result(&account, response_error(&response));
        assert_eq!(result, expected);
    }

    /// 企业配额失败分支（手里有上游响应）同样透传档位。
    #[test]
    fn enterprise_failure_carries_structured_fields() {
        let account = json!({"id": "acc-9", "nickname": "企业号"});
        let response = json!({
            "code": 502,
            "message": "服务端返回了网页而不是数据，可能是代理或网关拦截",
            "failureKind": "gateway_html",
            "httpStatus": 502,
        });

        let result = enterprise_credit_result(&account, &response, 0);
        assert_eq!(result["ok"], false);
        assert_eq!(result["accountId"], "acc-9");
        assert_eq!(
            result[crate::modules::config::FAILURE_KIND_FIELD],
            "gateway_html"
        );
        assert_eq!(result[crate::modules::config::HTTP_STATUS_FIELD], 502);
    }

    /// 个人版旧接口失败分支（`legacy_credit_result`）同样透传档位，文案不变。
    #[test]
    fn legacy_failure_carries_structured_fields() {
        let account = json!({"id": "acc-legacy", "nickname": "旧接口号"});
        let response = json!({
            "code": -1,
            "message": "返回格式异常（HTTP 502）",
            "failureKind": "malformed",
            "httpStatus": 502,
        });

        let result = legacy_credit_result(&account, &response, 0);
        assert_eq!(result["ok"], false);
        assert_eq!(
            result[crate::modules::config::FAILURE_KIND_FIELD],
            "malformed"
        );
        assert_eq!(result[crate::modules::config::HTTP_STATUS_FIELD], 502);
        assert_eq!(result["error"], "返回格式异常（HTTP 502）");
    }

    /// 成功响应不受影响（走 `credit_result`，不带任何失败字段）。
    #[test]
    fn legacy_success_has_no_failure_fields() {
        let account = json!({"id": "acc-ok"});
        let response = json!({
            "code": 0,
            "data": {"Accounts": [{
                "PackageCode": "TCACA_code_007_nzdH5h4Nl0",
                "PackageName": "活动赠送包",
                "CycleCapacitySizePrecise": "10",
                "CycleCapacityRemainPrecise": "10",
                "DeductionEndTime": 1_800_000_000_000_i64,
                "Status": 0,
            }]},
        });

        let result = legacy_credit_result(&account, &response, 1_800_000_000_000);
        assert_eq!(result["ok"], true);
        assert!(result.get("failureKind").is_none());
        assert!(result.get("httpStatus").is_none());
    }

    // -----------------------------------------------------------------------
    // 401 刷新冷却守卫 + 凭据沿调用链传播（TcpListener + SandboxHome）
    // -----------------------------------------------------------------------

    static CREDITS_API_BASE_OVERRIDE: std::sync::Mutex<Option<(String, String)>> =
        std::sync::Mutex::new(None);

    pub(super) fn api_base_override(account: &Value) -> Option<String> {
        let guard = crate::modules::locks::recover(&CREDITS_API_BASE_OVERRIDE);
        let (key, base) = guard.as_ref()?;
        ["id", "uid"]
            .iter()
            .any(|f| account.get(*f).and_then(Value::as_str) == Some(key.as_str()))
            .then(|| base.clone())
    }

    struct CreditsApiBaseGuard;
    impl CreditsApiBaseGuard {
        fn set(id: &str, base: String) -> Self {
            *crate::modules::locks::recover(&CREDITS_API_BASE_OVERRIDE) =
                Some((id.to_string(), base));
            Self
        }
    }
    impl Drop for CreditsApiBaseGuard {
        fn drop(&mut self) {
            *crate::modules::locks::recover(&CREDITS_API_BASE_OVERRIDE) = None;
        }
    }

    struct CreditsSandboxHome {
        root: std::path::PathBuf,
        previous: Option<std::ffi::OsString>,
    }
    impl CreditsSandboxHome {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "workbuddy-shift-credits-{}",
                uuid::Uuid::new_v4().simple()
            ));
            std::fs::create_dir_all(&root).expect("创建 credits 沙箱家目录");
            let previous = std::env::var_os(crate::modules::config::HOME_ENV_VAR);
            std::env::set_var(crate::modules::config::HOME_ENV_VAR, &root);
            Self { root, previous }
        }
    }
    impl Drop for CreditsSandboxHome {
        fn drop(&mut self) {
            match &self.previous {
                Some(v) => std::env::set_var(crate::modules::config::HOME_ENV_VAR, v),
                None => std::env::remove_var(crate::modules::config::HOME_ENV_VAR),
            }
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn write_sandbox_live(path: &std::path::Path, uid: &str, at: &str, rt: &str, now: i64) {
        std::fs::create_dir_all(path.parent().expect("live 父目录")).expect("创建沙箱 live 目录");
        let body = json!({
            "account": {"uid": uid},
            "auth": {
                "accessToken": at,
                "refreshToken": rt,
                "lastRefreshTime": now - 1_000,
                "expiresAt": now + 72 * 3600 * 1000,
            },
        });
        std::fs::write(path, body.to_string()).expect("写入沙箱 live 凭据");
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct RecordedHttpCall {
        method: String,
        path: String,
        auth: Option<String>,
    }

    async fn read_stub_req(socket: &mut tokio::net::TcpStream) -> RecordedHttpCall {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
        let mut reader = BufReader::new(socket);
        let mut line = String::new();
        let _ = reader.read_line(&mut line).await;
        let mut parts = line.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let path = parts.next().unwrap_or("").to_string();
        let (mut auth, mut len) = (None, 0usize);
        loop {
            line.clear();
            if reader.read_line(&mut line).await.unwrap_or(0) == 0 || line == "\r\n" || line == "\n"
            {
                break;
            }
            if let Some((k, v)) = line.split_once(':') {
                if k.trim().eq_ignore_ascii_case("authorization") {
                    auth = Some(v.trim().to_string());
                } else if k.trim().eq_ignore_ascii_case("content-length") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
        }
        if len > 0 {
            let mut buf = vec![0u8; len];
            let _ = reader.read_exact(&mut buf).await;
        }
        RecordedHttpCall { method, path, auth }
    }

    async fn spawn_credits_stub_server<F>(
        max_requests: usize,
        mut handler: F,
    ) -> (
        String,
        std::sync::Arc<std::sync::Mutex<Vec<RecordedHttpCall>>>,
        tokio::task::JoinHandle<()>,
    )
    where
        F: FnMut(usize, &RecordedHttpCall) -> (u16, Value) + Send + 'static,
    {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("绑定本地测试端口");
        let base_url = format!("http://{}", listener.local_addr().expect("读取本地端口"));
        let recorded = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded_clone = std::sync::Arc::clone(&recorded);
        let handle = tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            for idx in 0..max_requests {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let call = read_stub_req(&mut socket).await;
                let (status, body) = handler(idx, &call);
                crate::modules::locks::recover(&recorded_clone).push(call);
                let payload = body.to_string();
                let reason = match status {
                    200 => "OK",
                    401 => "Unauthorized",
                    _ => "Error",
                };
                let reply = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                    payload.len()
                );
                let _ = socket.write_all(reply.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        (base_url, recorded, handle)
    }

    #[tokio::test]
    async fn authenticated_post_with_account_skips_401_refresh_during_relogin_cooldown() {
        let _env = crate::modules::TEST_ENV_LOCK.lock().await;
        let _sandbox = CreditsSandboxHome::new();
        let now = now_ms();
        let cooling = json!({
            "id": "acc-credits-cooling", "uid": "uid-credits-cooling", "variant": "cn",
            "access_token": "AT1", "refresh_token": "RT1",
            "expiresAt": now + 48 * 3600 * 1000, "refreshedAt": now - 100_000,
            "needs_relogin": true, "needs_relogin_fail_count": 1, "needs_relogin_checked_at": now - 10_000,
        });
        crate::modules::account::save_accounts(std::slice::from_ref(&cooling))
            .expect("写入沙箱账号库");
    seed_owner_shift_for_saved_accounts();

        let (base_url, recorded, handle) = spawn_credits_stub_server(4, |_, _| {
            (401, json!({"code": 401, "message": "unauthorized"}))
        })
        .await;
        let endpoint = format!("{base_url}/billing/meter/test");

        let (resp1, updated1) =
            authenticated_post_with_account(cooling, &endpoint, json!({})).await;
        assert_eq!(resp1["code"], 401);
        assert_eq!(updated1["access_token"], "AT1");

        // 内存快照无标记、但盘上处于冷却窗口内同样跳过 401 刷新重试。
        let unmarked = json!({
            "id": "acc-credits-cooling", "uid": "uid-credits-cooling", "variant": "cn",
            "access_token": "AT1", "refresh_token": "RT1",
            "expiresAt": now + 48 * 3600 * 1000, "refreshedAt": now - 100_000,
        });
        let (resp2, updated2) =
            authenticated_post_with_account(unmarked, &endpoint, json!({})).await;
        handle.abort();

        assert_eq!(resp2["code"], 401);
        assert_eq!(updated2["needs_relogin"], true);
        let calls = crate::modules::locks::recover(&recorded).clone();
        assert_eq!(calls.len(), 2, "两次调用均不应触发 401 重试：{calls:?}");
        assert!(calls.iter().all(|c| c.auth.as_deref() == Some("Bearer AT1")));
    }

    #[tokio::test]
    async fn authenticated_post_with_account_refreshes_on_401_when_unmarked_or_cooldown_expired() {
        let _env = crate::modules::TEST_ENV_LOCK.lock().await;
        let _sandbox = CreditsSandboxHome::new();
        let now = now_ms();
        let live_path = WbVariant::Cn.auth_file_path();

        let unmarked = json!({
            "id": "acc-credits-unmarked", "uid": "uid-credits-unmarked", "variant": "cn",
            "access_token": "AT1", "refresh_token": "RT1",
            "expiresAt": now + 48 * 3600 * 1000, "refreshedAt": now - 100_000,
        });
        crate::modules::account::save_accounts(std::slice::from_ref(&unmarked))
            .expect("写入沙箱账号库");
    seed_owner_shift_for_saved_accounts();

        let live1 = live_path.clone();
        let (base1, rec1, h1) = spawn_credits_stub_server(4, move |idx, _| {
            if idx == 0 {
                write_sandbox_live(&live1, "uid-credits-unmarked", "AT2", "RT2", now);
                (401, json!({"code": 401, "message": "unauthorized"}))
            } else {
                (200, json!({"code": 0, "data": {"ok": true}}))
            }
        })
        .await;
        let (resp1, updated1) =
            authenticated_post_with_account(unmarked, &format!("{base1}/billing/meter/test"), json!({}))
                .await;
        h1.abort();
        assert_eq!(resp1["code"], 0);
        assert_eq!(updated1["access_token"], "AT2");
        assert_eq!(updated1["refresh_token"], "RT2");
        let calls1 = crate::modules::locks::recover(&rec1).clone();
        assert_eq!(calls1.len(), 2);
        assert_eq!(calls1[0].auth.as_deref(), Some("Bearer AT1"));
        assert_eq!(calls1[1].auth.as_deref(), Some("Bearer AT2"));

        // 冷却期已过的 needs_relogin 账号同样允许 401 刷新自愈。
        let _ = std::fs::remove_file(&live_path);
        crate::modules::account::save_accounts(&[]).expect("清空沙箱账号库");
    seed_owner_shift_for_saved_accounts();
        let expired = json!({
            "id": "acc-credits-cooldown-expired", "uid": "uid-credits-cooldown-expired", "variant": "cn",
            "access_token": "AT1", "refresh_token": "RT1",
            "expiresAt": now + 48 * 3600 * 1000, "refreshedAt": now - 200_000,
            "needs_relogin": true, "needs_relogin_fail_count": 1, "needs_relogin_checked_at": now - 120_000,
        });
        // 该账号必须在账号库里（闸门按稳定 id 判定 owner/代次），并 seed owner=shift。
        crate::modules::account::save_accounts(std::slice::from_ref(&expired))
            .expect("写入沙箱账号库");
        seed_owner_shift_for_saved_accounts();
        // 该账号带未确认标记：ensure_fresh_token 会旁路 spawn 一次复核。为让「401 兜底刷新」
        // 与复核都不会打到真实网关，把刷新地址固定到本机桩（成功 200，adopt 路径则不会用到它）。
        let (refresh_url, refresh_stub) = spawn_single_refresh_stub(
            200,
            json!({"code": 0, "data": {
                "accessToken": "AT-refresh", "refreshToken": "RT-refresh",
                "expiresIn": 172800, "refreshExpiresIn": 172800,
            }}),
        )
        .await;
        let _refresh_override = crate::modules::refresh::RefreshUrlOverrideForTest::set(
            "acc-credits-cooldown-expired",
            refresh_url,
        );
        let (base2, rec2, h2) = spawn_credits_stub_server(4, move |idx, _| {
            if idx == 0 {
                write_sandbox_live(&live_path, "uid-credits-cooldown-expired", "AT2", "RT2", now);
                (401, json!({"code": 401, "message": "unauthorized"}))
            } else {
                (200, json!({"code": 0, "data": {"ok": true}}))
            }
        })
        .await;
        let (resp2, updated2) =
            authenticated_post_with_account(expired, &format!("{base2}/billing/meter/test"), json!({}))
                .await;
        h2.abort();
        tokio::task::yield_now().await;
        assert_eq!(resp2["code"], 0);
        // 带未确认标记的账号会旁路 spawn 复核：复核可能先于 401 兜底完成并把新一代写进
        // 账号库。因此这里只断言「已换到非 AT1 的新凭据」，具体是 live adopt 的 AT2 还是
        // 复核拿到的 AT-refresh 都符合契约。
        assert_ne!(updated2["access_token"], json!("AT1"), "{updated2}");
        assert!(
            matches!(updated2["access_token"].as_str(), Some("AT2" | "AT-refresh")),
            "{updated2}"
        );
        // Q24：清标记写的是显式 `null`（不是删键），`null` 与缺键在全部读侧等价。这里按
        // 「不带真值」断言，把「删键 vs 写空值」这个实现细节从契约里拿掉。
        assert!(
            updated2.get("needs_relogin").is_none_or(serde_json::Value::is_null),
            "401 刷新成功后标记必须清掉：{updated2}"
        );
        let calls2 = crate::modules::locks::recover(&rec2).clone();
        assert_eq!(calls2.len(), 2);
        assert_eq!(calls2[0].auth.as_deref(), Some("Bearer AT1"));
        assert!(
            calls2[1].auth.as_deref() != Some("Bearer AT1"),
            "401 兜底必须换到新一代凭据再重试：{calls2:?}"
        );
        refresh_stub.abort();
    }

    #[tokio::test]
    async fn enterprise_credit_reuses_token_refreshed_during_resolve_enterprise_id() {
        let _env = crate::modules::TEST_ENV_LOCK.lock().await;
        let _sandbox = CreditsSandboxHome::new();
        let now = now_ms();
        let live_path = WbVariant::Cn.auth_file_path();

        let account = json!({
            "id": "acc-ent-refresh", "uid": "uid-ent-refresh", "variant": "cn",
            "type": "ultimate", "access_token": "AT1", "refresh_token": "RT1",
            "expiresAt": now + 48 * 3600 * 1000, "refreshedAt": now - 100_000,
        });
        crate::modules::account::save_accounts(std::slice::from_ref(&account))
            .expect("写入沙箱账号库");
    seed_owner_shift_for_saved_accounts();

        let (base_url, recorded, handle) = spawn_credits_stub_server(5, move |idx, call| {
            if idx == 0 && call.path == ENTERPRISE_ACCOUNTS_PATH {
                write_sandbox_live(&live_path, "uid-ent-refresh", "AT2", "RT2", now);
                (401, json!({"code": 401, "message": "unauthorized"}))
            } else if call.path == ENTERPRISE_ACCOUNTS_PATH {
                (200, json!({"code": 0, "data": {"accounts": [{"enterpriseId": "ent-42"}]}}))
            } else {
                (200, json!({"code": 0, "data": {"credit": 100, "limitNum": 1000}}))
            }
        })
        .await;
        let _base_guard = CreditsApiBaseGuard::set("acc-ent-refresh", base_url);
        let result = get_credit_expiry(&account).await;
        handle.abort();

        assert_eq!(result["ok"], true);
        assert_eq!(result["totalRemaining"], 900.0);
        let calls = crate::modules::locks::recover(&recorded).clone();
        assert_eq!(calls.len(), 3);
        assert_eq!((calls[0].method.as_str(), calls[0].auth.as_deref()), ("GET", Some("Bearer AT1")));
        assert_eq!((calls[1].method.as_str(), calls[1].auth.as_deref()), ("GET", Some("Bearer AT2")));
        assert_eq!(
            (calls[2].method.as_str(), calls[2].path.as_str(), calls[2].auth.as_deref()),
            ("POST", ENTERPRISE_USAGE_PATH, Some("Bearer AT2"))
        );
    }

    #[tokio::test]
    async fn credit_queries_skip_401_refresh_during_relogin_cooldown() {
        let _env = crate::modules::TEST_ENV_LOCK.lock().await;
        let _sandbox = CreditsSandboxHome::new();
        let now = now_ms();
        let cn = json!({
            "id": "acc-cn-credit-cool", "uid": "uid-cn-credit-cool", "variant": "cn",
            "access_token": "AT1", "refresh_token": "RT1", "expiresAt": now + 48 * 3600 * 1000,
            "needs_relogin": true, "needs_relogin_fail_count": 1, "needs_relogin_checked_at": now - 10_000,
        });
        let ai = json!({
            "id": "acc-ai-credit-cool", "uid": "uid-ai-credit-cool", "variant": "ai",
            "access_token": "AT-AI-1", "refresh_token": "RT-AI-1", "expiresAt": now + 48 * 3600 * 1000,
            "needs_relogin": true, "needs_relogin_fail_count": 1, "needs_relogin_checked_at": now - 10_000,
        });
        crate::modules::account::save_accounts(&[cn.clone(), ai.clone()]).expect("写入沙箱账号库");
    seed_owner_shift_for_saved_accounts();

        let (base_url, recorded, handle) = spawn_credits_stub_server(10, |_, _| {
            (401, json!({"code": 401, "message": "unauthorized"}))
        })
        .await;
        {
            let _g = CreditsApiBaseGuard::set("acc-cn-credit-cool", base_url.clone());
            assert_eq!(get_credit_expiry(&cn).await["ok"], false);
        }
        {
            let _g = CreditsApiBaseGuard::set("acc-ai-credit-cool", base_url);
            assert_eq!(get_credit_expiry(&ai).await["ok"], false);
        }
        handle.abort();
        let calls = crate::modules::locks::recover(&recorded).clone();
        assert_eq!(calls.len(), 5, "冷却期内不应有任何 401 刷新重试：{calls:?}");
    }

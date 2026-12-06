// 加密导入的探活用例（T23）：解密 → 探活 → 合并写回，三段各自的不变量。
// 与其他 tests/*.rs 一样由 `mod.rs` 的 `mod tests` 通过 `include!` 引入，所以只能用
// 普通注释而不是 `//!`；也正因为同处一个模块，`BRIDGE_PASSWORD` / `bridge_temp_path` /
// `probe_record_json` / 探活串行锁（crate 级 `TEST_ENV_LOCK` 的别名 `PROBE_TEST_LOCK`）
// / `ProbeSandboxHome` 这些夹具可以直接复用，不需要（也不应该）再抄一份——两条导入路径
// 共用同一份探活实现，夹具也该是同一份。
//
// 为什么要单独成文件：`tests/encrypted.rs` 加上这批用例会越过 500 行的文件阈值，
// 而阈值触发的是"职责审查"——「信封的加解密 / 口令策略」与「导入后的探活口径」确实是
// 两件事，就近拆开比给整个文件登记豁免更合适。

// ---------------------------------------------------------------------------
// T23：加密导入的探活（解密 → 探活 → 合并写回）
//
// 这些用例钉的是三条不变量，缺一条这个止血措施就等于没做：
//   1. 加密备份也逐账号给结论（valid / invalid / unknown 三档都覆盖）；
//   2. 每账号**恰好一次**请求、绝不刷新、绝不重试（计数桩 + credential-events）；
//   3. 解密失败与探活失败分开表达：前者 Err 且不写账号库，后者只是 probes 里的 unknown。
//
// 用例一律打本地 TcpListener 桩（不联网），`WB_SHIFT_HOME` 指到临时沙箱（不碰真实账号）。
// ---------------------------------------------------------------------------

/// 按 `Authorization` 里的 token 决定响应的探活桩：一次导入里同时产出三档结论。
///
/// 判定规则（故意简单、可读，不用正则）：token 含 `BAD` ⇒ 401，含 `FORBID` ⇒ 403，
/// 其余 ⇒ 200 + `{"code":0}`。同时**逐 token 计数**，用来断言"每账号恰好 1 次"。
struct PerTokenProbeStub {
    url: String,
    hits: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    handle: tokio::task::JoinHandle<()>,
}

impl PerTokenProbeStub {
    async fn start() -> Self {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("绑定计数探活桩端口");
        let address = listener.local_addr().expect("读取计数探活桩地址");
        let url = format!("http://{address}/billing/meter/get-user-request-usage");
        let hits = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = std::sync::Arc::clone(&hits);
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let mut buffer = vec![0_u8; 4096];
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).to_string();
                let token = request
                    .lines()
                    .find(|line| line.to_ascii_lowercase().starts_with("authorization:"))
                    .and_then(|line| line.split_once(':'))
                    .map(|(_, value)| value.trim().to_string())
                    .unwrap_or_default();
                crate::modules::locks::recover(&seen).push(token.clone());

                let (status, body) = if token.contains("BAD") {
                    (401_u16, r#"{"code":401,"message":"unauthorized"}"#)
                } else if token.contains("FORBID") {
                    (403_u16, r#"{"code":403,"message":"forbidden"}"#)
                } else {
                    (200_u16, r#"{"code":0,"data":{"data":[]}}"#)
                };
                let reason = if (200..300).contains(&status) {
                    "OK"
                } else {
                    "Error"
                };
                let reply = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(reply.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        Self { url, hits, handle }
    }

    fn hits(&self) -> Vec<String> {
        crate::modules::locks::recover(&self.hits).clone()
    }
}

impl Drop for PerTokenProbeStub {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

/// 写一份加密备份夹具，返回文件路径（口令复用 `BRIDGE_PASSWORD`）。
fn write_encrypted_fixture(name: &str, records: &[Value]) -> std::path::PathBuf {
    let path = bridge_temp_path(name);
    export_accounts_encrypted_at(
        &path.to_string_lossy(),
        BRIDGE_PASSWORD,
        records,
        TEST_CREATED_AT,
    )
    .expect("加密导出夹具应成功");
    path
}

/// 三档结论一次覆盖：valid / invalid / unknown 各一条，且每个账号**恰好一次**请求。
///
/// 同时证明「加密导入也要导入」：失效那条同样入库，三个计数不受探活影响。
#[tokio::test]
async fn encrypted_import_probes_each_account_once_with_three_outcomes() {
    let _serial = PROBE_TEST_LOCK.lock().await;
    let _sandbox = ProbeSandboxHome::new();
    let stub = PerTokenProbeStub::start().await;
    set_probe_url_override(Some(stub.url.clone()));

    let records = vec![
        probe_record_json("acc-ok", "uid-ok", Some("AT-GOOD")),
        probe_record_json("acc-bad", "uid-bad", Some("AT-BAD")),
        probe_record_json("acc-forbid", "uid-forbid", Some("AT-FORBID")),
    ];
    let path = write_encrypted_fixture("probe-three", &records);

    // 段 1：解密。
    let backup =
        decrypt_backup_at(&path.to_string_lossy(), BRIDGE_PASSWORD).expect("同一口令应能解开夹具");
    assert_eq!(backup.record_count(), 3, "整份备份都要参与探活与合并");

    // 段 2：探活。
    let probes = probe_backup(&backup).await;
    assert_eq!(probes.len(), 3, "逐账号一条结论");
    assert_eq!(probes[0]["status"], PROBE_STATUS_VALID);
    assert_eq!(probes[1]["status"], PROBE_STATUS_INVALID);
    assert_eq!(probes[1]["httpStatus"], 401);
    assert_eq!(probes[2]["status"], PROBE_STATUS_UNKNOWN);
    assert_eq!(probes[2]["httpStatus"], 403);
    assert!(
        probes[2]["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("不等于凭据失效")),
        "未知态必须写清为什么：{}",
        probes[2]
    );

    // 计数桩：每个账号恰好一次请求，一个不多一个不少（绝不重试、绝不刷新）。
    let hits = stub.hits();
    assert_eq!(hits.len(), 3, "每账号恰好 1 次请求：{hits:?}");
    for token in ["AT-GOOD", "AT-BAD", "AT-FORBID"] {
        let count = hits.iter().filter(|hit| hit.contains(token)).count();
        assert_eq!(count, 1, "`{token}` 必须恰好一次：{hits:?}");
    }

    // 段 3：合并写回。已失效的那条照样入库（只标记、不拦截）。
    let result = merge_backup(backup, probes).expect("合并写回应成功");
    assert_eq!(result.imported, 3, "失效不阻止导入");
    assert_eq!(result.skipped, 0);
    assert_eq!(result.probes.len(), 3, "结论要随结果回给宿主");
    assert_eq!(
        crate::modules::account::load_accounts().len(),
        3,
        "三段走完账号库应有 3 条"
    );

    // 探活期间不得产生任何刷新事件（拿刷新当探活 = 一次轮换，会顶掉另一台机器）。
    let refreshed: Vec<Value> = crate::modules::credential_events::recent(50)
        .iter()
        .filter(|event| {
            event.get("action").and_then(Value::as_str)
                == Some(crate::modules::credential_events::ACTION_REFRESHED)
        })
        .cloned()
        .collect();
    assert!(
        refreshed.is_empty(),
        "加密导入探活不得产生刷新事件：{refreshed:?}"
    );

    set_probe_url_override(None);
    let _ = std::fs::remove_file(&path);
}

/// 离线 / 网络失败 ⇒ 一律 `unknown`，绝不伪造成 `valid`，也照样导入。
#[tokio::test]
async fn encrypted_import_offline_probe_is_unknown_not_valid() {
    let _serial = PROBE_TEST_LOCK.lock().await;
    let _sandbox = ProbeSandboxHome::new();
    // `.invalid` 顶级域由 RFC 6761 保证不可解析：本机即使有系统代理也只会回落成 5xx。
    set_probe_url_override(Some(
        "http://probe.invalid/billing/meter/get-user-request-usage".to_string(),
    ));

    let records = vec![probe_record_json("acc-off", "uid-off", Some("AT-OFF"))];
    let path = write_encrypted_fixture("probe-offline", &records);

    let backup = decrypt_backup_at(&path.to_string_lossy(), BRIDGE_PASSWORD).expect("解密应成功");
    let probes = probe_backup(&backup).await;
    assert_eq!(probes.len(), 1);
    assert_eq!(
        probes[0]["status"], PROBE_STATUS_UNKNOWN,
        "离线不得判为有效，也不得判为失效：{}",
        probes[0]
    );

    let result = merge_backup(backup, probes).expect("未知态照样导入");
    assert_eq!(result.imported, 1);

    set_probe_url_override(None);
    let _ = std::fs::remove_file(&path);
}

/// 信封凭据（`$wbEncrypted`）本机解不开：一个字节都不发，结论是 `unknown` 而不是 `invalid`。
#[tokio::test]
async fn encrypted_import_skips_request_for_envelope_credential() {
    let _serial = PROBE_TEST_LOCK.lock().await;
    let _sandbox = ProbeSandboxHome::new();
    let stub = PerTokenProbeStub::start().await;
    set_probe_url_override(Some(stub.url.clone()));

    let records = vec![probe_record_json("acc-env", "uid-env", None)];
    let path = write_encrypted_fixture("probe-envelope", &records);

    let backup = decrypt_backup_at(&path.to_string_lossy(), BRIDGE_PASSWORD).expect("解密应成功");
    let probes = probe_backup(&backup).await;
    assert_eq!(probes[0]["status"], PROBE_STATUS_UNKNOWN);
    assert!(probes[0]["httpStatus"].is_null());
    assert!(stub.hits().is_empty(), "信封凭据不得发出任何请求");

    let result = merge_backup(backup, probes).expect("信封凭据仍可导入");
    assert_eq!(result.imported, 1);

    set_probe_url_override(None);
    let _ = std::fs::remove_file(&path);
}

/// 跳过探活：一个请求都不发，`probes` 为空，计数与改造前的
/// `import_accounts_encrypted_at` 逐字一致（旧调用方走的就是这一档）。
#[tokio::test]
async fn encrypted_import_skip_probe_sends_nothing_and_keeps_old_counters() {
    let _serial = PROBE_TEST_LOCK.lock().await;
    let _sandbox = ProbeSandboxHome::new();
    let stub = PerTokenProbeStub::start().await;
    set_probe_url_override(Some(stub.url.clone()));

    // 两条明文 token + 一条没有凭据（会被跳过）：三档计数都要能与旧入口对齐。
    let records = vec![
        probe_record_json("acc-s1", "uid-s1", Some("AT-S1")),
        probe_record_json("acc-s2", "uid-s2", Some("AT-S2")),
        json!({ "id": "acc-s3", "uid": "uid-s3", "nickname": "无凭据" }),
    ];
    let path = write_encrypted_fixture("probe-skip", &records);

    let backup = decrypt_backup_at(&path.to_string_lossy(), BRIDGE_PASSWORD).expect("解密应成功");
    let result = merge_backup(backup, Vec::new()).expect("跳过探活仍要导入");
    assert_eq!(result.imported, 2);
    assert_eq!(result.skipped, 1);
    assert_eq!(result.overwritten, 0);
    assert!(result.probes.is_empty(), "跳过探活不得带任何探活结论");
    assert!(stub.hits().is_empty(), "跳过探活不得发任何请求");
    // 账号库长度钉死：两条明文 token 入库、无凭据那条跳过，库内恰好 2 条。
    // 之前只断言计数、不断言库长度，HOME 被别的模块还原后夹具写进真实库也会全绿。
    assert_eq!(
        crate::modules::account::load_accounts().len(),
        2,
        "跳过探活合并写回后账号库应恰好 2 条"
    );

    // 旧入口（不探活）在同一个库上再跑一遍：这两条 uid 已在库里的账号**全部命中覆盖**，
    // 所以 `overwritten` 从 0 变成 2 —— 这正是改造前 `import_accounts_encrypted_at`
    // 的原有语义（同 uid 覆盖、保留导入记录），与探活开关无关。
    let legacy = import_accounts_encrypted_at(&path.to_string_lossy(), BRIDGE_PASSWORD)
        .expect("旧入口仍应可用");
    assert_eq!(legacy.imported, result.imported, "旧入口计数不得变化");
    assert_eq!(legacy.skipped, result.skipped, "缺凭据的那条仍然被跳过");
    assert_eq!(legacy.overwritten, 2, "第二次导入同一份备份应全部计为覆盖");
    assert!(legacy.probes.is_empty(), "旧入口本来就不探活");
    assert!(stub.hits().is_empty(), "旧入口同样不得发请求");
    assert_eq!(
        crate::modules::account::load_accounts().len(),
        2,
        "旧入口重复导入同 uid 应覆盖而不是追加副本，库内仍为 2 条"
    );

    set_probe_url_override(None);
    let _ = std::fs::remove_file(&path);
}

/// 解密失败（错口令）与探活失败分开表达：前者 `Err` 且账号库一个字节都不改、一个请求都不发。
#[tokio::test]
async fn encrypted_import_decrypt_failure_writes_nothing_and_probes_nothing() {
    let _serial = PROBE_TEST_LOCK.lock().await;
    let _sandbox = ProbeSandboxHome::new();
    let stub = PerTokenProbeStub::start().await;
    set_probe_url_override(Some(stub.url.clone()));

    // 账号库里先放一条本地账号：错口令必须让它原样留在盘上。
    let existing = vec![record("local-1", Some("uid-local-1"), "本地号", None, true)];
    crate::modules::account::save_accounts(&existing).expect("写入沙箱账号库");

    let records = vec![probe_record_json("acc-x", "uid-x", Some("AT-X"))];
    let path = write_encrypted_fixture("decrypt-fail", &records);

    let error = decrypt_backup_at(&path.to_string_lossy(), "wrong-password-entirely")
        .expect_err("错口令必须在解密段失败");
    assert!(
        error.contains("密码错误") || error.contains("损坏"),
        "错误应是可读文案：{error}"
    );
    assert!(!error.contains(BRIDGE_PASSWORD), "错误文案不得包含口令：{error}");

    // 解密段失败 ⇒ 后面两段根本没被调用：没有请求，账号库与写之前逐字相同。
    assert!(stub.hits().is_empty(), "解密失败不得发出任何探活请求");
    let after = crate::modules::account::load_accounts();
    assert_eq!(after, existing, "解密失败不得写入任何账号");

    set_probe_url_override(None);
    let _ = std::fs::remove_file(&path);
}

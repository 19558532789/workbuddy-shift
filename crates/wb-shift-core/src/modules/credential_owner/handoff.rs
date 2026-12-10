//! 切走 / 切回时的**客户端登录态快照**交接。
//!
//! # 为什么需要它
//!
//! WorkBuddy 5.6+ 把 live 凭据写成 `$wbEncrypted` 信封，且**同一时刻只保存当前账号的
//! 令牌**（顶层 `auth`；`accounts[]` / `allAccounts[]` 只有资料、没有 refresh token）。
//! Shift 按设计只解 access token、不解 refresh token，所以「切走再切回」时手上没有可
//! 证明的代次，旧实现只能把账号标成 `handoff_pending`，切回必须重新 OAuth——用户体感就是
//! 「每次切号都要重登一次」。
//!
//! 切走时把 `account` + `auth` 两棵 JSON 子树**原样**存一份；切回时原样写回，等于把客户端
//! 自己写下的那一代交还给它：不解密、不重放、不新造令牌，因此不会触发服务端的 RT 重用
//! 检测（12153 / `invalid_grant`）。
//!
//! # 安全边界（任何一条不满足都退回 OAuth，绝不硬写）
//!
//! - `uid` 必须与目标账号一致；
//! - 快照的 `refreshExpiresAt`（或 `lastRefreshTime + refreshExpiresIn`）必须仍有余量；
//! - 客户端在快照之后写过 `.logged-out`（退出登录会吊销服务端会话）→ 失效；
//! - 信封 `keyId` 与当前客户端不一致（重装 / 换机 / keyblob 重建）→ 失效；
//! - 有可用快照的账号**禁止** `claim_back_ownership`：账号库里的明文副本可能是旧的，
//!   一旦允许 Shift 拿它刷新就会重开 12153 的口子（见 `gate.rs` 的守卫）。
//!
//! 快照只落在本机存储根（`<store_dir>/credential-owner-handoffs/`），与 `accounts.json`
//! 同级、本机私有，不进导出 / 备份 / 设置包。

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

use crate::modules::account;
use crate::modules::at_rest;
use crate::modules::auth_file;
use crate::modules::config::{atomic_write, now_ms, store_dir};
use crate::modules::variant::WbVariant;

/// 快照目录（相对工具存储根）。
const HANDOFF_DIR: &str = "credential-owner-handoffs";
const SCHEMA_VERSION: u64 = 1;
/// 恢复时给 refresh token 留的余量：快到期就不要再写回，直接让用户重登。
const REFRESH_MARGIN_MS: i64 = 60 * 60 * 1000;
/// 快照时间戳允许的本机时钟偏差。
const CLOCK_SKEW_MS: i64 = 5 * 60 * 1000;

/// 一份 live 登录态快照（`account` / `auth` 原样保存，信封不解密）。
#[derive(Debug, Clone)]
pub(crate) struct Snapshot {
    pub(crate) account: Value,
    pub(crate) auth: Value,
    pub(crate) uid: String,
    pub(crate) captured_at: i64,
    pub(crate) source_path: String,
}

// ---------------------------------------------------------------------------
// 采集
// ---------------------------------------------------------------------------

/// 从 live 认证文件根对象构造快照（纯函数）。
///
/// 要求 `account.uid` 非空、`auth` 是对象且带 `refreshToken`：没有 refresh token 的
/// 「登录态」写回去只会让客户端显示未登录，不如不存。
pub(crate) fn snapshot_from_root(
    root: &Value,
    source_path: &Path,
    captured_at: i64,
) -> Option<Snapshot> {
    let account = root.get("account").filter(|value| value.is_object())?;
    let auth = root.get("auth").filter(|value| value.is_object())?;
    let uid = account
        .get("uid")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())?
        .to_string();
    let refresh = auth.get("refreshToken")?;
    if !refresh.is_string() && !refresh.is_object() {
        return None;
    }
    Some(Snapshot {
        account: account.clone(),
        auth: auth.clone(),
        uid,
        captured_at,
        source_path: source_path.to_string_lossy().to_string(),
    })
}

/// 切走前保存当前 live 账号的登录态快照。
///
/// 失败一律返回 `Err` 由调用方降级（记 `handoff_pending`），**不得**阻断切号：
/// 没有快照只是切回要 OAuth，和改造前一样。
pub(crate) fn capture(variant: WbVariant, account: &Value) -> Result<(), String> {
    let path = variant.auth_file_path();
    let root = auth_file::read_auth_file(variant)
        .ok_or_else(|| "认证文件不可读，未保存登录态快照".to_string())?;
    if !auth_file::same_account(account, &root) {
        return Err("认证文件当前不是该账号，未保存登录态快照".to_string());
    }
    let snapshot = snapshot_from_root(&root, &path, now_ms())
        .ok_or_else(|| "认证文件缺少 account/auth 或 refreshToken，未保存登录态快照".to_string())?;
    if Some(snapshot.uid.as_str()) != uid_of(account).as_deref() {
        return Err("认证文件 uid 与账号不一致，未保存登录态快照".to_string());
    }
    save_at(&store_dir(), &snapshot)
}

// ---------------------------------------------------------------------------
// 判定与恢复
// ---------------------------------------------------------------------------

/// 该账号是否有**可用**的登录态快照（切号前置闸与界面徽标共用这一口径）。
pub(crate) fn is_available(account: &Value) -> bool {
    is_available_at(&store_dir(), account, now_ms())
}

fn is_available_at(store_root: &Path, account: &Value, now: i64) -> bool {
    let Some(uid) = uid_of(account) else {
        return false;
    };
    let Some(snapshot) = read_snapshot_at(store_root, &uid) else {
        return false;
    };
    validate(&snapshot, account::variant_of(account), account, now).is_ok()
}

/// 切回时按快照恢复。
///
/// - `Ok(false)`：没有快照（调用方继续走原有的明文写回路径）；
/// - `Ok(true)`：已按快照写回并清除退出标记；
/// - `Err`：有快照但不可用（过期 / 换 key / 客户端退出过登录）。调用方必须**中止切号**
///   并提示 OAuth，绝不能回退到「写账号库里的旧明文 RT」。
pub(crate) fn restore_for_switch(account: &Value, variant: WbVariant) -> Result<bool, String> {
    let store_root = store_dir();
    let Some(uid) = uid_of(account) else {
        return Ok(false);
    };
    if read_snapshot_at(&store_root, &uid).is_none() {
        return Ok(false);
    }
    // 有快照才抢凭据写锁：没有快照时不要制造无谓的锁竞争（刷新侧可能正持有）。
    let _lock = auth_file::try_acquire_credential_write_lock()?;
    restore_at(
        &store_root,
        &variant.auth_file_write_targets(),
        account,
        variant,
        now_ms(),
    )
}

fn restore_at(
    store_root: &Path,
    targets: &[PathBuf],
    account: &Value,
    variant: WbVariant,
    now: i64,
) -> Result<bool, String> {
    let Some(uid) = uid_of(account) else {
        return Ok(false);
    };
    let Some(snapshot) = read_snapshot_at(store_root, &uid) else {
        return Ok(false);
    };
    validate(&snapshot, variant, account, now)?;
    if targets.is_empty() {
        return Err("没有可写的认证文件位置".to_string());
    }
    for path in targets {
        write_snapshot_at(path, &snapshot)?;
    }
    forget_at(store_root, &uid);
    Ok(true)
}

/// 快照可用性校验：任何一条不满足都拒绝（宁可多一次 OAuth，也不写回死令牌）。
fn validate(
    snapshot: &Snapshot,
    variant: WbVariant,
    account: &Value,
    now: i64,
) -> Result<(), String> {
    let target_uid = uid_of(account).ok_or_else(|| "账号缺少 uid，无法按快照恢复".to_string())?;
    if target_uid != snapshot.uid {
        return Err("快照属于另一个账号，已拒绝恢复".to_string());
    }
    if snapshot.captured_at > now.saturating_add(CLOCK_SKEW_MS) {
        return Err("快照时间戳晚于本机时钟，已拒绝恢复".to_string());
    }
    if let Some(expires_at) = refresh_expires_at(&snapshot.auth) {
        if now.saturating_add(REFRESH_MARGIN_MS) >= expires_at {
            return Err("快照里的登录态已过期，请重新登录该账号".to_string());
        }
    }
    let expected_key = auth_key_id(&snapshot.auth);
    let mut paths: Vec<PathBuf> = vec![PathBuf::from(&snapshot.source_path)];
    for path in variant.auth_file_write_targets() {
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    for path in paths {
        // 退出登录会吊销服务端会话：标记比快照新，说明这一代已经作废。
        if let Some(marker_ms) = marker_mtime_ms(&path) {
            if marker_ms > snapshot.captured_at {
                return Err("客户端在该快照之后退出过登录，快照已失效".to_string());
            }
        }
        // 换机 / 重装 / keyblob 重建后信封解不开：keyId 变了就不要写回。
        if let (Some(expected), Some(current_root)) =
            (expected_key.as_deref(), auth_file::read_auth_file_at(&path))
        {
            if let Some(current) = current_root.get("auth").and_then(auth_key_id) {
                if current != expected {
                    return Err("客户端加密密钥已变化（重装或换机），快照无法解密".to_string());
                }
            }
        }
    }
    Ok(())
}

/// 把快照写进一个认证文件：保留其它账号资料，只把目标账号换成快照里的 `account`+`auth`。
fn write_snapshot_at(path: &Path, snapshot: &Snapshot) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("创建认证目录失败：{error}"))?;
    }
    let existing = auth_file::read_auth_file_at(path);
    let root = apply_snapshot(existing, &snapshot.account, &snapshot.auth, &snapshot.uid);
    let content = serde_json::to_string_pretty(&root).map_err(|error| error.to_string())?;
    atomic_write(path, &content).map_err(|error| format!("写入认证文件失败：{error}"))?;
    // 写后按值校验：信封是对象，必须按 JSON 值比较，不能按字符串。
    let written = auth_file::read_auth_file_at(path)
        .ok_or_else(|| "认证文件写后不可读，未恢复登录态".to_string())?;
    let written_token = written
        .get("auth")
        .and_then(|auth| auth.get("refreshToken"));
    if written_token != snapshot.auth.get("refreshToken") {
        return Err("认证文件写后校验失败，未恢复登录态".to_string());
    }
    auth_file::clear_logout_marker(path)?;
    Ok(())
}

/// 合并规则（纯函数，单测直接断言）：
///
/// - `account` / `auth` 原样覆盖（信封逐字节保留）；
/// - `accounts[]` / `allAccounts[]` 里同 uid 的条目替换成快照账号，其余条目只把
///   `lastLogin` 置 false（客户端按第一条 true 选当前账号）；
/// - 其它顶层字段原样保留，避免客户端版本差异导致丢字段。
pub(crate) fn apply_snapshot(
    existing: Option<Value>,
    account: &Value,
    auth: &Value,
    uid: &str,
) -> Value {
    let mut root = match existing {
        Some(value) if value.is_object() => value,
        _ => json!({}),
    };
    let mut current = account.clone();
    if let Some(map) = current.as_object_mut() {
        map.insert("lastLogin".to_string(), json!(true));
    }
    let mut entry = current.clone();
    let mut list = root
        .get("allAccounts")
        .or_else(|| root.get("accounts"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    list.retain(|item| entry_uid(item).as_deref() != Some(uid));
    for item in list.iter_mut() {
        if let Some(map) = item.as_object_mut() {
            map.insert("lastLogin".to_string(), json!(false));
        }
    }
    if let Some(map) = entry.as_object_mut() {
        map.insert("lastLogin".to_string(), json!(true));
    }
    list.push(entry);
    root["accounts"] = json!(list.clone());
    root["allAccounts"] = json!(list);
    root["account"] = current;
    root["auth"] = auth.clone();
    root
}

// ---------------------------------------------------------------------------
// 清理
// ---------------------------------------------------------------------------

/// 账号重登 / 删除时丢弃快照：那一代已经被新登录取代，留着只会误导。
pub(crate) fn forget(account: &Value) {
    if let Some(uid) = uid_of(account) {
        forget_at(&store_dir(), &uid);
    }
}

fn forget_at(store_root: &Path, uid: &str) {
    let Some(path) = sidecar_path(store_root, uid) else {
        return;
    };
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => eprintln!("[handoff] 删除登录态快照失败：{error}"),
    }
}

// ---------------------------------------------------------------------------
// 持久化
// ---------------------------------------------------------------------------

fn handoff_dir(store_root: &Path) -> PathBuf {
    store_root.join(HANDOFF_DIR)
}

/// 文件名用 `sha256(uid)`：uid 可能带路径分隔符（导入数据），不能直接拼。
fn sidecar_path(store_root: &Path, uid: &str) -> Option<PathBuf> {
    if uid.trim().is_empty() {
        return None;
    }
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(uid.as_bytes());
    let mut name = String::with_capacity(32);
    for byte in digest.iter().take(16) {
        name.push_str(&format!("{byte:02x}"));
    }
    Some(handoff_dir(store_root).join(format!("{name}.json")))
}

fn save_at(store_root: &Path, snapshot: &Snapshot) -> Result<(), String> {
    let path = sidecar_path(store_root, &snapshot.uid)
        .ok_or_else(|| "快照缺少 uid，未保存".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("创建登录态快照目录失败：{error}"))?;
    }
    let payload = json!({
        "schemaVersion": SCHEMA_VERSION,
        "uid": snapshot.uid,
        "capturedAt": snapshot.captured_at,
        "sourcePath": snapshot.source_path,
        "account": snapshot.account,
        "auth": snapshot.auth,
    });
    let text = serde_json::to_string_pretty(&payload)
        .map_err(|error| format!("序列化登录态快照失败：{error}"))?;
    atomic_write(&path, &text).map_err(|error| format!("保存登录态快照失败：{error}"))
}

fn read_snapshot_at(store_root: &Path, uid: &str) -> Option<Snapshot> {
    let path = sidecar_path(store_root, uid)?;
    let text = std::fs::read_to_string(path).ok()?;
    let payload: Value = serde_json::from_str(&text).ok()?;
    if payload.get("schemaVersion").and_then(Value::as_u64) != Some(SCHEMA_VERSION) {
        return None;
    }
    let stored_uid = payload.get("uid").and_then(Value::as_str)?;
    if stored_uid != uid {
        return None;
    }
    let account = payload.get("account").filter(|value| value.is_object())?;
    let auth = payload.get("auth").filter(|value| value.is_object())?;
    let captured_at = payload.get("capturedAt").and_then(Value::as_i64)?;
    let source_path = payload
        .get("sourcePath")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    Some(Snapshot {
        account: account.clone(),
        auth: auth.clone(),
        uid: stored_uid.to_string(),
        captured_at,
        source_path,
    })
}

// ---------------------------------------------------------------------------
// 小工具
// ---------------------------------------------------------------------------

fn uid_of(account: &Value) -> Option<String> {
    account
        .get("uid")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

fn entry_uid(item: &Value) -> Option<String> {
    for key in ["uid", "id"] {
        if let Some(value) = item.get(key).and_then(Value::as_str) {
            let value = value.trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

fn auth_key_id(auth: &Value) -> Option<String> {
    for key in ["refreshToken", "accessToken"] {
        if let Some(key_id) = auth.get(key).and_then(at_rest::key_id_of) {
            return Some(key_id);
        }
    }
    None
}

/// refresh token 的绝对到期时刻（毫秒）。字段缺失返回 `None`（交给其它判据兜底）。
fn refresh_expires_at(auth: &Value) -> Option<i64> {
    if let Some(value) = auth.get("refreshExpiresAt").and_then(Value::as_i64) {
        return Some(normalize_ms(value));
    }
    let last = auth.get("lastRefreshTime").and_then(Value::as_i64)?;
    let seconds = auth.get("refreshExpiresIn").and_then(Value::as_i64)?;
    Some(normalize_ms(last).saturating_add(seconds.saturating_mul(1000)))
}

fn normalize_ms(value: i64) -> i64 {
    if value < 100_000_000_000 {
        value.saturating_mul(1000)
    } else {
        value
    }
}

fn marker_mtime_ms(auth_path: &Path) -> Option<i64> {
    let marker = auth_file::logout_marker_path(auth_path);
    let modified = std::fs::metadata(marker).ok()?.modified().ok()?;
    let elapsed = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
    i64::try_from(elapsed.as_millis()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_root(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("wb-shift-handoff-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("建临时目录");
        root
    }

    #[test]
    fn snapshot_keeps_envelope_verbatim() {
        let envelope = json!({"$wbEncrypted": 1, "envelope": "ZmFrZQ=="});
        let root = json!({
            "account": {"uid": "u1"},
            "auth": {"refreshToken": envelope, "accessToken": {"$wbEncrypted": 1, "envelope": "YQ=="}}
        });
        let snapshot =
            snapshot_from_root(&root, Path::new("/tmp/live.info"), 100).expect("应能构造快照");
        assert_eq!(snapshot.uid, "u1");
        assert_eq!(snapshot.auth["refreshToken"], envelope);
    }

    #[test]
    fn restore_merges_and_normalizes_last_login() {
        let uid = "u-target";
        let snapshot = Snapshot {
            account: json!({"uid": uid, "nickname": "目标"}),
            auth: json!({"refreshToken": "rt-new", "accessToken": "at-new"}),
            uid: uid.to_string(),
            captured_at: 1_000,
            source_path: "/tmp/a.info".to_string(),
        };
        let existing = json!({
            "account": {"uid": "u-other", "lastLogin": true},
            "accounts": [
                {"uid": "u-other", "lastLogin": true},
                {"uid": uid, "lastLogin": false, "nickname": "旧"}
            ],
            "allAccounts": [
                {"uid": "u-other", "lastLogin": true},
                {"uid": uid, "lastLogin": false, "nickname": "旧"}
            ],
            "auth": {"refreshToken": "rt-other"},
            "extra": {"keep": true}
        });
        let merged = apply_snapshot(Some(existing), &snapshot.account, &snapshot.auth, uid);
        assert_eq!(merged["account"]["uid"], uid);
        assert_eq!(merged["account"]["lastLogin"], true);
        assert_eq!(merged["auth"]["refreshToken"], "rt-new");
        assert_eq!(merged["extra"]["keep"], true, "未知顶层字段必须保留");
        let list = merged["allAccounts"].as_array().expect("数组");
        assert_eq!(list.len(), 2, "同 uid 必须替换而不是追加");
        let target = list.iter().find(|item| item["uid"] == uid).expect("目标");
        assert_eq!(target["lastLogin"], true);
        assert_eq!(target["nickname"], "目标");
        let other = list
            .iter()
            .find(|item| item["uid"] == "u-other")
            .expect("其它");
        assert_eq!(other["lastLogin"], false);
    }

    #[test]
    fn restore_rejects_other_uid_and_expired_token() {
        let root = temp_root("reject");
        let uid = "u1";
        let now = now_ms();
        let snapshot = Snapshot {
            account: json!({"uid": uid}),
            auth: json!({
                "refreshToken": "rt",
                "refreshExpiresAt": now + 10 * 24 * 3600 * 1000
            }),
            uid: uid.to_string(),
            captured_at: now,
            source_path: root.join("a.info").to_string_lossy().to_string(),
        };
        let account = json!({"uid": uid});
        let other = json!({"uid": "u2"});
        let variant = WbVariant::Cn;
        assert!(
            validate(&snapshot, variant, &other, now).is_err(),
            "跨 uid 必须拒绝"
        );
        assert!(validate(&snapshot, variant, &account, now).is_ok());

        // 只剩 30 分钟：小于 1 小时余量，必须判过期而不是写回一个马上失效的登录态。
        let nearly = Snapshot {
            auth: json!({
                "refreshToken": "rt",
                "refreshExpiresAt": now + 30 * 60 * 1000
            }),
            ..snapshot.clone()
        };
        let error = validate(&nearly, variant, &account, now).expect_err("过期必须拒绝");
        assert!(error.contains("过期"), "{error}");
    }

    #[test]
    fn restore_rejects_newer_logout_marker() {
        let root = temp_root("marker");
        let auth_path = root.join("a.info");
        std::fs::write(&auth_path, "{}").expect("写认证文件");
        let marker = auth_file::logout_marker_path(&auth_path);
        std::fs::write(&marker, "").expect("写退出标记");
        // 标记 mtime 必然晚于 1970 年的 capturedAt。
        let snapshot = Snapshot {
            account: json!({"uid": "u1"}),
            auth: json!({"refreshToken": "rt", "refreshExpiresAt": i64::MAX}),
            uid: "u1".to_string(),
            captured_at: 1_000,
            source_path: auth_path.to_string_lossy().to_string(),
        };
        let error = validate(&snapshot, WbVariant::Cn, &json!({"uid": "u1"}), now_ms())
            .expect_err("退出过登录必须拒绝");
        assert!(error.contains("退出过登录"), "{error}");
    }

    #[test]
    fn restore_at_writes_and_consumes_snapshot() {
        let store = temp_root("store");
        let auth_path = store.join("live.info");
        let uid = "u1";
        let snapshot = Snapshot {
            account: json!({"uid": uid, "nickname": "目标"}),
            auth: json!({"refreshToken": "rt-new", "accessToken": "at-new"}),
            uid: uid.to_string(),
            captured_at: now_ms(),
            source_path: auth_path.to_string_lossy().to_string(),
        };
        save_at(&store, &snapshot).expect("保存快照");
        assert!(read_snapshot_at(&store, uid).is_some());

        let restored = restore_at(
            &store,
            std::slice::from_ref(&auth_path),
            &json!({"uid": uid}),
            WbVariant::Cn,
            now_ms(),
        )
        .expect("应恢复成功");
        assert!(restored);
        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(&auth_path).expect("读回"))
                .expect("JSON");
        assert_eq!(written["auth"]["refreshToken"], "rt-new");
        assert_eq!(written["account"]["uid"], uid);
        assert!(
            read_snapshot_at(&store, uid).is_none(),
            "恢复成功后快照必须被消费，避免下一代被旧快照覆盖"
        );
    }

    #[test]
    fn availability_requires_matching_uid_and_live_token() {
        let store = temp_root("avail");
        let uid = "u1";
        let now = now_ms();
        let snapshot = Snapshot {
            account: json!({"uid": uid}),
            auth: json!({
                "refreshToken": "rt",
                "refreshExpiresAt": now + 10 * 24 * 3600 * 1000
            }),
            uid: uid.to_string(),
            captured_at: now,
            source_path: store.join("live.info").to_string_lossy().to_string(),
        };
        save_at(&store, &snapshot).expect("保存快照");
        assert!(is_available_at(&store, &json!({"uid": uid}), now));
        assert!(
            !is_available_at(&store, &json!({"uid": "someone-else"}), now),
            "跨 uid 不得判为可用"
        );
    }

    #[test]
    fn restore_at_reports_missing_snapshot_without_writing() {
        let store = temp_root("empty");
        let auth_path = store.join("live.info");
        assert!(!restore_at(
            &store,
            std::slice::from_ref(&auth_path),
            &json!({"uid": "u1"}),
            WbVariant::Cn,
            now_ms()
        )
        .expect("没有快照不算错误"));
        assert!(!auth_path.exists());
    }
}

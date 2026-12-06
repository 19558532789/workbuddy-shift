//! 关联组列表的冷启动磁盘缓存（D5）。
//!
//! 只缓存**派生结果**（`list` 载荷），不缓存任何会话正文：载荷里只有标题、计数、
//! 摘要与判定状态，没有 `text`。缓存放在 `WB_SHIFT_HOME/cache/session-groups-v1/`，
//! 与账号库、关联表、客户端数据目录完全隔离。
//!
//! 有效性由**指纹**保证，而不是 TTL：指纹覆盖关联主表、账号库、每个成员的正文文件
//! （长度 + mtime）与基线文件。任何一项变化都会换指纹，旧条目只会被 LRU 淘汰，不会被误用。
//! 读不出来 / 版本不符 / 指纹不符一律当作未命中（损坏就删掉重算），绝不把缓存当权威。
//!
//! 开关：`WB_SHIFT_DISK_CACHE=0` 整体关闭（读取与写入都不做）。
//!
//! 只对 WorkBuddy 客户端生效：IDE / VS Code 插件 / JetBrains 的会话存储各有自己的
//! 索引与生命周期，暂不纳入本缓存（[`fingerprint`] 返回 `None` 时直接跳过）。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::view::{project_body_path, ProjectIndexMap};
use super::SessionClient;
use crate::modules::session::SessionPaths;
use crate::modules::session_link::{member_variant, LinkGroup, LinkMember};
use crate::modules::variant::WbVariant;

/// 缓存格式版本：载荷形状或指纹口径变化时必须 +1，旧目录整体失效。
const CACHE_VERSION: u32 = 1;
/// 目录总字节上限（需求：≤200MB）。
const MAX_TOTAL_BYTES: u64 = 200 * 1024 * 1024;
/// 单条目上限：超过就不写（列表载荷正常只有几百 KB 到几 MB）。
const MAX_ENTRY_BYTES: usize = 64 * 1024 * 1024;
/// 条目数上限（客户端 × 档位组合远小于此，多出来的按最旧淘汰）。
const MAX_ENTRIES: usize = 12;

/// 磁盘缓存开关（默认开；`WB_SHIFT_DISK_CACHE=0` 关闭）。
fn enabled() -> bool {
    !matches!(
        std::env::var("WB_SHIFT_DISK_CACHE").as_deref(),
        Ok("0") | Ok("false") | Ok("off")
    )
}

/// 缓存根目录：`WB_SHIFT_HOME/cache/session-groups-v1`。
pub(super) fn cache_dir() -> PathBuf {
    crate::modules::config::store_dir()
        .join("cache")
        .join("session-groups-v1")
}

/// 清空磁盘缓存，返回释放的字节数。目录不存在时返回 0。
pub fn clear() -> Result<u64, String> {
    clear_dir(&cache_dir())
}

fn clear_dir(dir: &Path) -> Result<u64, String> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(format!("读取缓存目录失败：{error}")),
    };
    let mut freed = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        let len = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
        match fs::remove_file(&path) {
            Ok(()) => freed = freed.saturating_add(len),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("删除缓存文件失败：{error}")),
        }
    }
    Ok(freed)
}

/// 一次指纹计算需要的现场。
pub(super) struct FingerprintInput<'a> {
    pub(super) client: SessionClient,
    pub(super) scope: Option<WbVariant>,
    pub(super) paths: &'a SessionPaths,
    pub(super) groups: &'a [&'a LinkGroup],
    pub(super) project_index: &'a ProjectIndexMap,
}

/// 计算本次列表载荷的指纹；不支持的客户端返回 `None`（不缓存）。
pub(super) fn fingerprint(input: &FingerprintInput<'_>) -> Option<u64> {
    if input.client != SessionClient::Workbuddy {
        return None;
    }
    let mut hasher = Fnv1a::new();
    hasher.str("wb-session-groups-disk");
    hasher.u32(CACHE_VERSION);
    hasher.str(env!("CARGO_PKG_VERSION"));
    hasher.str(input.client.as_str());
    hasher.str(input.scope.map(WbVariant::as_str).unwrap_or("all"));
    hasher.stamp(&input.paths.session_links_file());
    hasher.stamp(&crate::modules::account::accounts_file_in(
        &input.paths.store_root,
    ));

    // 数据根按成员档位收集：跨档组要覆盖两个库。
    let mut variants: Vec<WbVariant> = Vec::new();
    for group in input.groups {
        for member in &group.members {
            let variant = member_variant(group, member);
            if !variants.contains(&variant) {
                variants.push(variant);
            }
        }
    }
    for variant in variants {
        let paths = SessionPaths::for_variant(variant);
        hasher.stamp(&paths.workbuddy_db());
        hasher.stamp(&append_suffix(&paths.workbuddy_db(), "-wal"));
    }

    for group in input.groups {
        hasher.str(&group.id);
        hasher.str(group.variant.as_str());
        for member in &group.members {
            hash_member(&mut hasher, input.project_index, group, member);
        }
        for pair in &group.pair_bases {
            hasher.str(&pair.baseline_ref);
            hasher.u32(pair.normalization_version);
            hasher.stamp(
                &input
                    .paths
                    .baselines_dir()
                    .join(format!("{}.json", pair.baseline_ref)),
            );
        }
    }
    Some(hasher.finish())
}

fn hash_member(
    hasher: &mut Fnv1a,
    project_index: &ProjectIndexMap,
    group: &LinkGroup,
    member: &LinkMember,
) {
    let variant = member_variant(group, member);
    hasher.str(&member.member_id);
    hasher.str(&member.session_id);
    hasher.str(member.state.as_str());
    hasher.str(variant.as_str());
    let paths = SessionPaths::for_variant(variant);
    match project_body_path(project_index, &paths, variant, &member.session_id) {
        Some(path) => {
            hasher.byte(1);
            hasher.stamp(&path);
        }
        None => hasher.byte(0),
    }
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut value = path.as_os_str().to_os_string();
    value.push(suffix);
    PathBuf::from(value)
}

/// 缓存条目文件：`{client}-{scope}.json`。
fn entry_path(dir: &Path, client: SessionClient, scope: Option<WbVariant>) -> PathBuf {
    dir.join(format!(
        "{}-{}.json",
        client.as_str(),
        scope.map(WbVariant::as_str).unwrap_or("all")
    ))
}

#[derive(Debug, Serialize, Deserialize)]
struct DiskEntry {
    version: u32,
    fingerprint: String,
    #[serde(default)]
    created_at: i64,
    payload: Value,
}

/// 读缓存：指纹不符 / 损坏 / 版本不符都按未命中处理；损坏文件顺手删除。
pub(super) fn load(
    dir: &Path,
    client: SessionClient,
    scope: Option<WbVariant>,
    fingerprint: u64,
) -> Option<Value> {
    if !enabled() {
        return None;
    }
    let path = entry_path(dir, client, scope);
    let text = fs::read_to_string(&path).ok()?;
    let entry: DiskEntry = match serde_json::from_str(&text) {
        Ok(entry) => entry,
        Err(_) => {
            let _ = fs::remove_file(&path);
            return None;
        }
    };
    if entry.version != CACHE_VERSION || entry.fingerprint != format!("{fingerprint:016x}") {
        return None;
    }
    Some(entry.payload)
}

/// 写缓存：原子替换 + LRU 限容；失败静默（缓存永远不是正确性的一部分）。
pub(super) fn store(
    dir: &Path,
    client: SessionClient,
    scope: Option<WbVariant>,
    fingerprint: u64,
    payload: &Value,
) {
    if !enabled() {
        return;
    }
    let entry = DiskEntry {
        version: CACHE_VERSION,
        fingerprint: format!("{fingerprint:016x}"),
        created_at: crate::modules::config::now_ms(),
        payload: payload.clone(),
    };
    let Ok(text) = serde_json::to_string(&entry) else {
        return;
    };
    if text.len() > MAX_ENTRY_BYTES {
        return;
    }
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    let path = entry_path(dir, client, scope);
    if crate::modules::session_backup::durable_write_str(&path, &text).is_err() {
        return;
    }
    prune(dir);
}

/// 按「最旧 mtime 优先」淘汰，直到条目数与总字节都回到上限内。
fn prune(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some("json") {
                return None;
            }
            let meta = entry.metadata().ok()?;
            Some((meta.modified().ok()?, meta.len(), path))
        })
        .collect();
    let mut total: u64 = files.iter().map(|(_, len, _)| *len).sum();
    if total <= MAX_TOTAL_BYTES && files.len() <= MAX_ENTRIES {
        return;
    }
    files.sort_by_key(|(modified, _, _)| *modified);
    let mut remaining = files.len();
    for (_, len, path) in files {
        if total <= MAX_TOTAL_BYTES && remaining <= MAX_ENTRIES {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
            remaining = remaining.saturating_sub(1);
        }
    }
}

/// FNV-1a：跨进程、跨构建稳定（`DefaultHasher` 不保证跨版本一致，不能做持久化身份）。
struct Fnv1a(u64);

impl Fnv1a {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
    fn byte(&mut self, byte: u8) {
        self.0 ^= u64::from(byte);
        self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
    }
    fn u64(&mut self, value: u64) {
        for byte in value.to_le_bytes() {
            self.byte(byte);
        }
    }
    fn u32(&mut self, value: u32) {
        for byte in value.to_le_bytes() {
            self.byte(byte);
        }
    }
    /// 长度前缀 + 内容，避免「ab|c」与「a|bc」撞成同一串。
    fn str(&mut self, value: &str) {
        self.u64(value.len() as u64);
        for byte in value.as_bytes() {
            self.byte(*byte);
        }
    }
    /// 文件身份：缺失记 0，存在记 1 + 长度 + mtime 纳秒。
    fn stamp(&mut self, path: &Path) {
        match fs::metadata(path) {
            Ok(meta) => {
                self.byte(1);
                self.u64(meta.len());
                let nanos = meta
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .map(|duration| duration.as_nanos() as u64)
                    .unwrap_or(0);
                self.u64(nanos);
            }
            Err(_) => self.byte(0),
        }
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "wb-shift-d5-{tag}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn entry_roundtrip_and_fingerprint_mismatch() {
        let dir = temp_dir("roundtrip");
        let payload = serde_json::json!({"groups": [], "storeStatus": "ready"});
        store(&dir, SessionClient::Workbuddy, None, 42, &payload);
        assert_eq!(
            load(&dir, SessionClient::Workbuddy, None, 42),
            Some(payload.clone())
        );
        assert_eq!(load(&dir, SessionClient::Workbuddy, None, 43), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_entry_is_dropped_and_reported_as_miss() {
        let dir = temp_dir("corrupt");
        let path = entry_path(&dir, SessionClient::Workbuddy, None);
        fs::write(&path, b"{not json").expect("write corrupt");
        assert_eq!(load(&dir, SessionClient::Workbuddy, None, 1), None);
        assert!(!path.exists(), "损坏条目应当被删除");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prune_keeps_directory_under_entry_limit() {
        let dir = temp_dir("prune");
        for index in 0..(MAX_ENTRIES + 3) {
            let path = dir.join(format!("x-{index}.json"));
            fs::write(&path, b"{}").expect("write entry");
        }
        prune(&dir);
        let count = fs::read_dir(&dir).expect("read dir").count();
        assert!(count <= MAX_ENTRIES, "条目数 {count} 超过上限");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn clear_removes_all_entries() {
        let dir = temp_dir("clear");
        fs::write(dir.join("a.json"), b"{}").expect("write entry");
        let freed = clear_dir(&dir).expect("clear");
        assert_eq!(freed, 2);
        assert_eq!(fs::read_dir(&dir).expect("read dir").count(), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fnv_is_stable_across_calls() {
        let mut first = Fnv1a::new();
        first.str("workbuddy-shift");
        first.u64(7);
        let mut second = Fnv1a::new();
        second.str("workbuddy-shift");
        second.u64(7);
        assert_eq!(first.finish(), second.finish());
        second.byte(1);
        assert_ne!(first.finish(), second.finish());
    }
}

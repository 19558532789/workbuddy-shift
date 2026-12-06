//! 按文件的日志解析缓存（A13）。
//!
//! 5 分钟节流到期后，未变化的日志不再整份重读 / 重解析。缓存键为
//! `path + 文件长度 + mtime_ns`（格式族与鉴权标记一并入键），值为该文件解析出的
//! [`Hit`] 列表与字节级粗筛结论。
//!
//! 任何不确定情形一律视为未命中并回退整份重读，不沿用旧条目：
//! - metadata 取不到（文件被删 / 权限变化 / 网络盘抖动）；
//! - 文件变短，或 mtime_ns 回退；
//! - 整份读盘失败。
//!
//! 缓存容量有上限（条目数 + 估算字节数双闸），超出按最久未用（LRU）淘汰；
//! 扫描 scope（日志根集合 / 格式族 / 鉴权标记）变化时整体清空。时间窗口由枚举阶段
//! 按文件 mtime 收窗，不在本缓存层判定。

use super::parse::{AuthMarker, Hit, LogFormat};
use crate::modules::locks;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// 缓存条目数上限：窗口内日志文件通常几十个，128 条覆盖多路来源的常态规模。
pub(super) const MAX_CACHE_FILES: usize = 128;

/// 缓存持有解析结果的估算字节上限（64 MiB）。条目估算口径见 [`entry_bytes`]。
pub(super) const MAX_CACHE_BYTES: usize = 64 * 1024 * 1024;

/// 回退开关环境变量：`WB_SHIFT_LIMITS_CACHE=0`（或 `false` / `off` / `no`）时关闭文件
/// 缓存，完全回到整份重读路径；缺省 / 其它取值默认开启。
///
/// 生产路径在取缓存前读一次该变量；单测不走进程级 env，而是直接构造局部
/// [`FileParseCache`] 或传 `None` 注入「关闭」口径，避免并行用例串扰。
pub(super) const CACHE_ENV_VAR: &str = "WB_SHIFT_LIMITS_CACHE";

/// 单条缓存记录。
struct Entry {
    len: u64,
    mtime_ns: i64,
    format: LogFormat,
    auth: AuthMarker,
    /// 字节级粗筛是否命中限额文案（Agent 枚举阶段的首尾嗅探复用此结论）。
    marker_hit: bool,
    hits: Vec<Hit>,
    /// LRU 时钟戳：越大越近被使用。
    last_used: u64,
}

/// 一次整份解析的结果：字节级粗筛结论 + 命中的 [`Hit`]。
///
/// 打包成结构体只为让 [`FileParseCache::store`] 的参数保持在 lint 阈值内；
/// 两个字段语义独立，调用方不需要其它约定。
pub(super) struct ParsedFile {
    /// 字节级粗筛是否命中限额文案。
    pub(super) marker_hit: bool,
    /// 该文件解析出的命中行。
    pub(super) hits: Vec<Hit>,
}

/// 进程内可重建的按文件解析缓存。
///
/// 线程安全由外层静态 [`Mutex`] 提供；这里不做内部加锁。中毒时按
/// [`locks::recover`] 语义取回旧值继续（缓存下一次请求会整体覆盖，正确性不依赖
/// 临界区完整执行）。
pub(crate) struct FileParseCache {
    entries: BTreeMap<PathBuf, Entry>,
    /// 当前缓存对应的扫描 scope：根集合（已排序）+ 格式族 + 鉴权标记。
    scope_roots: Vec<PathBuf>,
    scope_format: Option<LogFormat>,
    scope_auth: Option<AuthMarker>,
    clock: u64,
    total_bytes: usize,
}

impl FileParseCache {
    /// 空缓存。
    pub(super) const fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            scope_roots: Vec::new(),
            scope_format: None,
            scope_auth: None,
            clock: 0,
            total_bytes: 0,
        }
    }

    /// 条目数（测试用）。
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    /// 是否为空（测试用）。
    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 是否已有该路径的条目（测试用）。
    #[cfg(test)]
    pub(super) fn contains_path(&self, path: &Path) -> bool {
        self.entries.contains_key(path)
    }

    /// 校验并对齐扫描 scope：根集合 / 格式族 / 鉴权标记任一变化就整体清空旧条目。
    pub(super) fn reset_scope(&mut self, roots: &[PathBuf], format: LogFormat, auth: AuthMarker) {
        let mut sorted_roots: Vec<PathBuf> = roots.to_vec();
        sorted_roots.sort();
        let same = self.scope_roots == sorted_roots
            && self.scope_format == Some(format)
            && self.scope_auth == Some(auth);
        if !same {
            self.entries.clear();
            self.total_bytes = 0;
            self.scope_roots = sorted_roots;
            self.scope_format = Some(format);
            self.scope_auth = Some(auth);
        }
    }

    /// 查缓存：快照（长度 + mtime_ns）与格式 / 鉴权标记全部一致才命中。
    /// 命中时刷新 LRU 时钟戳，返回粗筛结论与命中行。
    pub(super) fn lookup(
        &mut self,
        path: &Path,
        len: u64,
        mtime_ns: i64,
        format: LogFormat,
        auth: AuthMarker,
    ) -> Option<(bool, &[Hit])> {
        let entry = self.entries.get_mut(path)?;
        let fresh = entry.len == len
            && entry.mtime_ns == mtime_ns
            && entry.format == format
            && entry.auth == auth;
        if !fresh {
            return None;
        }
        self.clock += 1;
        entry.last_used = self.clock;
        Some((entry.marker_hit, &entry.hits[..]))
    }

    /// 仅查粗筛结论（Agent 枚举阶段嗅探复用；不要求格式 / 鉴权标记一致——文案粗筛
    /// 是字节级判断，与格式族无关）。
    pub(super) fn peek_marker(&mut self, path: &Path, len: u64, mtime_ns: i64) -> Option<bool> {
        let entry = self.entries.get_mut(path)?;
        let fresh = entry.len == len && entry.mtime_ns == mtime_ns;
        if !fresh {
            return None;
        }
        self.clock += 1;
        entry.last_used = self.clock;
        Some(entry.marker_hit)
    }

    /// 写入一条解析结果；超限按 LRU 淘汰最久未用条目。
    pub(super) fn store(
        &mut self,
        path: PathBuf,
        len: u64,
        mtime_ns: i64,
        format: LogFormat,
        auth: AuthMarker,
        parsed: ParsedFile,
    ) {
        let ParsedFile { marker_hit, hits } = parsed;
        let bytes = entry_bytes(&path, &hits);
        if let Some(old) = self.entries.remove(&path) {
            self.total_bytes = self
                .total_bytes
                .saturating_sub(entry_bytes(&path, &old.hits));
        }
        self.clock += 1;
        self.entries.insert(
            path.clone(),
            Entry {
                len,
                mtime_ns,
                format,
                auth,
                marker_hit,
                hits,
                last_used: self.clock,
            },
        );
        self.total_bytes += bytes;
        self.evict_if_needed();
    }

    /// 双闸淘汰：条目数超 [`MAX_CACHE_FILES`] 或估算字节超 [`MAX_CACHE_BYTES`] 时，
    /// 反复移除最久未用条目直到回到限额内。
    fn evict_if_needed(&mut self) {
        while self.entries.len() > MAX_CACHE_FILES || self.total_bytes > MAX_CACHE_BYTES {
            let Some((oldest, _)) = self
                .entries
                .iter()
                .min_by(|(_, a), (_, b)| a.last_used.cmp(&b.last_used))
            else {
                return;
            };
            let oldest = oldest.to_path_buf();
            if let Some(entry) = self.entries.remove(&oldest) {
                self.total_bytes = self
                    .total_bytes
                    .saturating_sub(entry_bytes(&oldest, &entry.hits));
            }
        }
    }
}

/// 条目估算字节：路径字节 + 每条命中的结构体大小与字符串缓冲余量。
/// 这是容量护栏的粗估口径，不要求精确；真正的内存上限由条目数闸兜底。
fn entry_bytes(path: &Path, hits: &[Hit]) -> usize {
    path.as_os_str().len() + hits.len() * (std::mem::size_of::<Hit>() + 16)
}

/// 全局文件解析缓存（进程内可重建；见 [`FileParseCache`] 的锁语义说明）。
static FILE_CACHE: Mutex<FileParseCache> = Mutex::new(FileParseCache::new());

/// 按 env 取值判断缓存是否开启（纯函数，便于单测覆盖开关口径）。
pub(super) fn cache_enabled_from(value: Option<&str>) -> bool {
    match value.map(|v| v.trim().to_ascii_lowercase()) {
        Some(v) => !matches!(v.as_str(), "0" | "false" | "off" | "no"),
        None => true,
    }
}

/// 生产路径取缓存句柄：开关关闭或 env 判定为关闭时返回 `None`（调用方走全量读路径）。
pub(crate) fn acquire(
    roots: &[PathBuf],
    format: LogFormat,
    auth: AuthMarker,
) -> Option<MutexGuard<'static, FileParseCache>> {
    if !cache_enabled_from(std::env::var(CACHE_ENV_VAR).ok().as_deref()) {
        return None;
    }
    let mut cache = locks::recover(&FILE_CACHE);
    cache.reset_scope(roots, format, auth);
    Some(cache)
}

/// 清空全局缓存（仅测试构建；并行用例之间隔离 scope）。
#[cfg(test)]
pub(crate) fn clear_global() {
    *locks::recover(&FILE_CACHE) = FileParseCache::new();
}

// ---------------------------------------------------------------------------
// 整份读盘计数（仅测试构建存在；生产构建零开销）
// ---------------------------------------------------------------------------
//
// 沿用 `session_link::content` 的线程局部手法：cargo test 每个用例跑在独立线程里，
// 线程局部计数让前后差值不受并行用例干扰。计数点收敛在 scan.rs 的整份读盘封装里。

#[cfg(test)]
thread_local! {
    static FULL_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// 当前线程累计的整份日志读取次数（仅测试构建存在）。
#[cfg(test)]
pub(crate) fn file_full_read_count() -> usize {
    FULL_READS.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(super) fn note_full_read() {
    FULL_READS.with(|count| count.set(count.get() + 1));
}

#[cfg(not(test))]
pub(super) fn note_full_read() {}

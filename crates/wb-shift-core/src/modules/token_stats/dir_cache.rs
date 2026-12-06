//! 目录枚举缓存：按目录 mtime 缓存子项列表。
//!
//! 单文件解析已有 [`super::cache`] 的 mtime+size 缓存；这一层缓存的是「路径枚举」本身：
//! 旧实现每次统计都从根递归 `std::fs::read_dir` 整棵日志树，目录内容不变时重复走盘。
//!
//! 缓存只存在内存里（进程退出即失效），不落盘、不序列化。键是目录路径，不同产品 /
//! 档位的根路径互不相交，不会串用彼此的子项列表。

use super::*;

/// 目录枚举缓存开关环境变量。
///
/// 显式置为 `0` / `false` / `off`（不区分大小写、可带首尾空白）时关闭缓存，完全回到
/// 每次递归 `read_dir` 的旧行为；缺省与其它取值一律视为开启。
pub(super) const DIR_CACHE_ENV: &str = "WB_SHIFT_TOKEN_STATS_DIR_CACHE";

/// 缓存的目录条目上限：看过几十万个目录的极端场景下内存恒定。达到上限后新目录不再
/// 入缓存，已缓存的照旧命中、也照旧允许覆盖（与 [`super::cache::FileCache`] 同一口径）。
pub(super) const DIR_CACHE_MAX_DIRS: usize = 2_048;

/// 目录 mtime 至少「稳定」这么久才允许入缓存。
///
/// 目录 mtime 是缓存失效的唯一信号，但部分文件系统（FAT、部分网络盘）的时间戳分辨率
/// 只有 2 秒：刚创建文件后目录 mtime 可能仍与上一次相同，若此时写入缓存，下一次扫描
/// 会把新文件漏掉。因此「最近 2 秒内改过的目录」一律不缓存，等它稳定后再走缓存；
/// 稳定目录后续再新增文件，mtime 必然跳到新的时间，缓存自然失效。
pub(super) const DIR_CACHE_STABLE_AGE: Duration = Duration::from_secs(2);

/// `stamp` 是否已稳定到可以信任目录 mtime。时钟回拨 / 未来时间一律视为不稳定。
pub(super) fn stamp_is_stable(stamp: SystemTime, now: SystemTime) -> bool {
    now.duration_since(stamp)
        .map(|age| age >= DIR_CACHE_STABLE_AGE)
        .unwrap_or(false)
}

/// 一个目录项：路径 + 是否目录。
///
/// `is_dir` 优先用目录项自带的文件类型（`entry.file_type()`，不产生额外 stat）；
/// 取不到类型时回退 `path.is_dir()` 再 stat 一次，与旧 `files()` 的判定顺序一致。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DirChild {
    pub(super) path: PathBuf,
    pub(super) is_dir: bool,
}

/// 缓存条目：目录 mtime + 子项列表。
#[derive(Clone, Debug)]
pub(super) struct CachedDir {
    stamp: SystemTime,
    pub(super) children: Vec<DirChild>,
}

/// 进程内「目录路径 → 子项列表」缓存。
///
/// 可重建的进程内缓存：中毒时取回内部值继续（`locks::recover` 的适用条件）——
/// 里面最多留下一份陈旧目录列表，下一次未命中会整体覆盖，不需要把 panic 传播出去。
static DIR_CACHE: OnceLock<Mutex<DirCache>> = OnceLock::new();

#[derive(Default)]
pub(super) struct DirCache {
    pub(super) entries: HashMap<PathBuf, CachedDir>,
}

impl DirCache {
    /// 写入一条缓存；`capacity` 为条目上限。新目录在封顶后不再入缓存。
    pub(super) fn store(
        &mut self,
        path: &Path,
        stamp: SystemTime,
        children: Vec<DirChild>,
        capacity: usize,
    ) {
        let is_known = self.entries.contains_key(path);
        if !is_known && self.entries.len() >= capacity {
            return;
        }
        self.entries
            .insert(path.to_path_buf(), CachedDir { stamp, children });
    }
}

fn dir_cache() -> MutexGuard<'static, DirCache> {
    locks::recover(DIR_CACHE.get_or_init(|| Mutex::new(DirCache::default())))
}

/// 解析开关：显式关闭词才关，缺省开启。纯函数，便于单测直接覆盖取值而不碰环境变量。
pub(super) fn cache_enabled(raw: Option<&str>) -> bool {
    match raw.map(str::trim) {
        Some(value) => !matches!(value.to_ascii_lowercase().as_str(), "0" | "false" | "off"),
        None => true,
    }
}

/// 生产入口读环境变量；单测直接走 [`collect_files`] 注入 `enabled`，避免并发用例争环境变量。
pub(super) fn cache_enabled_from_env() -> bool {
    cache_enabled(std::env::var(DIR_CACHE_ENV).ok().as_deref())
}

// ---------------------------------------------------------------------------
// 测试计数与隔离
// ---------------------------------------------------------------------------

// 单测用的 `read_dir` 次数计数器（按目录路径）。线程局部：cargo test 每个用例跑在
// 独立线程里，计数互不干扰；按路径计数让同一用例内多个目录也能分别断言。
#[cfg(test)]
thread_local! {
    static DIR_READ_COUNTS: std::cell::RefCell<HashMap<PathBuf, usize>> =
        std::cell::RefCell::new(HashMap::new());
}

#[cfg(test)]
fn note_read_dir_for_test(path: &Path) {
    DIR_READ_COUNTS.with(|counts| {
        *counts.borrow_mut().entry(path.to_path_buf()).or_default() += 1;
    });
}

#[cfg(test)]
pub(super) fn read_dir_count(path: &Path) -> usize {
    DIR_READ_COUNTS.with(|counts| counts.borrow().get(path).copied().unwrap_or(0))
}

#[cfg(test)]
pub(super) fn total_read_dir_count() -> usize {
    DIR_READ_COUNTS.with(|counts| counts.borrow().values().sum())
}

#[cfg(test)]
pub(super) fn clear_dir_read_counts() {
    DIR_READ_COUNTS.with(|counts| counts.borrow_mut().clear());
}

// ---------------------------------------------------------------------------
// 枚举
// ---------------------------------------------------------------------------

/// 真实 `read_dir` 一个目录。失败返回空列表，与旧 `files()` 的
/// `let Ok(entries) = std::fs::read_dir(root) else { return; }` 口径一致。
fn read_dir_children(dir: &Path) -> Vec<DirChild> {
    #[cfg(test)]
    note_read_dir_for_test(dir);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| {
            let file_type = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
            let path = entry.path();
            DirChild {
                is_dir: file_type || path.is_dir(),
                path,
            }
        })
        .collect()
}

/// 取目录 mtime；网络盘 / metadata 失败 / 取不到修改时间时返回 `None`。
fn dir_stamp(dir: &Path) -> Option<SystemTime> {
    std::fs::metadata(dir).ok()?.modified().ok()
}

/// 列出一个目录的直接子项：缓存命中且 mtime 未变时复用，否则真实 `read_dir`。
///
/// `stamp` 由调用方取好（测试可注入 `None` 模拟取不到 mtime 的目录）；取不到 mtime
/// 时**不缓存**，每次都走真实枚举，宁可多扫也不漏新文件。
fn list_children_with_now(
    dir: &Path,
    enabled: bool,
    stamp: Option<SystemTime>,
    now: SystemTime,
) -> Vec<DirChild> {
    let Some(stamp) = stamp.filter(|_| enabled) else {
        return read_dir_children(dir);
    };
    if let Some(cached) = dir_cache().entries.get(dir) {
        if cached.stamp == stamp {
            return cached.children.clone();
        }
    }
    let children = read_dir_children(dir);
    // 读取期间目录被改动：前后 mtime 不一致就不入缓存，避免把半份列表固化成「最新」。
    // 刚改过的目录（mtime 还在稳定窗口内）也不缓存：时间戳分辨率可能让新旧 mtime 相等。
    if dir_stamp(dir) == Some(stamp) && stamp_is_stable(stamp, now) {
        dir_cache().store(dir, stamp, children.clone(), DIR_CACHE_MAX_DIRS);
    }
    children
}

/// 测试直达入口：注入 mtime 与开关，覆盖「取不到 mtime 不缓存」分支。
#[cfg(test)]
pub(super) fn list_children_for_test(
    dir: &Path,
    enabled: bool,
    stamp: Option<SystemTime>,
    now: SystemTime,
) -> Vec<DirChild> {
    list_children_with_now(dir, enabled, stamp, now)
}

/// 递归收集根下所有 `.jsonl` 文件路径（`subagents/` 子目录不递归）。
///
/// `enabled = false` 时完全走真实 `read_dir`，与缓存引入前的行为逐字一致。
pub(super) fn collect_files(root: &Path, output: &mut Vec<PathBuf>, enabled: bool) {
    collect_files_with_now(root, output, enabled, SystemTime::now());
}

/// 测试入口：注入统一的 `now`，让「目录已稳定」与「目录刚改过」两条分支都可确定复现。
#[cfg(test)]
pub(super) fn collect_files_at(
    root: &Path,
    output: &mut Vec<PathBuf>,
    enabled: bool,
    now: SystemTime,
) {
    collect_files_with_now(root, output, enabled, now);
}

fn collect_files_with_now(root: &Path, output: &mut Vec<PathBuf>, enabled: bool, now: SystemTime) {
    let children = list_children_with_now(root, enabled, dir_stamp(root), now);
    for child in children {
        if child.is_dir {
            // Subagent logs duplicate parent-session context and are not part
            // of either product's primary usage accounting.
            if child.path.file_name().and_then(|name| name.to_str()) != Some("subagents") {
                collect_files_with_now(&child.path, output, enabled, now);
            }
        } else if child
            .path
            .extension()
            .and_then(|extension| extension.to_str())
            == Some("jsonl")
        {
            output.push(child.path);
        }
    }
}

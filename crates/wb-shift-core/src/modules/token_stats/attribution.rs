//! 一次统计内的共享上下文（R6-07）：归属索引 + 存活键 + 跨来源共用的指纹集合。
//!
//! 从 `token_stats/mod.rs` 抽出来单独成文件：它是「一次扫描内可变的共享状态」这一层
//! 的唯一所有者，而 `mod.rs` 负责编排来源顺序与响应装配。两者改动理由不同（前者随
//! 归属规则演进，后者随来源增减演进），放同一文件会让任一改动都碰到对方的 diff。

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use crate::modules::usage_origin::{IdeClientSource, OriginIndex};

/// WorkBuddy JSONL 记录的指纹：`(时间戳, 输入, 输出, 读, 写, 模型)`。
///
/// 副本逐字重放父历史（时间戳与 usage 都不变），所以它可以直接当并集去重的键；
/// 模型名是 interned 的 `Arc<str>`，建键不额外分配。
pub(super) type WbFingerprint = (i64, u64, u64, u64, u64, Arc<str>);

/// 一次统计内的共享状态：归属索引 + 存活键 + 两份**跨来源共用**的指纹集合。
///
/// 共享是 R6-07 的核心：同一段历史散落在 CN/AI 两个档位（或 IDE 三个客户端）时，
/// 只有共用指纹集合才能「只计一次、归首次命中的账号」。
///
/// 扫描侧（`jsonl::scan_roots` / `ide::ide_source_from_paths`）按字段拆开借用：
/// `origin` 只读、`alive_keys` 与选中的那份 `*_seen` 取 `&mut`，因此 `origin` 的
/// 方法都是**只读查询**，写入存活键和指纹由调用方直接操作字段。
pub(super) struct Attribution {
    /// 归属索引（每轮只 load 一次，逐条记录按 ts 落段）。
    pub(super) origin: OriginIndex,
    /// 本轮在磁盘上真的见到的会话键（GC 用；空集合表示什么都没读到 → 跳过 GC）。
    pub(super) alive_keys: HashSet<String>,
    /// 本轮**来源根真的存在**的命名空间（GC 用；只有它们能按存活键回收）。
    ///
    /// `alive_keys` 只能说明「读到了哪些会话」，说明不了「没读到的是不是已经没了」：
    /// 某个客户端的来源根整体缺失时（没装该客户端、只有 IDE 没有 CLI、数据目录被临时
    /// 移走），它一个存活键都登记不上。因此还需要这份「根在不在」的名单。
    pub(super) scanned: HashSet<&'static str>,
    /// WorkBuddy 国内版 + 国际版共用。
    pub(super) workbuddy_seen: HashSet<WbFingerprint>,
    /// VS Code / JetBrains / CodeBuddy IDE 三个来源共用。
    pub(super) ide_seen: HashSet<String>,
}

impl Attribution {
    /// 用给定索引开一轮统计。
    pub(super) fn new(origin: OriginIndex) -> Self {
        Self {
            origin,
            alive_keys: HashSet::new(),
            scanned: HashSet::new(),
            workbuddy_seen: HashSet::new(),
            ide_seen: HashSet::new(),
        }
    }

    /// 空上下文（CLI 来源与单测用：没有归属、指纹集合独立）。
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn empty() -> Self {
        Self::new(OriginIndex::empty())
    }

    /// 登记「这一轮该命名空间的**来源根本身存在**」：只有登记过的命名空间才允许回收。
    ///
    /// 与存活键是两个不同的信号：存活键说「读到了这条会话」，本方法说「这个客户端的目录
    /// 在，没读到就是真的没了」。缺了后者，来源根缺失的命名空间会被整块回收——刚写进去的
    /// 复制 / 迁移边界在下一次统计里就没了，归属整体翻回「文件自身 uid」（R10-02b 实测：
    /// 本机没有 `~/.codebuddy`，`cb:library` 的复制/迁移边界每轮统计都被清掉）。
    pub(super) fn note_scanned(&mut self, namespace: &'static str) {
        self.scanned.insert(namespace);
    }

    /// 统计结束：GC 死条目并落盘。
    ///
    /// `alive_keys` 为空时**不 GC**：那说明这一轮一个会话都没读到（DB 被锁、目录被删、
    /// 沙箱为空…），据此删条目会把用户的归属一次性清空。
    ///
    /// 非空时也**不是**全体回收：只有 [`Self::note_scanned`] 登记过（来源根存在）的命名
    /// 空间才按存活键回收，其余整块保留（见 [`OriginIndex::gc_scoped`]）。
    pub(super) fn finish(&mut self, store_root: &Path) {
        if self.alive_keys.is_empty() {
            return;
        }
        let removed = self.origin.gc_scoped(&self.alive_keys, &self.scanned);
        if removed == 0 {
            return;
        }
        if let Err(error) = self.origin.save_at(store_root) {
            eprintln!("[usage-origin] 归属索引清理结果保存失败：{error}");
        }
    }

    /// IDE 来源的命名空间：未知客户端返回 `None`（不做覆盖，回退文件 uid）。
    pub(super) fn ide_namespace(client: &str) -> Option<&'static str> {
        IdeClientSource::from_client_dir(client).map(|source| source.namespace())
    }
}

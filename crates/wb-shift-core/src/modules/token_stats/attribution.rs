//! 一次统计内的共享上下文（R6-07）：归属索引 + 存活键 + 跨来源共用的指纹集合。
//!
//! 从 `token_stats/mod.rs` 抽出来单独成文件：它是「一次扫描内可变的共享状态」这一层
//! 的唯一所有者，而 `mod.rs` 负责编排来源顺序与响应装配。两者改动理由不同（前者随
//! 归属规则演进，后者随来源增减演进），放同一文件会让任一改动都碰到对方的 diff。

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use crate::modules::usage_origin::{key_of, IdeClientSource, OriginIndex};

/// WorkBuddy JSONL 记录的指纹：`(时间戳, 输入, 输出, 读, 写, 模型)`。
///
/// 副本逐字重放父历史（时间戳与 usage 都不变），所以它可以直接当并集去重的键；
/// 模型名是 interned 的 `Arc<str>`，建键不额外分配。
pub(super) type WbFingerprint = (i64, u64, u64, u64, u64, Arc<str>);

/// 一次统计内的共享状态：归属索引 + 存活键 + 两份**跨来源共用**的指纹集合。
///
/// 共享是 R6-07 的核心：同一段历史散落在 CN/AI 两个档位（或 IDE 三个客户端）时，
/// 只有共用指纹集合才能「只计一次、归首次命中的账号」。
pub(super) struct Attribution {
    /// 归属索引（每轮只 load 一次，逐条记录按 ts 落段）。
    pub(super) origin: OriginIndex,
    /// 本轮在磁盘上真的见到的会话键（GC 用；空集合表示什么都没读到 → 跳过 GC）。
    pub(super) alive_keys: HashSet<String>,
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
            workbuddy_seen: HashSet::new(),
            ide_seen: HashSet::new(),
        }
    }

    /// 空上下文（CLI 来源与单测用：没有归属、指纹集合独立）。
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn empty() -> Self {
        Self::new(OriginIndex::empty())
    }

    /// 记一个「这一轮确实存在」的会话键（GC 依据）。
    pub(super) fn note_alive(&mut self, namespace: &str, session_id: &str) {
        if !session_id.is_empty() {
            self.alive_keys.insert(key_of(namespace, session_id));
        }
    }

    /// 统计结束：GC 死条目并落盘。
    ///
    /// `alive_keys` 为空时**不 GC**：那说明这一轮一个会话都没读到（DB 被锁、目录被删、
    /// 沙箱为空…），据此删条目会把用户的归属一次性清空。
    pub(super) fn finish(&mut self, store_root: &Path) {
        if self.alive_keys.is_empty() {
            return;
        }
        let removed = self.origin.gc(&self.alive_keys);
        if removed == 0 {
            return;
        }
        if let Err(error) = self.origin.save_at(store_root) {
            eprintln!("[usage-origin] 归属索引清理结果保存失败：{error}");
        }
    }

    /// 记录级归属：命中段就用段里的 uid，否则回退文件自身 uid。
    pub(super) fn uid_for(
        &self,
        namespace: &str,
        session_id: &str,
        ts: Option<i64>,
        file_uid: &str,
    ) -> String {
        self.origin
            .attribute(namespace, session_id, ts)
            .unwrap_or_else(|| file_uid.to_string())
    }

    /// IDE 来源的命名空间：未知客户端返回 `None`（不做覆盖，回退文件 uid）。
    pub(super) fn ide_namespace(client: &str) -> Option<&'static str> {
        IdeClientSource::from_client_dir(client).map(|source| source.namespace())
    }
}

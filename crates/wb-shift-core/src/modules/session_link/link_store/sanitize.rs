//! 关联主表的分级自愈与只读审计。
//!
//! 与 `store.rs` 的分工：`store.rs` 负责模型与主表读写，本文件只放「数据健康」相关的
//! 纯函数——摘除失效配对基线（[`sanitize_store`]）与诊断用的只读统计（[`audit_links`]）。
//! 拆开是因为两件事都会随不变量口径演进，集中在一处便于对照 `validate_store` 的三类校验。

use super::store::{member_variant, LinkStore, MemberState};
use serde::Serialize;

/// 只摘除「配对引用了本组不存在成员」的条目，其余一概不动；返回摘除条数。
///
/// 这是 R12 **唯一**放宽的不变量（FINDINGS §1.4）：跨组重复成员、同账号多条有效成员、
/// 重复组 id、重复配对全部保持原样。摘除的代价只是这一对的比较进度，不涉及任何会话内容；
/// 该对下次同步会退化为「需要重新检查一次」。
pub fn sanitize_store(store: &mut LinkStore) -> usize {
    let mut removed = 0_usize;
    for group in store.groups.iter_mut() {
        let member_ids: std::collections::HashSet<String> = group
            .members
            .iter()
            .map(|member| member.member_id.clone())
            .collect();
        let before = group.pair_bases.len();
        group
            .pair_bases
            .retain(|pair| pair.member_ids.iter().all(|id| member_ids.contains(id)));
        removed += before - group.pair_bases.len();
    }
    removed
}

/// 关联存储只读审计：供诊断包展示各类损坏的规模与所属组，不修改任何数据。
///
/// 与 [`validate_store`] 的口径差异：校验「发现第一处即失败」，审计要给出**每类问题的
/// 计数与涉及组**。三类问题与校验一一对应，不引入新的判定口径。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkAudit {
    /// `pair_bases` 中引用了本组不存在成员的条目数。
    pub dangling_pairs: usize,
    /// 同一 (variant, uid, sessionId) 出现在多个组的成员记录数。
    pub cross_group_duplicate_members: usize,
    /// 同一组内同一账号第 2 条及以后的有效成员记录数。
    pub multi_active_per_uid: usize,
    /// 上述三类问题涉及的组 id（去重，超长截断）。
    pub dangling_group_ids: Vec<String>,
    pub cross_group_duplicate_group_ids: Vec<String>,
    pub multi_active_group_ids: Vec<String>,
}

/// 组 id 截断到 8 个字符：诊断包里够定位，又不让一行变得过长。
fn short_group_id(id: &str) -> String {
    if id.chars().count() <= 8 {
        return id.to_string();
    }
    let mut short: String = id.chars().take(8).collect();
    short.push('…');
    short
}

fn push_group_id(ids: &mut Vec<String>, id: &str) {
    let short = short_group_id(id);
    if !ids.iter().any(|existing| existing == &short) {
        ids.push(short);
    }
}

/// 只读审计：统计三类可报告的不一致（不修改存储、不写盘）。
pub fn audit_links(store: &LinkStore) -> LinkAudit {
    use std::collections::{HashMap, HashSet};

    let mut audit = LinkAudit::default();
    // 身份 → 出现过的组 id（用于跨组重复成员）。
    let mut identity_groups: HashMap<(String, String, String), HashSet<&str>> = HashMap::new();
    for group in &store.groups {
        let member_ids: HashSet<&str> = group
            .members
            .iter()
            .map(|member| member.member_id.as_str())
            .collect();
        let dangling = group
            .pair_bases
            .iter()
            .filter(|pair| {
                pair.member_ids
                    .iter()
                    .any(|id| !member_ids.contains(id.as_str()))
            })
            .count();
        if dangling > 0 {
            audit.dangling_pairs += dangling;
            push_group_id(&mut audit.dangling_group_ids, &group.id);
        }

        let mut active_by_uid: HashMap<&str, usize> = HashMap::new();
        for member in &group.members {
            let identity = (
                member_variant(group, member).as_str().to_string(),
                member.uid.clone(),
                member.session_id.clone(),
            );
            identity_groups
                .entry(identity)
                .or_default()
                .insert(&group.id);
            if member.state == MemberState::Active {
                *active_by_uid.entry(member.uid.as_str()).or_default() += 1;
            }
        }
        let excess: usize = active_by_uid
            .values()
            .filter(|count| **count > 1)
            .map(|count| count - 1)
            .sum();
        if excess > 0 {
            audit.multi_active_per_uid += excess;
            push_group_id(&mut audit.multi_active_group_ids, &group.id);
        }
    }
    for groups in identity_groups.values() {
        if groups.len() > 1 {
            audit.cross_group_duplicate_members += groups.len();
            for group_id in groups {
                push_group_id(&mut audit.cross_group_duplicate_group_ids, group_id);
            }
        }
    }
    audit
}

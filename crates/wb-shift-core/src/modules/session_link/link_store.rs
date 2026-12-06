//! 关联组与配对基线的实现；经 `session_link` 重新导出为 crate 公开 API。

mod baseline;
mod sanitize;
mod store;

pub use baseline::{
    baseline_memo, inheritable_baseline, load_baseline, load_pair_baseline,
    load_pair_baseline_cached, safe_baseline_ref, save_baseline, BaselineRecord, BaselineState,
    BASELINE_VERSION,
};
// 单测直接构造备忘（`baseline_memo` 的返回类型不需要被生产代码命名）；只在测试构建重导出，
// 避免非测试构建出现「导出了但没人用」的 unused_imports。
#[cfg(test)]
pub use baseline::BaselineMemo;
pub use sanitize::{audit_links, sanitize_store, LinkAudit};
pub use store::{
    active_member_for, add_active_member, find_group_for_identity, find_member, find_pair_base,
    load_store, load_store_with_repairs, member_variant, pair_key, representative_member,
    set_member_state, set_pair_base, validate_store, with_link_store_write, LinkGroup, LinkMember,
    LinkStore, MemberState, PairBase, StoreState, LINK_STORE_VERSION,
};

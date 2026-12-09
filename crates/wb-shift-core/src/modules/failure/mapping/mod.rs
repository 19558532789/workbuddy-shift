//! 分模块映射表：按模块组织既有 `Err(String)` 的关键词匹配。
//!
//! 每个子模块暴露 `entries()`：一条 [`super::Entry`] 就是一组关键词 + 错误码 + 严重度 +
//! 提示入口。新增条目只加表项，不在分类函数里写分支。

pub(super) mod copy;
pub(super) mod process;
pub(super) mod refresh;
pub(super) mod session;
pub(super) mod switch;
pub(super) mod sync;

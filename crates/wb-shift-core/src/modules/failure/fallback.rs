//! 兜底映射：未登记的字符串不丢原文，统一落 `SHIFT-UNKNOWN`。

use super::FailureInfo;

const FALLBACK_CODE: &str = "SHIFT-UNKNOWN";

/// 兜底失败：`message` 保留原始报错；`hint` 指向「复制诊断信息」入口；
/// `detail` 说明未登记分类的原因。
pub(super) fn unknown_failure(raw: &str) -> FailureInfo {
    FailureInfo::new(
        FALLBACK_CODE,
        super::FailureSeverity::Background,
        raw.to_string(),
        Some("复制诊断信息：设置 → 诊断与日志"),
        Some("未登记的错误分类，原始报错已保留在 message 中"),
    )
}

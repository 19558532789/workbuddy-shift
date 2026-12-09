//! 会话复制相关失败映射。

use super::super::{Entry, FailureSeverity};

pub(crate) fn entries() -> &'static [Entry] {
    &[Entry {
        code: "SHIFT-SESSION-COPY-NOT-READ",
        severity: FailureSeverity::Blocking,
        needles: &["源正文未读取", "大文件应走流式路径", "复制后的内容无法校验"],
        hint: Some(
            "重试复制；若反复出现，请减少勾选会话或改用同步；设置 → 诊断与日志 可复制诊断信息",
        ),
    }]
}

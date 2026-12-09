//! 会话写入 / 会话锁相关失败映射。

use super::super::{Entry, FailureSeverity};

pub(crate) fn entries() -> &'static [Entry] {
    &[
        Entry {
            code: "SHIFT-SESSION-LOCK-CONFLICT",
            severity: FailureSeverity::Blocking,
            needles: &["无法独占会话操作"],
            hint: Some("关闭其它正在操作会话的客户端/进程后重试；会话列表可查看进行中的操作"),
        },
        Entry {
            code: "SHIFT-SESSION-PENDING-WRITE-BLOCKING",
            severity: FailureSeverity::Blocking,
            needles: &[
                "未完成的会话写入",
                "无法恢复未完成",
                "无法安全恢复",
                "已暂停切换",
            ],
            hint: Some("处理未完成的写入：设置 → 未完成的写入；处理完成后再切号"),
        },
    ]
}

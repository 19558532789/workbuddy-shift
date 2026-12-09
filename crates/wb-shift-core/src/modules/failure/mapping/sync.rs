//! 会话同步相关失败映射。

use super::super::{Entry, FailureSeverity};

pub(crate) fn entries() -> &'static [Entry] {
    &[
        Entry {
            code: "SHIFT-SYNC-LARGE-UNCONFIRMED",
            severity: FailureSeverity::Blocking,
            needles: &["WB_SHIFT_SYNC_LARGE_CONFIRM", "超过 1 GB"],
            hint: Some("在确认弹窗中确认继续；减少勾选会话后再试"),
        },
        Entry {
            code: "SHIFT-SYNC-PARTIAL-SKIPPED",
            severity: FailureSeverity::Skipped,
            needles: &[
                "部分会话没有同步",
                "同步后的内容无法校验",
                "已停止同步（目标正文未改动）",
            ],
            hint: Some("会话列表查看未同步会话；可在会话组详情手动选择来源后重试"),
        },
        Entry {
            code: "SHIFT-SYNC-DISCARD-UNSUPPORTED",
            severity: FailureSeverity::Skipped,
            needles: &["只支持结束未完成的同步"],
            hint: Some("复制的中断记录请按弹窗提示恢复，不要手动结束同步"),
        },
    ]
}

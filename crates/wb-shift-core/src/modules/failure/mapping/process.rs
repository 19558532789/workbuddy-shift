//! 进程探测 / 客户端关闭相关失败映射。

use super::super::{Entry, FailureSeverity};

pub(crate) fn entries() -> &'static [Entry] {
    &[Entry {
        code: "SHIFT-CLI-PROCESS-UNKNOWN",
        severity: FailureSeverity::Blocking,
        needles: &[
            "无法确认 CodeBuddy CLI 进程",
            "PROCESS-UNKNOWN",
            "读不到命令行",
        ],
        hint: Some("在终端里手动退出 CodeBuddy CLI 后重试；设置 → 诊断与日志 可复制诊断信息"),
    }]
}

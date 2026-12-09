//! 账号切换相关失败映射。

use super::super::{Entry, FailureSeverity};

pub(crate) fn entries() -> &'static [Entry] {
    &[
        Entry {
            code: "SHIFT-SWITCH-PROFILE-RESIDUE",
            severity: FailureSeverity::Blocking,
            needles: &[
                "PROFILE-RESIDUE",
                "profile 会话数",
                "切换前仍有其它账号会话",
            ],
            hint: Some("清理目标账号残留会话后再切换；可在会话列表核对归属"),
        },
        Entry {
            code: "SHIFT-SWITCH-RESTART-REQUIRED",
            severity: FailureSeverity::Blocking,
            needles: &[
                "已取消切换",
                "请从开始菜单重新启动",
                "请从开始菜单或桌面快捷方式重新启动",
            ],
            hint: Some("从开始菜单重新启动 WorkBuddy Shift；日志可在 设置 → 诊断与日志 查看"),
        },
    ]
}

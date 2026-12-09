//! ISS-05 映射层单测：7 条既有反例映射、兜底保留原文、稳定码与阻断判定。

use super::{classify, classify as classify_once, is_blocking};

struct Case {
    raw: &'static str,
    code: &'static str,
    blocking: bool,
    hint_entry: &'static str,
}

/// 清单 7 条既有反例（文案取自既有 `Err(String)` 的真实形态）。
fn cases() -> &'static [Case] {
    &[
        Case {
            raw: "无法恢复未完成的会话写入（内容为空），已暂停切换；已按原账号重新拉起 WorkBuddy。",
            code: "SHIFT-SESSION-PENDING-WRITE-BLOCKING",
            blocking: true,
            hint_entry: "未完成的写入",
        },
        Case {
            raw: "会话内容超过 1 GB，需要二次确认后才能同步：确认后设置环境变量 WB_SHIFT_SYNC_LARGE_CONFIRM=1 再试（生产默认不自动确认）",
            code: "SHIFT-SYNC-LARGE-UNCONFIRMED",
            blocking: true,
            hint_entry: "确认弹窗",
        },
        Case {
            raw: "无法独占会话操作（锁被占用），已暂停切换；已按原账号重新拉起 WorkBuddy。",
            code: "SHIFT-SESSION-LOCK-CONFLICT",
            blocking: true,
            hint_entry: "会话列表",
        },
        Case {
            raw: "已取消切换：无法确认 WorkBuddy Shift 是否运行在 WorkBuddy 的进程树内（权限不足）。请重试；若反复出现，请从开始菜单重新启动 WorkBuddy Shift 后再切号。",
            code: "SHIFT-SWITCH-RESTART-REQUIRED",
            blocking: true,
            hint_entry: "诊断与日志",
        },
        Case {
            raw: "复制后的内容无法校验（内容为空），未复制",
            code: "SHIFT-SESSION-COPY-NOT-READ",
            blocking: true,
            hint_entry: "诊断与日志",
        },
        Case {
            raw: "部分会话没有同步（失败或已跳过）",
            code: "SHIFT-SYNC-PARTIAL-SKIPPED",
            blocking: false,
            hint_entry: "会话组详情",
        },
        Case {
            raw: "只支持结束未完成的同步；复制的中断记录请按提示恢复，不要手动结束",
            code: "SHIFT-SYNC-DISCARD-UNSUPPORTED",
            blocking: false,
            hint_entry: "弹窗",
        },
    ]
}

#[test]
fn mapped_cases_have_stable_code_and_hint() {
    for case in cases() {
        let info = classify(case.raw);
        assert!(!info.code().is_empty(), "code 不得为空：{}", case.raw);
        assert_eq!(info.code(), case.code, "错误码必须稳定：{}", case.raw);
        let hint = info.hint().expect("登记条目必须有可执行入口提示");
        assert!(
            hint.contains(case.hint_entry),
            "hint 必须含入口路径：{hint}"
        );
        assert_eq!(info.is_blocking(), case.blocking);
        assert_eq!(is_blocking(info.code()), case.blocking);
    }
}

#[test]
fn classify_is_stable_across_repeat_calls() {
    for case in cases() {
        let first = classify_once(case.raw);
        for _ in 0..3 {
            let again = classify(case.raw);
            assert_eq!(first.code(), again.code());
            assert_eq!(first.hint(), again.hint());
        }
    }
}

#[test]
fn fallback_keeps_original_message_and_points_to_diagnostic_entry() {
    let unknown = "一段未登记的内部报错（内部代号 X-9）";
    let info = classify(unknown);

    assert_eq!(info.code(), "SHIFT-UNKNOWN");
    assert_eq!(info.message(), unknown);
    let hint = info.hint().expect("兜底必须给出复制诊断入口");
    assert!(hint.contains("诊断与日志"));
    assert!(info.detail().is_some(), "兜底 detail 必须说明未登记原因");
    assert!(!is_blocking(info.code()));
}

#[test]
fn empty_message_falls_back_without_panic() {
    let info = classify("   ");
    assert_eq!(info.code(), "SHIFT-UNKNOWN");
    assert!(!info.message().is_empty());
}

#[test]
fn unknown_code_is_not_blocking() {
    assert!(!is_blocking("SHIFT-NOT-A-REAL-CODE"));
}

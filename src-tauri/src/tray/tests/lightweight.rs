//! R7-09：轻量模式状态机（事实来源四象限、失败文案、一次性提示标记）。

use serde_json::json;

/// 四象限：勾选只跟事实走，缓存与事实不一致时必须被发现（随后回写缓存）。
#[test]
fn lightweight_state_follows_window_fact_in_all_four_quadrants() {
    use super::super::lightweight_state;

    // 窗口在、缓存 false：都已释放为假，缓存一致。
    assert_eq!(
        lightweight_state(true, false),
        super::super::LightweightState {
            active: false,
            cache_stale: false
        }
    );
    // 窗口在、缓存 true：缓存谎报「已释放」，必须标记陈旧。
    assert_eq!(
        lightweight_state(true, true),
        super::super::LightweightState {
            active: false,
            cache_stale: true
        },
        "窗口还在就不能显示 ✓"
    );
    // 窗口不在、缓存 false：真实已释放但缓存没跟上。
    assert_eq!(
        lightweight_state(false, false),
        super::super::LightweightState {
            active: true,
            cache_stale: true
        }
    );
    // 窗口不在、缓存 true：一致。
    assert_eq!(
        lightweight_state(false, true),
        super::super::LightweightState {
            active: true,
            cache_stale: false
        }
    );
}

/// 菜单勾选口径：事实表 ∨ 权威缓存（四象限）。
///
/// R7-09 实机缺陷的回归点：`destroy()` 之后的一轮派发里事实表仍说「窗口还在」，
/// 此时必须靠权威缓存把勾选撑住；反过来「表里没有窗口」永远必须显示勾选。
#[test]
fn menu_lightweight_active_covers_all_four_quadrants() {
    use super::super::menu_lightweight_active;

    // 窗口还在、没人说已释放：不显示勾选。
    assert!(!menu_lightweight_active(false, false));
    // 刚销毁完、表还没追平（R7-09 缺陷场景）：必须显示勾选。
    assert!(
        menu_lightweight_active(false, true),
        "权威缓存说已释放，勾选不能被延迟一轮的事实表盖掉"
    );
    // 表已追平、缓存没跟上：照样显示勾选。
    assert!(menu_lightweight_active(true, false));
    // 两处一致。
    assert!(menu_lightweight_active(true, true));
}

/// 失败分支的用户文案必须带固定前缀（通知与 error.log 用同一份措辞）。
///
/// 这里只断言**纯函数**：宿主侧 `AppHandle` 无法在单测里构造（tauri 的 `test`
/// feature 未启用），所以不断言「通知被调用」这种无法落地的事实。
#[test]
fn lightweight_failure_message_keeps_prefix_and_detail() {
    use super::super::lightweight_failure_message;

    assert_eq!(
        lightweight_failure_message("窗口正在被销毁"),
        "轻量模式切换失败：窗口正在被销毁"
    );
    assert_eq!(
        super::super::REBUILD_FAILED_BODY,
        "主界面重建失败，请退出应用后重开"
    );
}

/// 一次性提示标记：损坏 → 空对象；打标记保留既有键（两个提示互不覆盖）。
#[test]
fn hint_marker_merges_without_dropping_existing_keys() {
    use super::super::{read_hints, with_hint_marked};

    assert_eq!(read_hints(None), json!({}));
    assert_eq!(read_hints(Some("not json")), json!({}));
    assert_eq!(read_hints(Some("[]")), json!({}), "非对象一律按空处理");

    let existing = json!({ "otherHint": true });
    let merged = with_hint_marked(&existing, "lightweightHintShown");
    assert_eq!(
        merged,
        json!({ "otherHint": true, "lightweightHintShown": true })
    );
    // 重复打同一个键是幂等的。
    assert_eq!(with_hint_marked(&merged, "lightweightHintShown"), merged);
    // 输入不是对象时也要能落盘成对象。
    assert_eq!(
        with_hint_marked(&json!("oops"), "lightweightHintShown"),
        json!({ "lightweightHintShown": true })
    );
}

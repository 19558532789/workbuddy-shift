// ---------------------------------------------------------------------------
// WorkBuddy 会话通道的正文 id 改写：逐行精确等值替换（不是整串 `.replace()`）
//
// 复制（`copy/body.rs`）与同步（`sync/plan.rs`）都改走共享实现
// `crate::modules::rewrite::rewrite_ids_in_text`（IDE 通道用同一份函数）。下面四组用例
// 守住「用户内容逐字保留」这条边界，任何一处回退成整串替换都必须让它们变红：
//
// 1. 用户消息里「包含但不等于」来源 id 的字符串 → 复制 / 同步后逐字保留；
// 2. `sessionId` 字段的值恰好等于来源 id → 改成目标 id；
// 3. 完全不含该 id 的行 → 改写前后**字节**完全一致（不是语义相等）；
// 4. 半截 JSON 行 → 原样保留，其余行照常改写。
// ---------------------------------------------------------------------------

/// 来源正文里「包含但不等于」来源 id 的用户内容：贴过的日志片段。
const MENTION_TEXT: &str = "见会话 sess-1-backup";
/// 同上，但形态是 id 后面直接跟字符（`sess-1x`）：只做整串替换时同样会被改坏。
const MENTION_TEXT_WITH_SUFFIX: &str = "sess-1x 这两个字是用户自己敲的";

/// 逐行取 `sessionId` 字段的字符串值（缺字段的行返回 `None`）。
fn session_ids_of(text: &str) -> Vec<Option<String>> {
    text.split('\n')
        .filter(|line| !line.is_empty())
        .map(|line| {
            serde_json::from_str::<serde_json::Value>(line)
                .ok()
                .and_then(|value| {
                    value
                        .get("sessionId")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_string)
                })
        })
        .collect()
}

/// 用例 1 + 2（复制路径）：用户内容里的 id 字面量逐字保留，`sessionId` 字段照常改写。
///
/// 旧实现用 `snapshot.text.replace(cid, new_cid)` 整串替换，会把两处用户内容一起改成
/// `<new_id>-backup` / `<new_id>x`；而 `session_link` 的摘要把会话 id 归一成占位符，
/// 写后自检抓不到这类破坏，只能在写入层拒绝整串替换。
#[test]
fn copy_keeps_user_text_that_merely_contains_source_id() {
    let env = ready_env("id-rewrite-copy-mention");
    let source_text = format!(
        "{}\n{}\n{}\n",
        json!({"type": "user", "sessionId": "sess-1", "text": MENTION_TEXT}),
        json!({"type": "user", "sessionId": "sess-1", "text": MENTION_TEXT_WITH_SUFFIX}),
        json!({"type": "assistant", "sessionId": "sess-1", "text": "收到"})
    );
    env.add_body("sess-1", &source_text);

    let report = copy(&env, "uid-b", &["sess-1"]);
    let new_id = env.first_copy_id(&report);
    let target_text = std::fs::read_to_string(env.body_path(&new_id)).unwrap();

    // 用例 1：用户内容逐字保留（连「包含但不等于」的两个形态都保留）。
    assert!(
        target_text.contains(MENTION_TEXT),
        "用户内容里「包含但不等于」来源 id 的字符串被改写了：{target_text}"
    );
    assert!(
        target_text.contains(MENTION_TEXT_WITH_SUFFIX),
        "用户内容里紧邻 id 的字符被改写了：{target_text}"
    );
    assert!(
        !target_text.contains(&format!("{new_id}-backup")),
        "整串替换的痕迹（把用户内容改成了新 id）：{target_text}"
    );

    // 用例 2：值恰好等于来源 id 的 `sessionId` 字段被改成目标 id（逐行都在）。
    let ids = session_ids_of(&target_text);
    assert_eq!(ids.len(), 3, "记录数不变：{target_text}");
    for id in &ids {
        assert_eq!(
            id.as_deref(),
            Some(new_id.as_str()),
            "sessionId 字段必须改写成目标 id：{target_text}"
        );
    }

    // 源会话保持原样（改写只作用于副本）。
    assert_eq!(
        std::fs::read_to_string(env.body_path("sess-1")).unwrap(),
        source_text
    );
}

/// 用例 3（复制路径）：完全不含该 id 的行，改写前后**字节**完全一致。
///
/// 断言用 `as_bytes()` 而不是 `assert_eq!` 语义比较：未命中的行不得被重新序列化
/// （键序、空格、转义、数字写法都必须保持原字节，否则 diff 里会出现无关变化）。
#[test]
fn copy_leaves_lines_without_the_id_byte_identical() {
    let env = ready_env("id-rewrite-copy-bytes");
    // 中间一行既不含会话 id，也刻意带上多余空格：重新序列化一定会把它抹平。
    let untouched = "{\"type\": \"system\",   \"hint\": \"这一行没有任何会话 id\"}";
    let source_text = format!(
        "{}\n{}\n{}\n",
        json!({"type": "user", "sessionId": "sess-1", "text": "你好"}),
        untouched,
        json!({"type": "assistant", "sessionId": "sess-1", "text": "hi"})
    );
    env.add_body("sess-1", &source_text);

    let report = copy(&env, "uid-b", &["sess-1"]);
    let new_id = env.first_copy_id(&report);
    let target_text = std::fs::read_to_string(env.body_path(&new_id)).unwrap();

    let source_lines: Vec<&str> = source_text.split('\n').collect();
    let target_lines: Vec<&str> = target_text.split('\n').collect();
    assert_eq!(
        source_lines.len(),
        target_lines.len(),
        "行结构（含末尾换行）必须原样保留：{target_text}"
    );
    assert_eq!(
        target_lines[1].as_bytes(),
        source_lines[1].as_bytes(),
        "不含 id 的行必须逐字节一致：{target_text}"
    );
}

/// 用例 1 + 2（同步路径，快进）：用户内容里的 id 字面量逐字保留，`sessionId` 照常改写。
///
/// 同步走的是 `sync/plan.rs` 的另一处改写。复制先发生（两侧都不含 id 字面量，副本基线干净），
/// 之后来源才追加「用户贴了含 id 的文字」，于是判定为 fastForward；回退成整串替换时目标
/// 正文里会出现 `<target_id>-backup`，本用例立刻变红。
#[test]
fn sync_keeps_user_text_that_merely_contains_source_id() {
    let env = ready_env("id-rewrite-sync-mention");
    let report = copy(&env, "uid-b", &["sess-1"]);
    let target_id = env.first_copy_id(&report);

    // 来源追加一条用户消息（内容里包含来源 id）+ 一条 assistant 回复。
    let mut source_text = std::fs::read_to_string(env.body_path("sess-1")).unwrap();
    for line in [
        json!({"type": "user", "sessionId": "sess-1", "text": MENTION_TEXT}),
        json!({"type": "assistant", "sessionId": "sess-1", "text": "好的"}),
    ] {
        source_text.push_str(&line.to_string());
        source_text.push('\n');
    }
    env.add_body("sess-1", &source_text);

    let preview = preview(&env, "uid-b");
    let group = &preview["groups"][0];
    assert_eq!(group["verdict"], "fastForward", "{preview}");
    let selection = selection(
        group["groupId"].as_str().unwrap(),
        group["previewToken"].as_str().unwrap(),
        SyncMode::FastForward,
    );

    let synced = sync(&env, "uid-b", &[selection]);
    assert!(synced["errors"].as_array().unwrap().is_empty(), "{synced}");
    assert_eq!(synced["synced"][0]["status"], "synced", "{synced}");

    let target_text = std::fs::read_to_string(env.body_path(&target_id)).unwrap();
    assert!(
        target_text.contains(MENTION_TEXT),
        "同步不得改写用户内容里「包含但不等于」来源 id 的字符串：{target_text}"
    );
    assert!(
        !target_text.contains(&format!("{target_id}-backup")),
        "整串替换的痕迹（把用户内容改成了目标 id）：{target_text}"
    );
    let ids = session_ids_of(&target_text);
    assert_eq!(ids.len(), 4, "记录数不变：{target_text}");
    for id in &ids {
        assert_eq!(
            id.as_deref(),
            Some(target_id.as_str()),
            "sessionId 字段必须改写成目标 id：{target_text}"
        );
    }
}

/// 用例 4：半截 JSON 行原样保留，其余行照常改写（纯函数层）。
///
/// 端到端路径上这种行本来会在 `ContentState::Unavailable` 处被更早拒掉，但改写函数是
/// 纯的、不假设调用方一定先校验过：它绝不能把一行坏数据扩散成整篇损坏。
#[test]
fn rewrite_keeps_half_json_line_verbatim_and_rewrites_others() {
    use crate::modules::rewrite::rewrite_ids_in_text;

    let broken = "{\"type\": \"user\", \"sessionId\": \"sess-1\", \"text\": \"被截断";
    let good = json!({"type": "assistant", "sessionId": "sess-1", "text": "完整"}).to_string();
    let untouched = "{\"type\": \"system\",   \"hint\": \"没有 id\"}";
    let text = format!("{broken}\n{good}\n{untouched}\n");

    let rewritten = rewrite_ids_in_text(&text, "sess-1", "sess-9");
    let lines: Vec<&str> = rewritten.split('\n').collect();

    assert_eq!(
        lines[0].as_bytes(),
        broken.as_bytes(),
        "半截 JSON 行必须原样保留"
    );
    assert!(
        lines[1].contains("\"sess-9\"") && !lines[1].contains("sess-1"),
        "合法行照常改写：{}",
        lines[1]
    );
    assert_eq!(
        lines[2].as_bytes(),
        untouched.as_bytes(),
        "不含 id 的行逐字节一致"
    );
    // 行结构与末尾换行原样保留。
    assert!(rewritten.ends_with('\n'));
    assert_eq!(rewritten.split('\n').count(), text.split('\n').count());
}

//! 正文（JSONL）里的会话 id 改写：**逐行精确等值替换**，不是整串文本替换。
//!
//! 两条通道、五条写入路径共用这一份实现，不得各写一遍：
//!
//! - CodeBuddy IDE 通道（`codebuddy_ide_session` / `codebuddy_ide_session_sync`）：
//!   - 真复制：`codebuddy_ide_session::content::copy_conversation_in`（生成新 id）；
//!   - 覆盖同步：`codebuddy_ide_session_sync` 的 `Overwrite` / `UnifyOverwrite`（目标保留自己的 id）；
//!   - 快进同步：`codebuddy_ide_session_sync` 的追加路径（逐行改写后追加）。
//! - WorkBuddy 会话通道（`session`）：
//!   - 复制：`session::copy::body::copy_body`；
//!   - 同步：`session::sync::plan::plan_sync_selection` 的正文模式。
//!
//! 为什么不能整串 `.replace(old_id, new_id)`：正文里会混进用户自己贴的日志 / JSON
//! （「见会话 `<id>`-backup」「`<id>`x」这类**包含但不等于**的串），整串替换会把这些
//! **用户内容**静默改写成新 id。而 `session_link` 的摘要把会话 id 归一成占位符，
//! 所以写后自检抓不到这类破坏——只能在写入层拒绝做整串替换。
//!
//! 判据与旧目录树通道（`crate::modules::vscode_session::replace_exact_ids`）同一套：
//! 先判定确有引用再改写，未命中的行**字节不变**。

use serde_json::Value;

/// 整篇正文的 id 改写：**逐行**处理，行结构与未命中的行逐字节保留。
///
/// 先做一次「文本里到底有没有这个 id」的粗判：没有就整篇原样返回（连行都不拆），
/// 与旧目录树通道的「先判定确有引用再改写，未命中文件字节不变」同一条纪律。
pub(crate) fn rewrite_ids_in_text(text: &str, old_id: &str, new_id: &str) -> String {
    if old_id.is_empty() || old_id == new_id || !text.contains(old_id) {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    for segment in text.split_inclusive('\n') {
        // 换行与 `\r\n` 必须原样带回去：正文的行结构本身就是内容身份的一部分。
        let (core, suffix) = split_line_suffix(segment);
        out.push_str(&rewrite_ids_in_line(core, old_id, new_id));
        out.push_str(suffix);
    }
    out
}

/// 拆出「行内容 / 行尾换行」两段（`\r\n` 与 `\n` 各自原样保留，末行可以没有换行）。
fn split_line_suffix(segment: &str) -> (&str, &str) {
    if let Some(core) = segment.strip_suffix("\r\n") {
        (core, "\r\n")
    } else if let Some(core) = segment.strip_suffix('\n') {
        (core, "\n")
    } else {
        (segment, "")
    }
}

/// 单行正文的 id 改写：**只重写「字符串值恰好等于 `old_id`」的字段**。
///
/// 三种情况（顺序就是安全性优先级）：
///
/// 1. **解析不出来**（半截 JSON / 非 JSON 行）→ 原样返回。改写绝不能把一行坏数据
///    扩散成整篇损坏；端到端路径上这种行本来会在 `ContentState::Unavailable` 处被更早拒掉，
///    但纯函数层也必须自保（谁都不该保证调用方一定先校验过）。
/// 2. **解析出来但没有「值恰好等于 `old_id`」的字符串** → 原样返回，**不重新序列化**
///    （键序、空格、转义、数字写法全部保持原字节，diff 里不该出现无关变化）。
/// 3. **命中** → 先按「引号包住的整串值」在原文里定点替换，再用解析结果核对；核对不上
///    （例如 id 恰好作为键出现，或存在转义差异）才退回整行重新序列化——正确性优先于最小 diff。
pub(crate) fn rewrite_ids_in_line(line: &str, old_id: &str, new_id: &str) -> String {
    if old_id.is_empty() || old_id == new_id || !line.contains(old_id) {
        return line.to_string();
    }
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return line.to_string();
    };
    let Some(rewritten) = remap_exact_strings(&value, old_id, new_id) else {
        // 只是「包含」而不是「等于」：一个字节都不动。
        return line.to_string();
    };
    let needle = json_string(old_id);
    let replacement = json_string(new_id);
    let candidate = line.replace(&needle, &replacement);
    if candidate != line {
        if let Ok(parsed) = serde_json::from_str::<Value>(&candidate) {
            if parsed == rewritten {
                return candidate;
            }
        }
    }
    // 定点替换对不上（id 作为键、或转义形态不同）：退回整行重排，宁可 diff 大一点也不改错。
    rewritten.to_string()
}

/// 把一个字符串按 serde_json 的转义规则拼回「带引号的字面量」。
///
/// 用序列化器而不是手写 `format!("\"{id}\"")`：会话 id 当前只含 `[0-9a-z-]`，但这里不该
/// 依赖这个前提——换个形态（例如带转义字符的 id）就会悄悄拼出一个匹配不上的 needle。
fn json_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| format!("\"{text}\""))
}

/// 「恰好等于」的递归改写（复用旧目录树通道同一套判据
/// [`crate::modules::vscode_session::replace_exact_ids`]）；没有命中返回 `None`。
///
/// 刻意**不**钻进「字符串化 JSON」内部（如 `extra`）：那需要把内层字符串重新序列化，
/// 既改变用户可见的转义形态，也让 diff 无法解释。这类字段多为日志载荷，不是客户端会
/// 顺着跳转的引用；与 `normalize_jsonl` 的「只替换本副本自己的 id」口径一致。
fn remap_exact_strings(value: &Value, old_id: &str, new_id: &str) -> Option<Value> {
    let mut out = value.clone();
    let map = std::collections::BTreeMap::from([(old_id.to_string(), new_id.to_string())]);
    crate::modules::vscode_session::replace_exact_ids(&mut out, &map);
    (out != *value).then_some(out)
}

//! 正文（JSONL）里的会话 id 改写：**逐行精确等值替换 + `_meta` 子树子串替换**，
//! 不是整串文本替换。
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
//! 只重写「值恰好等于旧 id」的字符串，先判定确有引用再改写，未命中的行**字节不变**。
//! 唯一的放宽是下面这条 `_meta` 例外，两条规则在**同一趟递归**里判定，不叠加两次。
//!
//! # 例外：`_meta` 子树内的子串改写（issue #46 / R10-01a）
//!
//! 客户端的每条记录都带 `$._meta.baggage`（W3C 遥测串），里面以**子串**形式写着
//! `codebuddy.session_id=<本会话 id>`。只做精确等值改写时这种子串被漏掉，副本残留来源
//! id；而读侧 `session_link` 会把**本副本自己的** id 的所有子串遮蔽成占位符，于是副本与
//! 来源的逐行摘要永久不同——所有关联会话都被判「双方都有更新」，覆盖同步也不收敛。
//!
//! 因此对 **`_meta` 子树内的字符串**额外允许子串改写。理由与范围（AGENTS.md §9 四要素，
//! 另见 `docs/ARCHITECTURE.md` 的「正文 id 改写」一节）：
//!
//! 1. **理由**：`_meta` 是 traceparent / baggage / incompleteNormalized 等工具与客户端
//!    元数据，不含用户内容，改写它不会动到用户可见的正文；
//! 2. **影响**：仅 `_meta` 子树；`$.content[].text`、`$.providerData.*` 等正文与工具输出
//!    仍走精确等值判据；
//! 3. **后续计划**：若 `_meta` 出现用户内容（客户端把正文塞进元数据），再收窄到具体键名；
//! 4. **登记位置**：本文件头 + `rewrite_ids_in_line` 的注释 + `docs/ARCHITECTURE.md`。
//!
//! 这条放宽仍受三条硬约束保护：**字节最小**（按 JSON 字面量定点替换，未命中字节不改）、
//! **不整行重排**（重新序列化会改键序，摘要会再次漂移）、**替换后校验**
//! （非 `_meta` 路径必须与原值完全相同，校验不过则整行不改）。

use serde_json::Value;

/// 整篇正文的 id 改写：**逐行**处理，行结构与未命中的行逐字节保留。
///
/// 先做一次「文本里到底有没有这个 id」的粗判：没有就整篇原样返回（连行都不拆），
/// 与旧目录树通道的「先判定确有引用再改写，未命中文件字节不变」同一条纪律。
pub(crate) fn rewrite_ids_in_text<'a>(
    text: &'a str,
    old_id: &str,
    new_id: &str,
) -> std::borrow::Cow<'a, str> {
    use std::borrow::Cow;
    if old_id.is_empty() || old_id == new_id || !text.contains(old_id) {
        // 未命中整篇原样返回（Cow::Borrowed 零拷贝）：GB 级正文下 `to_string()` 的一份
        // 整拷贝就足以把同步的峰值内存抬到 2× 以上（A6）。
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    for segment in text.split_inclusive('\n') {
        // 换行与 `\r\n` 必须原样带回去：正文的行结构本身就是内容身份的一部分。
        let (core, suffix) = split_line_suffix(segment);
        out.push_str(&rewrite_ids_in_line(core, old_id, new_id));
        out.push_str(suffix);
    }
    Cow::Owned(out)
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

/// `_meta` 子树的键名：客户端每条记录都带的工具元数据容器。
///
/// 只对这个键名（任意层级）下的字符串放宽成子串改写，理由与范围见文件头。
const META_KEY: &str = "_meta";

/// 单行正文的 id 改写：**重写「字符串值恰好等于 `old_id`」的字段，
/// 外加 `_meta` 子树内的子串**。
///
/// 四种情况（顺序就是安全性优先级）：
///
/// 1. **解析不出来**（半截 JSON / 非 JSON 行）→ 原样返回。改写绝不能把一行坏数据
///    扩散成整篇损坏；端到端路径上这种行本来会在 `ContentState::Unavailable` 处被更早拒掉，
///    但纯函数层也必须自保（谁都不该保证调用方一定先校验过）。
/// 2. **解析出来但没有任何命中**（既没有整值相等，`_meta` 子树里也没有子串）→ 原样返回，
///    **不重新序列化**（键序、空格、转义、数字写法全部保持原字节）。
/// 3. **命中** → 按命中字符串的 JSON 字面量在原文里**定点替换**（长字面量先替换，避免
///    短字面量先把长串拆开），再解析回来核对：结果必须**恰好**等于
///    「`_meta` 路径 = 原值.replace(old_id, new_id)、非 `_meta` 路径逐字不变」那份期望值。
/// 4. **核对不过**（例如 id 恰好作为键出现、或同一字面量也出现在用户正文里被顺带匹配）→
///    整行不改。宁可留下残留让用户在预览里看到，也绝不误改用户正文；也**不**退回整行
///    重新序列化——重排键序会让副本摘要再次与来源漂移，本卡要修的问题会原地复发。
pub(crate) fn rewrite_ids_in_line(line: &str, old_id: &str, new_id: &str) -> String {
    if old_id.is_empty() || old_id == new_id || !line.contains(old_id) {
        return line.to_string();
    }
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return line.to_string();
    };
    let Some(expected) = plan_line_rewrite(&value, old_id, new_id) else {
        // 只是「包含」而不是「等于」、也不在 `_meta` 里：一个字节都不动。
        return line.to_string();
    };
    let candidate = replace_literals(line, &expected.pairs);
    // 校验是这条放宽规则的守门人：解析结果必须**恰好**等于期望值，多改一个字都退回原文。
    if serde_json::from_str::<Value>(&candidate).ok().as_ref() == Some(&expected.value) {
        return candidate;
    }
    line.to_string()
}

/// 一次改写计划：期望的解析结果 + 「在原文里要替换的字面量对」。
struct LineRewrite {
    /// 改写后的语义（用于校验定点替换的结果是否只动了该动的地方）。
    value: Value,
    /// `(原字面量, 新字面量)`；字面量带引号与转义，能直接在行文本里定位。
    pairs: Vec<(String, String)>,
}

/// 算出这一行「应该变成什么」以及需要定点替换的字面量；没有任何命中返回 `None`。
///
/// **一趟递归同时应用两条规则**，顺序由「这个字符串自己」决定，不由「哪一遍先跑」决定：
///
/// - 值**恰好等于** `old_id` → 整值改写（与旧目录树通道 `replace_exact_ids` 同判据，
///   任意层级，`_meta` 内外一致）；
/// - 否则，在 `_meta` 子树内且**包含** `old_id` → 子串改写。
///
/// 刻意不做「先整值改写一遍、再拿改完的树跑子串那一遍」：那样第二遍会看到第一遍写进去的
/// `new_id`，一旦新 id 里含有旧 id（例如 `abc` → `abc-def`）就会被改第二次、变成
/// `abc-def-def`，而「期望值」自己也算错时校验救不回来。一趟走完则每个字符串只判定一次。
fn plan_line_rewrite(value: &Value, old_id: &str, new_id: &str) -> Option<LineRewrite> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    let rewritten = remap_strings(value, old_id, new_id, false, &mut pairs)?;
    // 同一个「原文 → 新文」可能命中多处，去重后定点替换只需跑一次。
    pairs.sort();
    pairs.dedup();
    Some(LineRewrite {
        value: rewritten,
        pairs,
    })
}

/// 递归改写单个 JSON 值；没有命中返回 `None`（调用方据此保留原值、避免无谓的克隆）。
///
/// `in_meta` 在遇到键名恰为 [`META_KEY`] 的对象成员时置位，并沿数组 / 嵌套对象继续传递：
/// 客户端每行顶层都有 `_meta`，嵌套出现时语义相同，一并覆盖。值得注意的是
/// **置位只发生在值分支上**：键名本身不参与改写（`replace_exact_ids` 同样只改值），
/// 否则 `{"<old_id>": …}` 这类行会被改坏。
fn remap_strings(
    value: &Value,
    old_id: &str,
    new_id: &str,
    in_meta: bool,
    pairs: &mut Vec<(String, String)>,
) -> Option<Value> {
    match value {
        Value::String(text) => {
            let rewritten = if text == old_id {
                new_id.to_string()
            } else if in_meta && text.contains(old_id) {
                text.replace(old_id, new_id)
            } else {
                return None;
            };
            pairs.push((json_string(text), json_string(&rewritten)));
            Some(Value::String(rewritten))
        }
        Value::Array(items) => {
            let mut changed = false;
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match remap_strings(item, old_id, new_id, in_meta, pairs) {
                    Some(rewritten) => {
                        changed = true;
                        out.push(rewritten);
                    }
                    None => out.push(item.clone()),
                }
            }
            changed.then_some(Value::Array(out))
        }
        Value::Object(members) => {
            let mut changed = false;
            let mut out = serde_json::Map::with_capacity(members.len());
            for (key, member) in members {
                let child_in_meta = in_meta || key == META_KEY;
                match remap_strings(member, old_id, new_id, child_in_meta, pairs) {
                    Some(rewritten) => {
                        changed = true;
                        out.insert(key.clone(), rewritten);
                    }
                    None => {
                        out.insert(key.clone(), member.clone());
                    }
                }
            }
            changed.then_some(Value::Object(out))
        }
        _ => None,
    }
}

/// 按字面量在行文本里定点替换；长字面量先替换（短的可能是长的前缀）。
///
/// 只替换**作为 JSON 值**出现的位置（见 [`replace_value_literal`]），键名一个字节都不动——
/// `replace_exact_ids` 也只改值，两侧判据必须一致。
///
/// 剩下的越界情形仍由 [`rewrite_ids_in_line`] 的解析核对兜住：同一字面量在用户正文里也
/// 整段出现时（例如用户把整条 `_meta.baggage` 粘进消息），替换会连正文一起改，候选解析
/// 回来必然不等于期望值，那一行原样保留。宁可漏改不可错改。
///
/// 长字面量先替换的另一重理由：`_meta.baggage` 那个整串字面量里含 id，若先替换短的
/// `"<old_id>"`（带引号的整值形态）就会把长串拆开，长串的 needle 再也匹配不到。
fn replace_literals(line: &str, pairs: &[(String, String)]) -> String {
    let mut ordered: Vec<&(String, String)> = pairs.iter().collect();
    ordered.sort_by_key(|pair| std::cmp::Reverse(pair.0.len()));
    let mut out = line.to_string();
    for (needle, replacement) in ordered {
        if out.contains(needle.as_str()) {
            out = replace_value_literal(&out, needle, replacement);
        }
    }
    out
}

/// 把 `text` 里所有「作为 JSON 值出现」的 `needle` 换成 `replacement`。
///
/// 判定键名的依据是 JSON 文法本身，不是猜测：一个字符串 token 后面（允许空白）紧跟 `:`
/// **当且仅当**它是对象的键；值后面不可能出现冒号。于是 `{"<id>": "<id>"}` 只改右边的值，
/// 左边键名保持原样——不然这整行会因为「改到键名」被校验退回，白丢一次改写机会。
fn replace_value_literal(text: &str, needle: &str, replacement: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(index) = rest.find(needle) {
        out.push_str(&rest[..index]);
        let after = &rest[index + needle.len()..];
        if after.trim_start().starts_with(':') {
            // 键名：原样抄回去。
            out.push_str(needle);
        } else {
            out.push_str(replacement);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// 把一个字符串按 serde_json 的转义规则拼回「带引号的字面量」。
///
/// 用序列化器而不是手写 `format!("\"{id}\"")`：会话 id 当前只含 `[0-9a-z-]`，但这里不该
/// 依赖这个前提——换个形态（例如带转义字符的 id）就会悄悄拼出一个匹配不上的 needle。
fn json_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| format!("\"{text}\""))
}

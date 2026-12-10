//! 会话正文的摘要、完整性校验与规范化规则。
//!
//! 摘要有两套**口径**，刻意分开（改任一套都不影响另一套）：
//! - 存储口径：`line_digests` / `total_digest`，供写后校验、备份清单与配对基线使用，
//!   必须逐字反映磁盘上的字节；
//! - 比较口径：`comparable_line_digests`，只在同步判定里使用，把「复制/同步时对末条
//!   assistant 消息做的归一留痕」改写成确定性形式后再取摘要（见
//!   [`comparable_line_digest`]）。归一本身是写入的既定行为，副本不该因此被判定成
//!   「用户改动」；但存储口径不能跟着变，否则基线文件与写后校验会一起失真。
//!
//! 比较口径在**同一个函数里**再做两件事（issue #46 / #49，见 [`ComparableMask`]）：
//!
//! 1. 同组成员（含历史成员）的 UUID 按同一规则遮蔽：独立 UUID 和 `_meta` 字符串值中的
//!    UUID 子串参与遮蔽，正文里的 `UUID-backup` 一类字面量保留原样（issue #75）。
//! 2. 兜底：`$._meta.baggage` 里 `codebuddy.session_id=` 的**值**归一成同一标记。它只覆盖
//!    「残留 id 已经不属于本组任何成员」的情况（源账号被移出组、跨组复制、手抄副本），
//!    作用域严格限定在 `_meta` 的 baggage 字符串内——`$.content[].text` / `$.text` /
//!    `$.message` 一个字节都不碰（#41 的成果由负向用例守）。
//!
//! 两条归一**只在比较口径生效**：`line_digests` / `total_digest` 仍是磁盘字节的逐字摘要，
//! 基线、写后核验、恢复都不受影响。

use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;
use std::io::ErrorKind;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// 归一化时替代「本副本 sessionId」的固定标记。其余 sessionId 一律保留原文。
pub const SESSION_ID_MARKER: &str = "__wb_shift_session_id__";

/// 正文归一化规则版本；**规则变化必须递增**（design §3.1）。
///
/// 配对基线依赖此值判断是否可继续比较：版本不同一律视为不可验证，不得跨版本比较摘要。
pub const NORMALIZATION_VERSION: u32 = 1;

// ---------------------------------------------------------------------------
// 比较口径的遮蔽上下文（issue #46 / #49）
// ---------------------------------------------------------------------------

/// 比较口径的遮蔽上下文：本副本自己的 id + **同组全部成员**的 id。
///
/// 构造时**不过滤成员状态**（`active` / `stale` / `superseded` 一律进集合）：成员被替换或
/// 判定失效后，它的 id 仍然留在副本的 `$._meta.baggage` 里，过滤掉就遮不到，「换过一次
/// 账号」的组会立刻重新报分歧（#46 的真实形态）。
///
/// 只有本副本 id 时（调用方拿不到组上下文，例如写路径与复制同内容判定）`is_own_only()`
/// 为真：比较口径与改造前**逐字相同**，不做 `_meta` 键值归一——兜底规则的前提是「知道本组
/// 有哪些 id」，没有上下文时无从判断什么叫「残留」。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ComparableMask {
    /// 去重后的 id 列表（第 0 个是本副本自己的 id；顺序不影响结果）。
    ids: Vec<String>,
}

impl ComparableMask {
    /// 由本副本 id 与同组其它成员的 id 构造；空串与重复项被丢弃。
    pub fn of(own_session_id: &str, sibling_ids: &[String]) -> Self {
        let mut ids: Vec<String> = Vec::with_capacity(sibling_ids.len() + 1);
        let own = own_session_id.trim();
        if !own.is_empty() {
            ids.push(own.to_string());
        }
        for id in sibling_ids {
            let id = id.trim();
            if id.is_empty() || ids.iter().any(|existing| existing == id) {
                continue;
            }
            ids.push(id.to_string());
        }
        Self { ids }
    }
}

/// 逐行遮蔽的实际执行者：把 id 集合编译成一次性的索引，避免每行重扫 id 列表。
///
/// 为什么需要它：真实组可以有一千多个成员（#49 是 1170），逐行对每个 id 做
/// `contains` 是一万七千行 × 一千多个 id 的乘积。这里改成**单趟扫描候选 id 形状**再查哈希表，
/// 单行成本只与行长度线性相关。
struct MaskRuntime<'a> {
    lookup: HashSet<&'a str>,
    /// 本副本自己的 id（存储口径唯一要遮蔽的那个）。
    own: &'a str,
    /// 集合里的 id 全是 36 位 UUID 形状：可以走「扫连字符」的快路径。
    ///
    /// 否时不猜形状（用例里的 `sess-1` 这类 id 也存在），退回逐个 `contains` + 替换。
    uuid_only: bool,
    /// 是否启用 `_meta` 键值兜底（有同级 id 时才是「已知本组 id 集合」）。
    fallback: bool,
}

/// 集合里的 id 是否都是 UUID 形状（36 位、4 个连字符、其余十六进制）。
fn is_uuid_shaped(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.len() != UUID_LEN {
        return false;
    }
    bytes.iter().enumerate().all(|(index, byte)| {
        if matches!(index, 8 | 13 | 18 | 23) {
            *byte == b'-'
        } else {
            byte.is_ascii_hexdigit()
        }
    })
}

const UUID_LEN: usize = 36;

/// 该字节是否属于 id 的字符集（十六进制或连字符）：用于确认候选两侧不在更长的 id 里。
fn is_id_byte(byte: u8) -> bool {
    byte.is_ascii_hexdigit() || byte == b'-'
}

impl<'a> MaskRuntime<'a> {
    fn new(mask: &'a ComparableMask) -> Self {
        let lookup: HashSet<&'a str> = mask.ids.iter().map(String::as_str).collect();
        let uuid_only = !lookup.is_empty() && lookup.iter().all(|id| is_uuid_shaped(id));
        // 集合第 0 个恒为本副本自己的 id（见 `ComparableMask::of`）。
        let own = mask.ids.first().map_or("", String::as_str);
        Self {
            lookup,
            own,
            uuid_only,
            fallback: mask.ids.len() > 1,
        }
    }

    /// 一行正文在**两种口径**下的形态：同一趟扫描同时得到，避免为两套摘要扫两遍正文。
    ///
    /// 这是列表冷启动的关键路径（#49 的 1170 成员，见 `evidence/R10-01b/perf.md`）：
    /// 原先「存储口径扫一遍（`contains` + `replace`）+ 比较口径再扫一遍」是两次全文扫描，
    /// 合起来让冷启动涨到基线的两倍多；合成一趟后，比较口径的额外成本只剩「真的变了才多算
    /// 一次哈希」。
    fn forms<'b>(&self, line: &'b str) -> LineForms<'b> {
        if self.own.is_empty() || self.lookup.is_empty() {
            return self.finish(Cow::Borrowed(line), None);
        }
        if self.uuid_only {
            self.forms_uuid(line)
        } else {
            self.forms_plain(line)
        }
    }

    /// UUID 形状集合的主路径：按**连字符位置**派生候选，一趟扫描写出两份产物。
    ///
    /// 为什么不用「逐字节推进」：UUID 的第 9 个字符**必须**是 `-`，因此任何一个 36 字节窗口
    /// 都唯一对应一个「位置 p 的连字符」，候选起点就是 `p - 8`。于是把扫描换成「用 `memchr`
    /// 找所有 `-`，再在 `p - 8` 上做完整校验」——`str::find` 走的是 SIMD 化的单字节搜索，
    /// 而逐字节循环只有几百 MB/s（三种实现的对比如 `evidence/R10-01b/perf.md`）。
    ///
    /// 存储摘要仍遮蔽自己的每次出现。组内比较对自己的和其他成员的 UUID 使用同一边界，
    /// 这样复制时原样保留的用户字面量就能等价，而写侧改写的 `_meta` 字符串也能等价。
    fn forms_uuid<'b>(&self, line: &'b str) -> LineForms<'b> {
        let bytes = line.as_bytes();
        let mut storage: Option<String> = None;
        let mut comparable: Option<String> = None;
        let mut own_copied = 0usize;
        let mut comparable_copied = 0usize;
        let mut search_from = 0usize;
        let metadata = OnceCell::new();
        let mut comparable_differs = false;
        while let Some(offset) = line[search_from..].find('-') {
            let dash = search_from + offset;
            search_from = dash + 1;
            // 连字符只能是 UUID 的第 9 个字符（下标 8）。
            let Some(start) = dash.checked_sub(8) else {
                continue;
            };
            let end = start + UUID_LEN;
            let Some(candidate) = line.get(start..end) else {
                continue;
            };
            let own = candidate == self.own;
            if !own && !self.lookup.contains(candidate) {
                continue;
            }
            let replace_storage = own && start >= own_copied;
            let replace_comparable = if self.fallback {
                start >= comparable_copied
                    && (has_uuid_boundaries(bytes, start, end)
                        || metadata
                            .get_or_init(|| metadata_string_spans(line))
                            .iter()
                            .any(|span| span.start <= start && end <= span.end))
            } else {
                replace_storage
            };
            if replace_storage {
                let buffer = storage.get_or_insert_with(|| String::with_capacity(line.len() + 32));
                buffer.push_str(&line[own_copied..start]);
                buffer.push_str(SESSION_ID_MARKER);
                own_copied = end;
            }
            if replace_comparable {
                let buffer =
                    comparable.get_or_insert_with(|| String::with_capacity(line.len() + 32));
                buffer.push_str(&line[comparable_copied..start]);
                buffer.push_str(SESSION_ID_MARKER);
                comparable_copied = end;
            }
            comparable_differs |= replace_storage != replace_comparable;
            search_from = search_from.max(own_copied.min(comparable_copied));
        }
        let storage = match storage {
            Some(mut buffer) => {
                buffer.push_str(&line[own_copied..]);
                Cow::Owned(buffer)
            }
            None => Cow::Borrowed(line),
        };
        let comparable = comparable_differs.then(|| {
            let mut buffer = comparable.unwrap_or_default();
            buffer.push_str(&line[comparable_copied..]);
            buffer
        });
        self.finish(storage, comparable)
    }

    /// 非 UUID 形状的 id（用例与旧库）：退回「逐个替换」，语义与改造前逐字相同。
    ///
    /// 这条路径本来就是 O(集合大小 × 行数) 次子串搜索，只在 id 不是标准 UUID 时才会走到，
    /// 真实库（36 位 UUID）永远走 [`Self::forms_uuid`]。
    fn forms_plain<'b>(&self, line: &'b str) -> LineForms<'b> {
        let storage = if line.contains(self.own) {
            Cow::Owned(line.replace(self.own, SESSION_ID_MARKER))
        } else {
            Cow::Borrowed(line)
        };
        let mut comparable: Option<String> = None;
        for id in &self.lookup {
            if *id == self.own {
                continue;
            }
            let current = comparable.as_deref().unwrap_or(storage.as_ref());
            if current.contains(id) {
                comparable = Some(current.replace(id, SESSION_ID_MARKER));
            }
        }
        self.finish(storage, comparable)
    }

    /// 兜底收尾：`_meta` 键值归一**只**作用在比较口径上（存储口径一个字节都不动）。
    ///
    /// `comparable` 为 `None` 表示「与存储口径逐字相同」，调用方直接复用存储摘要。
    fn finish<'b>(&self, storage: Cow<'b, str>, comparable: Option<String>) -> LineForms<'b> {
        if !self.fallback {
            return LineForms {
                storage,
                comparable,
            };
        }
        // 有同级命中时兜底作用在比较口径那一行上；没有时退回存储口径那一行。
        let normalized = match comparable {
            Some(text) => Some(match mask_meta_session_key(Cow::Owned(text)) {
                Cow::Owned(text) => text,
                // 传入 Owned 时只在「无事可做」的情况下返回 Borrowed，这一支不可达；
                // 为防御起见仍按原文处理，绝不丢内容。
                Cow::Borrowed(text) => text.to_string(),
            }),
            None => match mask_meta_session_key(Cow::Borrowed(storage.as_ref())) {
                Cow::Owned(text) => Some(text),
                Cow::Borrowed(_) => None,
            },
        };
        LineForms {
            storage,
            comparable: normalized,
        }
    }

    /// 比较口径的单行归一。只用于带「末条归一签名」的少数行：那条路径要先把行改写成确定性
    /// 形式再遮蔽（见 [`comparable_normalized_line`]）。
    fn apply<'b>(&self, line: &'b str) -> Cow<'b, str> {
        let forms = self.forms(line);
        match forms.comparable {
            Some(text) => Cow::Owned(text),
            None => forms.storage,
        }
    }
}

/// 一行正文在两种口径下的形态（见 [`MaskRuntime::forms`]）。
struct LineForms<'b> {
    /// 存储口径：只有自己的 id 变成占位符；`Cow::Borrowed` = 一个字节没改。
    storage: Cow<'b, str>,
    /// 比较口径：自己的 id + 同组 id 全遮蔽，再做 `_meta` 键值兜底。
    /// `None` = 与 `storage` 逐字相同。
    comparable: Option<String>,
}

/// 已匹配的 UUID 两侧是否都不紧邻 id 字符。
fn has_uuid_boundaries(bytes: &[u8], start: usize, end: usize) -> bool {
    (start == 0 || !is_id_byte(bytes[start - 1]))
        && bytes.get(end).is_none_or(|byte| !is_id_byte(*byte))
}

/// 只有遇到嵌在其它文本里的成员 UUID 时才扫描此行。沿用写侧的 `_meta` 范围，
/// 按原始 JSON 的字符串边界收集值的位置，保留内容、键和排版的原始字节。
fn metadata_string_spans(line: &str) -> Vec<Range<usize>> {
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut cursor = 0;
    let mut metadata_end = 0;
    while let Some(offset) = line[cursor..].find('"') {
        let start = cursor + offset;
        let Some(end) = scan_json_string_end(bytes, start) else {
            break;
        };
        cursor = end;
        let next = skip_json_ws(bytes, end);
        if bytes.get(next) == Some(&b':') {
            let key = &line[start + 1..end - 1];
            if start >= metadata_end
                && (key == "_meta"
                    || (key.contains('\\')
                        && serde_json::from_str::<String>(&line[start..end])
                            .is_ok_and(|decoded| decoded == "_meta")))
            {
                let value_start = skip_json_ws(bytes, next + 1);
                if let Some(value_end) = scan_json_value_end(bytes, value_start) {
                    metadata_end = value_end;
                }
            }
        } else if end <= metadata_end {
            spans.push(start + 1..end - 1);
        }
    }
    spans
}

/// `$._meta.baggage` 里 `codebuddy.session_id=` 这个键的值的占位前缀。
const BAGGAGE_SESSION_KEY: &str = "codebuddy.session_id=";

/// 行里是否还有「值不是占位符」的 `codebuddy.session_id=`（键值归一的便宜前置判断）。
///
/// 为什么值得单独先扫一遍：真实正文 97% 的行都带这个键，而同一行的**自己的** id 已经被
/// [`MaskRuntime::mask_ids`] 换成占位符了 —— 那种情况下兜底无事可做。用 `find`（memchr）
/// 扫一遍前缀比"定位 `_meta` → 定位 `baggage` → 取出值"便宜一个量级，正常行因此完全跳过
/// 兜底路径（实测见 `evidence/R10-01b/perf.md`）。
fn has_residual_session_key(line: &str) -> bool {
    let mut cursor = 0usize;
    while let Some(found) = line[cursor..].find(BAGGAGE_SESSION_KEY) {
        let value_at = cursor + found + BAGGAGE_SESSION_KEY.len();
        if !line[value_at..].starts_with(SESSION_ID_MARKER) {
            return true;
        }
        cursor = value_at;
    }
    false
}

/// 兜底：把 `$._meta.baggage` 里 `codebuddy.session_id=` 的**值**归一成 [`SESSION_ID_MARKER`]。
///
/// 作用域是刻意收窄的（#41 的成果不能退回）：
/// - 只在顶层 `_meta` 对象里找 `baggage`，且只在它的**字符串值**内替换；
/// - 键名、baggage 里的其它字段、行内其余字节一个都不动；
/// - `$.content[].text` / `$.text` / `$.message` 里出现同样的前缀**不会**被改写（负向用例）。
///
/// 只覆盖「残留 id 不属于本组任何成员」的情况；属于成员的那些已经被 [`MaskRuntime::mask_ids`]
/// 遮掉了，这里对同一段再跑一次是幂等的（值已经是标记就跳过）。
fn mask_meta_session_key(line: Cow<'_, str>) -> Cow<'_, str> {
    // 便宜预筛：绝大多数行（以及所有不带客户端元数据的行）就此返回。
    if !line.contains("\"_meta\"") || !has_residual_session_key(&line) {
        return line;
    }
    let Some((meta_start, meta_end)) = top_level_value_span(&line, "_meta") else {
        return line;
    };
    if !line[meta_start..meta_end].starts_with('{') {
        return line;
    }
    let bytes = line.as_bytes();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut cursor = meta_start;
    while let Some(found) = line[cursor..meta_end].find("\"baggage\"") {
        let key_at = cursor + found;
        let mut index = skip_json_ws(bytes, key_at + "\"baggage\"".len());
        if bytes.get(index) != Some(&b':') {
            cursor = key_at + 1;
            continue;
        }
        index = skip_json_ws(bytes, index + 1);
        let Some(string_end) = scan_json_string_end(bytes, index) else {
            cursor = key_at + 1;
            continue;
        };
        // 只有字符串形态的 baggage 才有「键=值」可言；其它形态一律不动。
        let (inner_start, inner_end) = (index + 1, string_end.saturating_sub(1));
        let mut position = inner_start;
        while position < inner_end {
            let Some(offset) = line[position..inner_end].find(BAGGAGE_SESSION_KEY) else {
                break;
            };
            let value_start = position + offset + BAGGAGE_SESSION_KEY.len();
            // 值到下一个 `,` 或 baggage 字符串结尾（session id 不含逗号）。
            let mut value_end = value_start;
            while value_end < inner_end && bytes[value_end] != b',' {
                value_end += 1;
            }
            if value_start < value_end && &line[value_start..value_end] != SESSION_ID_MARKER {
                ranges.push((value_start, value_end));
            }
            if value_end <= value_start {
                break;
            }
            position = value_end;
        }
        cursor = string_end;
    }
    if ranges.is_empty() {
        return line;
    }
    let mut out = String::with_capacity(line.len() + ranges.len() * 8);
    let mut copied = 0usize;
    for (start, end) in ranges {
        out.push_str(&line[copied..start]);
        out.push_str(SESSION_ID_MARKER);
        copied = end;
    }
    out.push_str(&line[copied..]);
    Cow::Owned(out)
}

/// 同组 id 集合 + 成员状态的指纹：列表快照缓存与预览判定缓存的键要素。
///
/// 为什么把成员状态也算进来：id 集合（遮蔽口径）与状态无关，但**组的判定结果**与状态有关
/// ——成员从 `active` 变 `stale` / `superseded` 之后，组矩阵与组摘要必须重算。把状态一起
/// 纳入指纹，缓存就不可能在「只有成员状态变了」时命中旧结果（验收 6）。
///
/// 排序后哈希：成员在 `LinkGroup.members` 里的顺序不代表语义（写入顺序会变），不排序会让
/// 同一份集合算出不同指纹、缓存永不命中。
pub fn sibling_fingerprint(members: &[(&str, &str)]) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let mut rows: Vec<(&str, &str)> = members
        .iter()
        .map(|(id, state)| (id.trim(), state.trim()))
        .filter(|(id, _)| !id.is_empty())
        .collect();
    rows.sort_unstable();
    rows.dedup();
    let mut hasher = DefaultHasher::new();
    // 加版本盐：日后口径变化时旧指纹自然不命中，不必等进程重启。
    hasher.write(b"wb-shift-sibling-mask-v1\0");
    for (id, state) in rows {
        id.hash(&mut hasher);
        b'\0'.hash(&mut hasher);
        state.hash(&mut hasher);
    }
    hasher.finish()
}

// ---------------------------------------------------------------------------
// 内容版本（design §3.1）
// ---------------------------------------------------------------------------

/// 归一化后的有序内容身份：逐行摘要 + 总摘要 + 记录数。
///
/// 行摘要对「长度编码 + 归一化行字节」取 SHA-256，记录分隔无歧义；行顺序、重复次数、
/// 键序都参与摘要，因此重排、去重、重写都会产生不同的内容身份。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NormalizedContent {
    pub record_count: usize,
    pub line_digests: Vec<String>,
    /// 判定用的行摘要：只把带「末条归一签名」的 assistant 行改写成确定性形式，
    /// 其余行与 `line_digests` 逐字相同；没有签名时两者完全相等。
    ///
    /// A18：`None` 表示「与 `line_digests` 完全相同」，不再复制一份（500MB 正文下
    /// 这份重复曾占峰值内存的一半）。读取时只在**真的出现差异**时才克隆前序行摘要
    /// 并转入 `Some`，因此常见路径的内存只有一份。
    pub comparable_line_digests: Option<Vec<String>>,
    pub total_digest: String,
}

impl NormalizedContent {
    /// 比较口径的行摘要；没有差异时直接借用存储口径，不复制。
    pub fn comparable(&self) -> &[String] {
        self.comparable_line_digests
            .as_deref()
            .unwrap_or(&self.line_digests)
    }
}

/// 一次成功读取的正文快照。
///
/// `text` 与摘要来自同一次读取：复制时直接写这一份，避免二次读取产生的 TOCTOU；
/// `full_digest` 覆盖原始字节（含空白），供之后的预览版本校验使用。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentSnapshot {
    pub text: String,
    pub full_digest: String,
    pub normalized: NormalizedContent,
    /// 正文里最新一条记录的毫秒时间戳（口径同 [`record_timestamp_of`]：只认正数）。
    ///
    /// 在**归一化的同一趟逐行解析**里顺带得到（见 [`normalize_jsonl_with_latest`]），
    /// 因此读一次正文就同时拿到「内容身份」与「最近活跃时间」，不需要为后者再扫一遍
    /// MB 级正文。`None` = 这篇正文一个可用时间戳都没有（旧记录 / 全空行 / 时间戳写坏），
    /// 调用方必须回退到会话行自己的 `updated_at`，不得当成 0 或「刚刚」。
    pub latest_at: Option<i64>,
    /// 列表页预计算的摘要与预览（缓存命中时 `text` 为空，只能靠这两个字段出内容）。
    ///
    /// 写路径（复制 / 同步）必须读全文并保留 `text`，此时为 `None`；列表装配路径会
    /// 填充它，使缓存命中后不必再保留 MB 级正文原文（实测全文缓存 531 份要 3.4GB）。
    pub list_facts: Option<Arc<ListFacts>>,
    /// 这一次读取做过的修复（跨行合并 / 跳过坏行）。默认空 = 正文逐行合法。
    ///
    /// 放在快照里而不是 `ContentState` 的新变体里：状态语义（可验证 / 不可验证）不变，
    /// 变的只是「这份可验证的内容是不是原封不动的」——UI 据此在条数后补一句
    /// 「N 处已合并」/「N 处已跳过」，判定与写入口径完全不受影响。
    pub repairs: RepairSummary,
}

/// 一次读取里做过的修复：无损合并与有损跳过分开记账。
///
/// 两者不能混成一个计数：合并是**没有丢记录**的排版还原，跳过是**丢了记录**的显式取舍，
/// 用户看到的文案与可接受程度完全不同（前者不需要确认，后者必须逐次确认）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepairSummary {
    /// 被合并的跨行记录：每段一条（≥2 行折叠成 1 条）。
    pub merged: Vec<MergedSpan>,
    /// 被跳过的坏行：每行一条，带行号、字节数与脱敏摘要。
    pub dropped: Vec<DroppedLine>,
}

impl RepairSummary {
    /// 什么都没有修（正常正文）：UI 只显示「N 条内容」。
    pub fn is_empty(&self) -> bool {
        self.merged.is_empty() && self.dropped.is_empty()
    }

    /// 合并处数（一段多行只算 1 处，与文案「M 处已合并」一致）。
    pub fn merged_count(&self) -> usize {
        self.merged.len()
    }

    /// 跳过行数。
    pub fn dropped_count(&self) -> usize {
        self.dropped.len()
    }

    /// 前端展示用的计数载荷：`{"merged": n, "dropped": m}`；**没有修复时为 `None`**（不下发）。
    ///
    /// 只下发计数、不下发明细：列表要装配上百个组，展示只需要「几处」；明细留在
    /// 复制报告与操作日志里。`None` 而不是 `{"merged":0,"dropped":0}`，让载荷对正常会话
    /// 保持零增长，「缺字段 = 没有修复」也就成了天然兼容约定。
    pub fn to_payload(&self) -> Option<serde_json::Value> {
        if self.is_empty() {
            return None;
        }
        Some(serde_json::json!({
            "merged": self.merged_count(),
            "dropped": self.dropped_count(),
        }))
    }
}

/// 一段被无损合并的跨行记录（pretty-printed 对象被换行拆成多行写入）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MergedSpan {
    /// 起始行号（1-based，合并前的行号）。
    pub line: usize,
    /// 折叠了多少行（≥2）。
    pub lines: usize,
}

/// 一行被显式跳过的坏行：行号 + 字节数 + 脱敏摘要，供报告与操作日志记账。
///
/// 带 `Serialize` / `Deserialize` 是为了让操作日志（`session-links/operations/*.json`）
/// 与前端载荷共用同一份 `{line, bytes, excerpt}` 形态：两处各写一份结构，迟早会分叉。
/// 字段全部 `#[serde(default)]`：日后加字段时旧记录仍能反序列化。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DroppedLine {
    /// 行号（1-based，与用户在编辑器里看到的一致）。
    #[serde(default)]
    pub line: usize,
    /// 该行字节数（不是字符数）。
    #[serde(default)]
    pub bytes: usize,
    /// 该行前若干字符，控制字符已转义（见 [`line_excerpt`]）。
    #[serde(default)]
    pub excerpt: String,
}

/// 列表页从正文里真正需要的小结果：两条摘要用文本 + 预览 + 记录数。
///
/// 同步判定用的逐行指纹（`normalized`）仍在 `ContentSnapshot` 里，每条约几十 KB，
/// 远小于正文原文；这里只补上从 `text` 派生、又必须跟着缓存走的部分。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListFacts {
    pub excerpt: Option<String>,
    pub preview: Vec<serde_json::Value>,
    pub record_count: Option<usize>,
}

/// 正文读取结果。`Unavailable` 表示内容不可验证（空/非法/读取期间变化），
/// 调用方不得据此快进或覆盖。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContentState {
    Missing,
    Ready(ContentSnapshot),
    Unavailable(String),
}

/// 正文读取策略：决定「严格校验失败」时是拒绝、无损合并还是显式跳过。
///
/// **不新增 [`ContentState`] 变体**是刻意的：`ContentState::` 在 core 里有 130+ 处匹配、
/// 分布在 20 多个文件，多一个变体会让每个 `match` 都变成编译错误，改动半径从「读写正文
/// 的几处」涨到「恢复 / 清理 / 导出」全都要过一遍，回归面积远大于收益。因此「部分损坏」
/// 用旁路表达：策略决定 `Ready` 里带不带 `RepairSummary`，失败时另外给
/// [`ContentDiagnostic`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReadPolicy {
    /// 逐行合法才接受。建立/更新关联、同步判定与所有写路径都用它（**默认**）。
    #[default]
    Strict,
    /// 允许**跨行合并**（无损）：只用于列表 / 详情这类只读展示。
    Lossless,
    /// 用户显式确认后允许跳过中间坏行（有损）：只有携带确认的路径才传它。
    AllowDrop,
}

impl ReadPolicy {
    /// 把「用户是否已确认跳过坏行」映射成读取策略。
    ///
    /// 只留这一个映射入口：各处自己写 `if confirmed { AllowDrop } else { Strict }` 时，
    /// 一旦有人把默认值写反，就会变成「不确认也丢行」——那是这条链上最贵的错误。
    pub(crate) fn for_drop(drop_bad_lines: bool) -> Self {
        if drop_bad_lines {
            Self::AllowDrop
        } else {
            Self::Strict
        }
    }

    /// 该策略是否允许跳过坏行（修复层按它决定「报错 / 丢弃」）。
    pub(crate) fn allows_drop(self) -> bool {
        matches!(self, Self::AllowDrop)
    }
}

/// 一次失败读取的可操作诊断：路径 + 位置 + 该行摘要。
///
/// 与 [`ContentState::Unavailable`] 里的字符串**同时存在**，不是替代关系：字符串保持
/// 逐字不变（前端提示、排障脚本与既有单测都按那个骨架匹配），本结构只补上「用户能自助
/// 修复」所需的事实——文件在哪、哪一行、那一行长什么样。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentDiagnostic {
    /// 与 `Unavailable` 同一句原因（含列号、字节数、是否末行）。
    pub reason: String,
    /// 正文文件的绝对路径（用户据此「在文件夹中显示」）。
    pub path: PathBuf,
    /// 坏行行号（1-based，口径同 `normalize_jsonl`：末尾空行已剔除）。
    pub line: usize,
    /// 解析器给出的列号；非解析失败（空行等）时为 1。
    pub column: usize,
    /// 该行**字节数**（不是字符数）：真实坏行常被 NUL 撑大，字符数与字节数差一个量级。
    pub bytes: usize,
    /// 该行前若干字符，控制字符已转义（见 [`line_excerpt`]）。
    pub excerpt: String,
    /// 该行是否为最后一个非空行：末行截断与中间行损坏的处置方式完全不同。
    pub is_last: bool,
}

impl ContentDiagnostic {
    /// 前端载荷（camelCase，与 `SessionContentDiagnostic` 一一对应）。
    ///
    /// 路径按原样下发：它是用户「在文件夹中显示」的目标，任何裁剪或相对化都会让按钮失效。
    /// 三个视图（列表卡 / 组详情 / 同步预览）共用这一份形态，才不会出现同一个诊断在两处
    /// 字段名或层级不同、前端漏接一半的情况。
    pub fn to_payload(&self) -> serde_json::Value {
        serde_json::json!({
            "reason": self.reason,
            "path": self.path.to_string_lossy(),
            "line": self.line,
            "column": self.column,
            "bytes": self.bytes,
            "excerpt": self.excerpt,
            "isLast": self.is_last,
        })
    }
}

/// 一行正文的可安全外发摘要：前 80 个字符，控制字符转义。
///
/// 为什么必须转义：诊断会进日志、剪贴板与用户截图。原样带出用户正文既可能泄露内容，
/// 也会让裸 `0x00`、未闭合的转义序列把日志行截断或把 JSON 打印搞乱。控制字符统一写成
/// `\t` / `\r` / `\n` / `\u{XX}`，肉眼可读且不含任何原始控制字节。
pub(crate) fn line_excerpt(line: &str) -> String {
    /// 足够看清「这一行像什么」（协议字段、语言、开头几个字符），又不会把整段对话带出来。
    const LIMIT: usize = 80;
    let mut out = String::with_capacity(LIMIT + 8);
    let mut truncated = false;
    for (taken, ch) in line.chars().enumerate() {
        if taken >= LIMIT {
            truncated = true;
            break;
        }
        match ch {
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            control if control.is_control() => {
                out.push_str(&format!("\\u{{{:x}}}", control as u32))
            }
            other => out.push(other),
        }
    }
    if truncated {
        out.push('…');
    }
    out
}

/// 原始字节摘要（含空白与换行）。
pub fn full_digest_of(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    to_hex(&hasher.finalize())
}

/// 由有序行摘要推导总摘要（前缀可自洽重算，便于校验基线未被篡改）。
pub fn total_digest_of(line_digests: &[String]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"workbuddy-shift-lines-v1\0");
    hasher.update((line_digests.len() as u64).to_be_bytes());
    for digest in line_digests {
        hasher.update(digest.as_bytes());
        hasher.update([0u8]);
    }
    to_hex(&hasher.finalize())
}

pub(crate) fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// 单行摘要在长度编码后计算：记录分隔无歧义（design §3.1）。
///
/// VS Code 侧把「一条消息」当作一行来复用同一套摘要口径（`vscode_session_link`）。
pub(crate) fn line_digest_of(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut hasher = Sha256::new();
    hasher.update((bytes.len() as u64).to_be_bytes());
    hasher.update(bytes);
    to_hex(&hasher.finalize())
}

/// 逐行校验 JSONL 完整性并按本副本 sessionId 归一。
///
/// - 空正文、空行、非法 JSON 一律返回 Err（design：未知一律 Unknown，不快进）；
/// - 保留记录顺序与重复次数，不按记录 id 去重，不忽略未知字段；
/// - 仅把本副本自己的 sessionId 文本替换为固定标记，其它 sessionId 原样保留
///   （沿用既有复制的引用替换语义）；键序与格式差异因此会成为保守差异。
pub fn normalize_jsonl(text: &str, own_session_id: &str) -> Result<NormalizedContent, String> {
    normalize_jsonl_with_latest(text, own_session_id).map(|(normalized, _)| normalized)
}

/// [`normalize_jsonl`] + 正文里最新一条记录的毫秒时间戳（[`ContentSnapshot::latest_at`]）。
///
/// 两个结果来自**同一趟逐行解析**：归一化本来就要逐行过一遍（摘要与语法校验），顺手记下
/// 最大时间戳不额外增加读取或解析次数。这正是「列表/详情的最近更新」不用再整篇扫第二遍的
/// 原因——真实库里单个会话正文可达数 MB、一次列表装配要读数百份，二次扫描会直接放大首屏
/// 耗时（[`latest_record_timestamp`] 单独调用一次就等于整篇再解析一遍）。
///
/// 时间戳只用于展示口径，不参与内容身份：坏行、缺字段、非正数一律跳过，不让「某一行的时间戳
/// 写坏」升级成整篇内容不可读。
pub fn normalize_jsonl_with_latest(
    text: &str,
    own_session_id: &str,
) -> Result<(NormalizedContent, Option<i64>), String> {
    normalize_jsonl_masking_with_latest(text, own_session_id, &[])
}

/// [`normalize_jsonl_with_latest`] + **同组 id 集合遮蔽**（比较口径，issue #46 / #49）。
///
/// `sibling_ids` 是同一个关联组里**其它成员**的会话 id（调用方自带本副本自己的 id 时重复无害，
/// 内部会去重）。它只影响 `comparable_line_digests`；`line_digests` / `total_digest` 与
/// [`normalize_jsonl_with_latest`] 逐字相同（= 磁盘字节的摘要），写入方、基线、写后核验都不受影响。
///
/// 传空切片等于「没有组上下文」：比较口径退化为改造前的行为（只遮蔽自己的 id），
/// 因此所有既有调用点与既有用例的结果不变。
pub fn normalize_jsonl_masking_with_latest(
    text: &str,
    own_session_id: &str,
    sibling_ids: &[String],
) -> Result<(NormalizedContent, Option<i64>), String> {
    let own_session_id = own_session_id.trim();
    if own_session_id.is_empty() {
        return Err("缺少会话 id，无法读取内容".to_string());
    }
    if text.trim().is_empty() {
        return Err("内容为空".to_string());
    }
    let mask = ComparableMask::of(own_session_id, sibling_ids);
    let runtime = MaskRuntime::new(&mask);

    let mut lines: Vec<&str> = text.split('\n').collect();
    // 末尾换行（含多个）不算记录；中间空行仍视为异常。
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }

    let mut line_digests = Vec::with_capacity(lines.len());
    // A18：比较口径与存储口径相同是常态，先不复制；第一次出现差异时才回填前序行。
    let mut comparable_line_digests: Option<Vec<String>> = None;
    let mut latest_at: Option<i64> = None;
    for (index, raw) in lines.iter().enumerate() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.trim().is_empty() {
            return Err(format!("第 {} 行为空，内容可能不完整", index + 1));
        }
        // 只声明 `timestamp` 一个字段的结构体反序列化：一次解析既完成语法校验，又顺手拿到
        // 时间戳；未知字段由 serde 直接跳过，不必为每行分配整棵 JSON 树（与原先用
        // `IgnoredAny` 省掉建树的理由相同）。接受集合与原先逐字一致：任何合法 JSON 都算合法行。
        if let Some(timestamp) = probe_line_timestamp(line, index + 1, index + 1 == lines.len())? {
            latest_at = Some(latest_at.map_or(timestamp, |previous| previous.max(timestamp)));
        }
        // 一趟扫描同时得到两种口径（见 [`MaskRuntime::forms`]）。
        // 存储口径的摘要照旧；比较口径只在**真的变了**的时候多算一次哈希，没变的行直接
        // 复用存储摘要——列表冷启动的额外开销因此只剩「一次连字符扫描」。
        let forms = runtime.forms(line);
        let digest = line_digest_of(&forms.storage);
        let comparable = match comparable_normalized_line(line) {
            Some(rewritten) => line_digest_of(&runtime.apply(&rewritten)),
            None => match forms.comparable.as_deref() {
                Some(masked) => line_digest_of(masked),
                None => digest.clone(),
            },
        };
        if let Some(existing) = comparable_line_digests.as_mut() {
            existing.push(comparable);
        } else if comparable != digest {
            // 第一次出现差异：把此前「两者相同」的行补齐，再进入双写模式。
            let mut diff = line_digests.clone();
            diff.push(comparable);
            comparable_line_digests = Some(diff);
        }
        line_digests.push(digest);
    }
    let total_digest = total_digest_of(&line_digests);
    Ok((
        NormalizedContent {
            record_count: line_digests.len(),
            line_digests,
            comparable_line_digests,
            total_digest,
        },
        latest_at,
    ))
}

/// 单行的「可用时间戳」：一次结构体解析同时完成语法校验与取时间戳。
///
/// 返回值语义：
/// - `Ok(Some(ts))`：该行合法且带正数毫秒时间戳（口径同 [`record_timestamp_of`]）；
/// - `Ok(None)`：该行合法但没有可用时间戳——缺字段、值为 0 / 负数（1970 不是活动时间）、
///   或「合法 JSON 但不是对象 + 整数 timestamp」（数组、字符串、`timestamp` 是字符串等）。
///   这些形态在改造前都被 `IgnoredAny` 接受，接受集合保持不变；
/// - `Err`：该行确实不是合法 JSON，诊断文案由 [`describe_parse_failure`] 统一产出。
fn probe_line_timestamp(
    line: &str,
    line_no: usize,
    is_last_line: bool,
) -> Result<Option<i64>, String> {
    match serde_json::from_str::<TimestampProbe>(line) {
        Ok(probe) => Ok(probe.timestamp.filter(|value| *value > 0)),
        Err(error) if error.classify() == serde_json::error::Category::Data => {
            // 语法已通过、只是形状不符：按原口径只做一次纯语法校验（失败几乎不可能，
            // 但保守处理，绝不把「形状不符」升级成「坏行」）。
            serde_json::from_str::<serde::de::IgnoredAny>(line)
                .map(|_| None)
                .map_err(|fallback| describe_parse_failure(line, line_no, is_last_line, &fallback))
        }
        // 坏行：用改造前同一个解析器复跑一次，保证「第 N 行的格式无法识别（列号、错误类别
        // …）」逐字不变（前端提示与存量排障脚本按这个骨架匹配）。代价只在坏行上多一次解析，
        // 正常行不会走到这里。
        Err(_) => match serde_json::from_str::<serde::de::IgnoredAny>(line) {
            Ok(_) => Ok(None),
            Err(error) => Err(describe_parse_failure(line, line_no, is_last_line, &error)),
        },
    }
}

/// 归一痕迹的便宜预筛关键字（`INCOMPLETE_META_KEY` 也含它，两个都查只是为了显式）。
const INCOMPLETE_KEYWORD: &str = "incomplete";

/// 判定用的行摘要：把「末条归一签名」改写成确定性形式后再取摘要。
///
/// 命中改写时**只**做三件事：`status` 统一成 `completed`、删掉 `_meta.incompleteNormalized`
/// 留痕、`_meta` 因此变空时整条删掉——时间戳不参与比较，因此不同时间做的归一得到同一个
/// 摘要。不合条件（不是 assistant 消息、没有归一痕迹、解析失败）一律回退到原文：
/// 新的比较口径绝不能把原本可读的内容变成不可读，也不能放宽其它任何差异。
///
/// 遮蔽由 [`MaskRuntime::forms`] 在同一趟扫描里给出（见那里的说明）。
fn comparable_normalized_line(line: &str) -> Option<String> {
    // 先做子串预筛：正文动辄上千行，只有可能带痕迹的行才值得付解析与建树的代价。
    if !line.contains(INCOMPLETE_KEYWORD) && !line.contains(INCOMPLETE_META_KEY) {
        return None;
    }
    let mut record: serde_json::Value = serde_json::from_str(line).ok()?;
    {
        let object = record.as_object_mut()?;
        if object.get("type").and_then(serde_json::Value::as_str) != Some("message") {
            return None;
        }
        if object.get("role").and_then(serde_json::Value::as_str) != Some("assistant") {
            return None;
        }
        let status = object.get("status").and_then(serde_json::Value::as_str);
        let has_marker = object
            .get("_meta")
            .and_then(serde_json::Value::as_object)
            .is_some_and(|meta| meta.contains_key(INCOMPLETE_META_KEY));
        if status != Some("incomplete") && !has_marker {
            return None;
        }
        // 只有这两个取值被归一统一成 `completed`；其它取值（含缺失）一律原样保留。
        let rewrite_status = matches!(status, Some("incomplete") | Some("completed"));
        if rewrite_status {
            object.insert(
                "status".to_string(),
                serde_json::Value::String("completed".to_string()),
            );
        }
        if let Some(meta) = object
            .get_mut("_meta")
            .and_then(serde_json::Value::as_object_mut)
        {
            meta.remove(INCOMPLETE_META_KEY);
        }
        // 空 `_meta` 与「没有 `_meta`」必须等价：否则两侧只差一个空壳就被判成内容不同。
        let empty_meta = object
            .get("_meta")
            .and_then(serde_json::Value::as_object)
            .is_some_and(|meta| meta.is_empty());
        if empty_meta {
            object.remove("_meta");
        }
    }
    // `serde_json::Value` 的对象是 BTreeMap（未开启 `preserve_order`），键序确定，
    // 因此同一份语义内容无论原来的书写顺序如何都得到同一条序列化结果。
    serde_json::to_string(&record).ok()
}

/// 单行解析失败的诊断文案：保留解析器的列号与错误类别，便于定位真实坏行。
///
/// 生产上遇到的两类真实形态（进程被杀留下末行半截、退出时没写换行导致两行粘连）
/// 只看「第 N 行格式无法识别」无法区分，用户也无法判断是不是自己的会话坏了；
/// 因此把「列号、解析器给出的错误类别、该行字节数、是否文件末行」一并带上。
/// 文案骨架（`第 N 行的格式无法识别（…），内容可能不完整`）保持不变：前端提示与
/// 既有排障脚本按这个骨架匹配。
///
/// `is_last_line` 按**归一化口径**判断（末尾空行已被剔除），因此它表达的是
/// 「最后一个非空行」——末行截断与中间行损坏的处置方式完全不同（见
/// [`super::content_repair`]），诊断里必须能区分。
pub(super) fn describe_parse_failure(
    line: &str,
    line_no: usize,
    is_last_line: bool,
    error: &serde_json::Error,
) -> String {
    let tail = if is_last_line {
        "文件末行"
    } else {
        "不是末行"
    };
    format!(
        "第 {line_no} 行的格式无法识别（第 {} 列，{}；该行 {} 字节；{tail}），内容可能不完整",
        error.column(),
        serde_error_detail(error),
        line.len()
    )
}

/// 解析器错误里去掉「 at line L column C」后缀后的正文，即错误类别本身。
///
/// 用 `Display` 而不是 `classify()`：`classify()` 只给出 `syntax` / `eof` 这种粗分类，
/// 而这里需要「EOF while parsing an object」这类能直接指出坏在哪一层的描述
/// （`Display` 的结构是 `<类别> at line <L> column <C>`，行号列号已单独上报）。
fn serde_error_detail(error: &serde_json::Error) -> String {
    let text = error.to_string();
    match text.rfind(" at line ") {
        Some(index) if index > 0 => text[..index].to_string(),
        _ => text,
    }
}

/// 读取正文快照并做完整性校验；读取期间文件被改动时判定为不可验证。
///
/// 只是 [`read_content_snapshot_diag`] 在 `Strict` 策略下的薄包装：130+ 处调用点因此零改动，
/// 行为（含错误文案）逐字不变。
pub fn read_content_snapshot(path: &Path, own_session_id: &str) -> ContentState {
    read_content_snapshot_diag(path, own_session_id, ReadPolicy::Strict).0
}

/// 读取正文快照并做完整性校验，**比较口径带上同组 id 集合**（issue #46 / #49）。
///
/// 与 [`read_content_snapshot`] 的唯一差别是 `comparable_line_digests` 用「自己的 id + 同组
/// 全部成员 id」遮蔽，并对 `$._meta.baggage` 做键值兜底；`line_digests` / `full_digest` 与
/// 不带集合时逐字相同（写路径、基线、写后核验继续用不带集合的入口）。
///
/// `sibling_ids` 为空时行为与 [`read_content_snapshot`] 完全一致。
pub fn read_content_snapshot_masking(
    path: &Path,
    own_session_id: &str,
    sibling_ids: &[String],
) -> ContentState {
    read_content_snapshot_masking_diag(path, own_session_id, sibling_ids, ReadPolicy::Strict).0
}

// ---------------------------------------------------------------------------
// 大文件流式摘要（A7 / D7）
// ---------------------------------------------------------------------------

/// 流式写后校验的起始阈值：≥ 64MB 的正文不再整份读回内存，改成逐行哈希。
///
/// 阈值是**任务卡给定**的：小文件整份读回更快（一次 `read` + 顺序解析），大文件才是内存
/// 问题。开关 [`stream_verify_enabled`] 关闭时任何大小都回到整份读回，行为与 0.9.0 一致。
pub const STREAM_VERIFY_THRESHOLD_BYTES: u64 = 64 * 1024 * 1024;

/// 流式校验开关：`WB_SHIFT_STREAM_VERIFY=0` 关闭（回到整份回读校验），缺省开启。
pub(crate) fn stream_verify_enabled() -> bool {
    !matches!(
        std::env::var("WB_SHIFT_STREAM_VERIFY").as_deref(),
        Ok("0") | Ok("false") | Ok("FALSE")
    )
}

/// 只保留摘要的正文读取结果（不含正文文本）：写后校验与「目标正文是哪一版」分类用。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentDigests {
    pub full_digest: String,
    pub normalized: NormalizedContent,
}

/// 读取正文并只保留摘要；≥ [`STREAM_VERIFY_THRESHOLD_BYTES`] 且开关开启时逐行流式读取。
///
/// 返回的 `ContentState::Ready` 里 `text` 为空（这是刻意的：本入口只服务「要摘要、不要
/// 正文」的调用点，例如写后校验与同步前的目标版本分类）。需要正文的调用方仍必须走
/// [`read_content_snapshot`]。
pub fn read_content_digests(path: &Path, own_session_id: &str) -> ContentState {
    let large = match std::fs::metadata(path) {
        Ok(meta) => meta.len() >= STREAM_VERIFY_THRESHOLD_BYTES,
        Err(error) if error.kind() == ErrorKind::NotFound => return ContentState::Missing,
        Err(error) => {
            return ContentState::Unavailable(format!("内容无法读取：{error}"));
        }
    };
    if large && stream_verify_enabled() {
        return match stream_digests_masking(path, own_session_id, &[]) {
            Ok((digests, latest_at)) => ContentState::Ready(ContentSnapshot {
                text: String::new(),
                full_digest: digests.full_digest,
                normalized: digests.normalized,
                latest_at,
                list_facts: None,
                repairs: RepairSummary::default(),
            }),
            Err(reason) => ContentState::Unavailable(reason),
        };
    }
    match read_content_snapshot(path, own_session_id) {
        ContentState::Ready(mut snapshot) => {
            // 小文件走整份读回；仍然把文本清掉，保证本入口的返回值形状一致。
            snapshot.text = String::new();
            ContentState::Ready(snapshot)
        }
        other => other,
    }
}

/// 单测专用的流式入口（不带同组 id）：`stream_verify.rs` 的 parity 用例仍按旧签名取。
#[cfg(test)]
pub(crate) fn stream_digests(path: &Path, own_session_id: &str) -> Result<ContentDigests, String> {
    stream_digests_masking(path, own_session_id, &[]).map(|(digests, _)| digests)
}

// Q1：大文件流式归一（批量并行 + 单行结果）
// ---------------------------------------------------------------------------
//
// 1.98 GB / 252,219 行的会话在 0.9.0 里要把来源与目标两份正文同时读进内存，再叠加
// 改写后的第三份，16 GB 机器直接分配失败 → `0xc0000409`。这里把「读整份」换成
// 「逐行读、批量算摘要、读完即丢」，内存只与批大小相关；批内按核数并行，避免
// 252k 行 × 逐行 serde 解析的 53 秒串行开销。

/// 一行流式归一化结果：存储口径摘要、比较口径摘要（仅差异行）、可用时间戳。
pub(crate) struct StreamLineFacts {
    storage: String,
    comparable: Option<String>,
    latest: Option<i64>,
}

/// 流式批大小：2048 行 × 约 8 KB ≈ 16 MB。批太小（512KB）时每批只有几十行，
/// `stream_line_facts` 的并行阈值永远达不到，252k 行会退化成串行解析（实测 >2 分钟）。
const STREAM_BATCH_LINES: usize = 2048;
/// 单批正文的字节上限：与行数共同约束，7.8KB/行的大文件一批约 16MB。
const STREAM_BATCH_BYTES: usize = 16 * 1024 * 1024;
/// 批内并行阈值：小批不值得开线程；64 行起才摊得开。
const STREAM_PARALLEL_MIN_LINES: usize = 64;
/// 并行上限：Q1 的耗时主要来自逐行 serde 解析，按核数摊开；再高收益递减。
const STREAM_MAX_WORKERS: usize = 12;

/// 计算一批行的归一化事实；内部按行数切片并行，结果顺序与入参一致。
///
/// 每一片独立构造 `ComparableMask` / `MaskRuntime`：遮蔽运行时不是 `Sync`，也不能
/// 跨线程共享；构造成本只有「把 id 列表编成哈希集合」，相对于解析成本可忽略。
pub(crate) fn stream_line_facts(
    lines: &[(usize, &str, bool)],
    own_session_id: &str,
    sibling_ids: &[String],
) -> Result<Vec<StreamLineFacts>, String> {
    if lines.is_empty() {
        return Ok(Vec::new());
    }
    // 流式复制逐行调用（`lines.len() == 1`）：先走快路径，避免每行都去查一次 CPU 并行度
    // （50 万行的正文会白付 50 万次系统查询）。
    if lines.len() < STREAM_PARALLEL_MIN_LINES {
        return line_facts_chunk(lines, own_session_id, sibling_ids);
    }
    let workers = std::thread::available_parallelism()
        .map(|value| value.get())
        .unwrap_or(1)
        .min(STREAM_MAX_WORKERS);
    if workers <= 1 {
        return line_facts_chunk(lines, own_session_id, sibling_ids);
    }
    let chunk = lines.len().div_ceil(workers).max(1);
    let mut parts: Vec<Result<Vec<StreamLineFacts>, String>> = Vec::new();
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for slice in lines.chunks(chunk) {
            handles.push(scope.spawn(move || line_facts_chunk(slice, own_session_id, sibling_ids)));
        }
        for handle in handles {
            parts.push(
                handle
                    .join()
                    .unwrap_or_else(|_| Err("流式内容校验线程异常退出".to_string())),
            );
        }
    });
    let mut out = Vec::with_capacity(lines.len());
    for part in parts {
        out.extend(part?);
    }
    Ok(out)
}

/// 单片行的归一化：与 [`normalize_jsonl_masking_with_latest`] 的单行逻辑逐字一致。
fn line_facts_chunk(
    lines: &[(usize, &str, bool)],
    own_session_id: &str,
    sibling_ids: &[String],
) -> Result<Vec<StreamLineFacts>, String> {
    let mask = ComparableMask::of(own_session_id, sibling_ids);
    let runtime = MaskRuntime::new(&mask);
    let mut out = Vec::with_capacity(lines.len());
    for (line_no, line, is_last) in lines {
        let timestamp = probe_line_timestamp(line, *line_no, *is_last)?;
        let forms = runtime.forms(line);
        let digest = line_digest_of(&forms.storage);
        let comparable = match comparable_normalized_line(line) {
            Some(rewritten) => Some(line_digest_of(&runtime.apply(&rewritten))),
            None => forms.comparable.as_deref().map(line_digest_of),
        };
        // 比较口径与存储口径相同的行不占额外内存（A18 的同一策略）。
        let comparable = comparable.filter(|value| *value != digest);
        out.push(StreamLineFacts {
            storage: digest,
            comparable,
            latest: timestamp,
        });
    }
    Ok(out)
}

/// 流式归一的累加器：把逐行事实拼成 [`NormalizedContent`]，口径与整篇实现相同。
pub(crate) struct StreamAccumulator {
    line_digests: Vec<String>,
    comparable_line_digests: Option<Vec<String>>,
    latest_at: Option<i64>,
}

impl StreamAccumulator {
    pub(crate) fn new() -> Self {
        Self {
            line_digests: Vec::new(),
            comparable_line_digests: None,
            latest_at: None,
        }
    }

    pub(crate) fn push(&mut self, facts: StreamLineFacts) {
        if let Some(existing) = self.comparable_line_digests.as_mut() {
            existing.push(facts.comparable.unwrap_or_else(|| facts.storage.clone()));
        } else if let Some(comparable) = facts.comparable {
            // 第一次出现差异：把此前「两者相同」的行补齐，再进入双写模式。
            let mut diff = self.line_digests.clone();
            diff.push(comparable);
            self.comparable_line_digests = Some(diff);
        }
        if let Some(timestamp) = facts.latest {
            self.latest_at = Some(
                self.latest_at
                    .map_or(timestamp, |previous| previous.max(timestamp)),
            );
        }
        self.line_digests.push(facts.storage);
    }

    pub(crate) fn finish(self) -> Result<(NormalizedContent, Option<i64>), String> {
        if self.line_digests.is_empty() {
            return Err("内容为空".to_string());
        }
        let total_digest = total_digest_of(&self.line_digests);
        Ok((
            NormalizedContent {
                record_count: self.line_digests.len(),
                line_digests: self.line_digests,
                comparable_line_digests: self.comparable_line_digests,
                total_digest,
            },
            self.latest_at,
        ))
    }
}

/// [`stream_digests`] 的带同组 id 版本：比较口径与 [`normalize_jsonl_masking_with_latest`]
/// 一致（issue #46 / #49），并顺带返回最新记录时间戳。
///
/// 与整篇实现的唯一差别是诊断里的「是否末行」：流式读取在报错时不知道后面还有没有内容，
/// 只有最后一批的最后一行标成末行（与 [`stream_digests`] 的既有行为一致）。
pub(crate) fn stream_digests_masking(
    path: &Path,
    own_session_id: &str,
    sibling_ids: &[String],
) -> Result<(ContentDigests, Option<i64>), String> {
    use std::io::{BufRead, BufReader};

    let own_session_id = own_session_id.trim();
    if own_session_id.is_empty() {
        return Err("缺少会话 id，无法读取内容".to_string());
    }
    note_real_read();
    let file = std::fs::File::open(path).map_err(|error| format!("内容读取失败：{error}"))?;
    let mut reader = BufReader::with_capacity(1024 * 1024, file);
    let mut hasher = Sha256::new();
    let mut accumulator = StreamAccumulator::new();
    // 末尾空行不算记录：先记下「连续空行」的行号，遇到下一条非空行才算中间空行。
    let mut pending_empty_line: Option<usize> = None;
    let mut line_no = 0usize;
    let mut batch: Vec<(usize, String, bool)> = Vec::with_capacity(STREAM_BATCH_LINES);
    let mut batch_bytes = 0usize;
    let mut buf: Vec<u8> = Vec::with_capacity(64 * 1024);
    loop {
        buf.clear();
        let read = reader
            .read_until(b'\n', &mut buf)
            .map_err(|error| format!("内容读取失败：{error}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf);
        line_no += 1;
        let mut bytes = &buf[..];
        if bytes.last() == Some(&b'\n') {
            bytes = &bytes[..bytes.len() - 1];
        }
        // 只有「原始字节为空」的行才是可忽略的末尾空行；`\r` 单独成行在整份读取里会被
        // 剥成空串后判为中间空行，这里必须同口径（parity 用例守着）。
        if bytes.is_empty() {
            pending_empty_line.get_or_insert(line_no);
            continue;
        }
        let raw = std::str::from_utf8(bytes)
            .map_err(|_| format!("第 {line_no} 行不是合法 UTF-8，内容可能不完整"))?;
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.trim().is_empty() {
            return Err(format!("第 {line_no} 行为空，内容可能不完整"));
        }
        if let Some(empty) = pending_empty_line.take() {
            return Err(format!("第 {empty} 行为空，内容可能不完整"));
        }
        batch.push((line_no, line.to_string(), false));
        batch_bytes += line.len();
        if batch.len() >= STREAM_BATCH_LINES || batch_bytes >= STREAM_BATCH_BYTES {
            let refs: Vec<(usize, &str, bool)> = batch
                .iter()
                .map(|(line_no, line, is_last)| (*line_no, line.as_str(), *is_last))
                .collect();
            for facts in stream_line_facts(&refs, own_session_id, sibling_ids)? {
                accumulator.push(facts);
            }
            batch.clear();
            batch_bytes = 0;
        }
    }
    if !batch.is_empty() {
        // 读到 EOF 才知道最后一条非空行：只有它按「末行」描述诊断。
        if let Some(last) = batch.last_mut() {
            last.2 = true;
        }
        let refs: Vec<(usize, &str, bool)> = batch
            .iter()
            .map(|(line_no, line, is_last)| (*line_no, line.as_str(), *is_last))
            .collect();
        for facts in stream_line_facts(&refs, own_session_id, sibling_ids)? {
            accumulator.push(facts);
        }
    }
    let (normalized, latest_at) = accumulator.finish()?;
    Ok((
        ContentDigests {
            full_digest: to_hex(&hasher.finalize()),
            normalized,
        },
        latest_at,
    ))
}

/// 该正文是否走「≥64 MiB 的流式读取」路径。
///
/// 与 [`read_content_digests`] / [`read_content_summary_masking`] 同一阈值与开关口径：
/// 列表、预览等「只要摘要」的调用方据此选择流式入口，避免把 GB 级正文读进内存。
pub fn is_streamed_large(path: &Path) -> bool {
    match std::fs::metadata(path) {
        Ok(meta) => meta.len() >= STREAM_VERIFY_THRESHOLD_BYTES && stream_verify_enabled(),
        Err(_) => false,
    }
}

/// 大文件「只要摘要」的读取入口：≥ [`STREAM_VERIFY_THRESHOLD_BYTES`] 且开关开启时逐行
/// 流式读取，返回的快照 `text` 为空；小文件仍走整份读取，行为与 0.9.0 一致。
///
/// 同步计划、预览与组矩阵只需要摘要与行数，不得为了它们把 GB 级正文留在内存里。
pub(crate) fn read_content_summary_masking(
    path: &Path,
    own_session_id: &str,
    sibling_ids: &[String],
) -> ContentState {
    let large = match std::fs::metadata(path) {
        Ok(meta) => meta.len() >= STREAM_VERIFY_THRESHOLD_BYTES && stream_verify_enabled(),
        Err(error) if error.kind() == ErrorKind::NotFound => return ContentState::Missing,
        Err(error) => {
            return ContentState::Unavailable(format!("内容无法读取：{error}"));
        }
    };
    if large {
        return match stream_digests_masking(path, own_session_id, sibling_ids) {
            Ok((digests, latest_at)) => ContentState::Ready(ContentSnapshot {
                text: String::new(),
                full_digest: digests.full_digest,
                normalized: digests.normalized,
                latest_at,
                list_facts: None,
                repairs: RepairSummary::default(),
            }),
            Err(reason) => ContentState::Unavailable(reason),
        };
    }
    read_content_snapshot_masking(path, own_session_id, sibling_ids)
}

/// 流式复制第一遍的现场判定结果：末条 assistant 行索引（0-based）与记录数。
pub(crate) struct StreamSourceMeta {
    pub last_assistant_line: Option<usize>,
    pub record_count: usize,
}

/// 流式复制第一遍：逐行校验源正文合法性，定位最后一条 assistant 消息行。
///
/// 与 [`stream_digests_masking`] 同一套逐行解析口径；只回传第二遍归一需要的行号与条数，
/// 不把正文读进内存（内存只与一行相关）。任何一行解析失败即按既有口径拒绝。
pub(crate) fn inspect_stream_source(path: &Path) -> Result<StreamSourceMeta, String> {
    use std::io::BufRead;
    let file = std::fs::File::open(path).map_err(|error| format!("内容读取失败：{error}"))?;
    let reader = std::io::BufReader::new(file);
    let mut last_assistant_line: Option<usize> = None;
    let mut record_count = 0usize;
    for (index, line) in reader.lines().enumerate() {
        // 非法 UTF-8 是 `lines()` 的 `InvalidData`：必须报出行号，否则用户只知道「读失败」。
        let raw = match line {
            Ok(raw) => raw,
            Err(error) if error.kind() == ErrorKind::InvalidData => {
                return Err(format!("第 {} 行不是合法 UTF-8，内容可能不完整", index + 1));
            }
            Err(error) => return Err(format!("内容读取失败：{error}")),
        };
        let line = raw.strip_suffix('\r').unwrap_or(&raw);
        if line.trim().is_empty() {
            return Err(format!("第 {} 行为空，内容可能不完整", index + 1));
        }
        probe_line_timestamp(line, index + 1, false)?;
        if is_assistant_message(line) {
            last_assistant_line = Some(index);
        }
        record_count += 1;
    }
    Ok(StreamSourceMeta {
        last_assistant_line,
        record_count,
    })
}

/// 单行的末条 assistant `incomplete` 归一：语义与 [`normalize_last_incomplete`] 相同，
/// 但只作用于传入的这一行，供流式复制第二遍逐行调用。
///
/// 命中条件（类型/角色/状态/字面量均可定位）任一不满足即返回 `None`，原样保留该行。
pub(crate) fn normalize_line_incomplete(line: &str, at: &str, reason: &str) -> Option<String> {
    let record: serde_json::Value = serde_json::from_str(line).ok()?;
    let object = record.as_object()?;
    if object.get("type").and_then(serde_json::Value::as_str) != Some("message") {
        return None;
    }
    if object.get("role").and_then(serde_json::Value::as_str) != Some("assistant") {
        return None;
    }
    if object.get("status").and_then(serde_json::Value::as_str) != Some("incomplete") {
        return None;
    }
    let (status_start, status_end) = top_level_value_span(line, "status")?;
    if &line[status_start..status_end] != INCOMPLETE_STATUS_LITERAL {
        return None;
    }
    let mut patched = String::with_capacity(line.len() + 64);
    patched.push_str(&line[..status_start]);
    patched.push_str(COMPLETED_STATUS_LITERAL);
    patched.push_str(&line[status_end..]);
    let marker = serde_json::json!({"at": at, "reason": reason});
    with_incomplete_meta(&patched, marker)
}

/// 流式读取整份文件的原始字节摘要（不建树、不解析 JSON）：1.98 GB 约 4 秒。
pub(crate) fn hash_file_stream(path: &Path) -> Result<String, String> {
    use std::io::Read;

    let mut file = std::fs::File::open(path).map_err(|error| format!("内容读取失败：{error}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("内容读取失败：{error}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(to_hex(&hasher.finalize()))
}

/// 只对文件前 `len` 字节取原始摘要（append 回滚时核验前缀用）。
pub(crate) fn hash_file_prefix(path: &Path, len: u64) -> Result<String, String> {
    use std::io::{Read, Seek, SeekFrom};

    let mut file = std::fs::File::open(path).map_err(|error| format!("内容读取失败：{error}"))?;
    file.seek(SeekFrom::Start(0))
        .map_err(|error| format!("内容读取失败：{error}"))?;
    let mut hasher = Sha256::new();
    let mut remaining = len;
    let mut buffer = vec![0u8; 1024 * 1024];
    while remaining > 0 {
        let want = remaining.min(buffer.len() as u64) as usize;
        let read = file
            .read(&mut buffer[..want])
            .map_err(|error| format!("内容读取失败：{error}"))?;
        if read == 0 {
            return Err("内容长度不足，无法核验前缀".to_string());
        }
        hasher.update(&buffer[..read]);
        remaining -= read as u64;
    }
    Ok(to_hex(&hasher.finalize()))
}

/// 按策略读取正文快照，并在失败时同时给出可操作诊断。
///
/// 诊断是**旁路**信息：`ContentState` 的取值与文案不因它改变（`Unavailable` 里仍是原来
/// 那句「第 N 行的格式无法识别（…）」）。多出来的只是「文件在哪、哪一行、那一行长什么样」，
/// 用户因此能自己去修文件，而不是拿到一句无从下手的提示。
///
/// 失败时再扫一遍正文取行内容是**冷路径**（只在坏行时发生一次），换来的是不需要在第一趟
/// 逐行解析里携带诊断状态。正文体量（MB 级）在这里可以接受：真正跑这一趟的只有「已经
/// 读不出内容」的那一份，正常会话一次都不会走到。
pub fn read_content_snapshot_diag(
    path: &Path,
    own_session_id: &str,
    policy: ReadPolicy,
) -> (ContentState, Option<ContentDiagnostic>) {
    read_content_snapshot_masking_diag(path, own_session_id, &[], policy)
}

/// [`read_content_snapshot_diag`] + 同组 id 集合（比较口径，见 [`read_content_snapshot_masking`]）。
///
/// 一次读取同时产出「存储口径」与「比较口径」两套摘要，不额外读文件、不额外解析正文：
/// 组矩阵与预览要对上千份正文各算两套口径，多读一遍就会把首屏耗时翻倍。
pub fn read_content_snapshot_masking_diag(
    path: &Path,
    own_session_id: &str,
    sibling_ids: &[String],
    policy: ReadPolicy,
) -> (ContentState, Option<ContentDiagnostic>) {
    // 本入口是「要正文」的写路径读取：必须无条件整份读取（0.9.0 行为），不得按大小
    // 短路成空正文——短路会让复制拿不到正文而必然失败（ISS-01）。只算摘要的调用方
    // 必须走 [`read_content_summary_masking`] / [`read_content_digests`]，不得经本入口。
    note_real_read();
    let before = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == ErrorKind::NotFound => return (ContentState::Missing, None),
        Err(error) => {
            return (
                ContentState::Unavailable(format!("内容无法读取：{error}")),
                None,
            )
        }
    };
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return (ContentState::Missing, None),
        Err(error) => {
            return (
                ContentState::Unavailable(format!("内容读取失败：{error}")),
                None,
            )
        }
    };
    let after = std::fs::metadata(path);
    let changed = match after {
        Ok(meta) => meta.len() != before.len() || meta.modified().ok() != before.modified().ok(),
        Err(_) => true,
    };
    if changed {
        return (
            ContentState::Unavailable("内容在读取过程中发生变化，无法确认完整".to_string()),
            None,
        );
    }
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(_) => {
            return (
                ContentState::Unavailable("内容格式异常，无法读取".to_string()),
                None,
            )
        }
    };
    match snapshot_with_policy(&text, own_session_id, sibling_ids, policy) {
        Ok(snapshot) => (ContentState::Ready(snapshot), None),
        Err(failure) => {
            // 行号映射：合并会减少行数，诊断必须报**磁盘上**的行号（见
            // `merged_line_to_original`）。
            let diagnostic =
                locate_failure(path, &failure.reason, &failure.text).map(|mut diagnostic| {
                    diagnostic.line = super::content_repair::merged_line_to_original(
                        &failure.merged,
                        diagnostic.line,
                    );
                    diagnostic
                });
            (ContentState::Unavailable(failure.reason), diagnostic)
        }
    }
}

/// 一次读取失败的「原因 + 判定它时用的那一版正文」。
///
/// 为什么要带正文：`Lossless` / `AllowDrop` 是在**变换后**的文本上失败的，诊断必须回到
/// 同一版文本上定位坏行，否则行号会对不上用户磁盘上的文件。
struct SnapshotFailure {
    reason: String,
    text: String,
    /// 失败发生在「合并后」的文本上时，合并段的原始行号（用于把行号映射回去）。
    merged: Vec<MergedSpan>,
}

/// 按策略把正文转成快照（纯文本变换，不含 IO）。
fn snapshot_with_policy(
    text: &str,
    own_session_id: &str,
    sibling_ids: &[String],
    policy: ReadPolicy,
) -> Result<ContentSnapshot, SnapshotFailure> {
    // 三档策略共用同一份「严格校验」判定：即使 Lossless / AllowDrop 生效，也只有严格校验
    // 失败时才进入各自的补救路径，正常会话一次都不会多付代价。
    match policy {
        // 严格口径：所有写路径（复制 / 同步）与建立关联都用它。
        ReadPolicy::Strict => snapshot_strict(text, own_session_id, sibling_ids),
        // 无损合并：只用于列表 / 详情展示（见 `content_repair::rejoin_wrapped_lines`）。
        ReadPolicy::Lossless => snapshot_lossless(text, own_session_id, sibling_ids),
        // 有损跳过：只有用户在二次确认里**显式同意**后才传它（见 `snapshot_allow_drop`）。
        ReadPolicy::AllowDrop => snapshot_allow_drop(text, own_session_id, sibling_ids),
    }
}

/// `AllowDrop` 口径：先无损合并，再把**用户确认要跳过**的坏行整行丢弃并逐行记账。
///
/// 顺序不能反：跨行记录本身是「能还原的排版」，先丢掉它等于白丢一条记录。因此
/// 合并优先，只有合并之后仍读不出来的行才进入丢弃分支。
///
/// 产出的快照用**修复后文本**计算 `full_digest` / `normalized`：否则下次同步会把这次
/// 的有损修复误判成「内容变更」，出现假「有分歧」。丢弃明细进 `repairs.dropped`，
/// 报告与操作日志据此写明「已跳过第 N 行（M 字节）」。
fn snapshot_allow_drop(
    text: &str,
    own_session_id: &str,
    sibling_ids: &[String],
) -> Result<ContentSnapshot, SnapshotFailure> {
    let (rejoined, merged) = super::content_repair::rejoin_wrapped_lines(text, own_session_id);
    // 合并就够了的正文不必丢任何行。
    if let Ok(mut snapshot) = snapshot_strict(&rejoined, own_session_id, sibling_ids) {
        snapshot.repairs.merged = merged;
        return Ok(snapshot);
    }
    let repair = super::content_repair::repair_jsonl_for_copy_with(&rejoined, own_session_id, true)
        .map_err(|reason| SnapshotFailure {
            reason,
            text: rejoined.clone(),
            merged: merged.clone(),
        })?;
    let Some(repair) = repair else {
        // 合并后仍不可验证、修复层又给出「无需修复」：两次判断不一致，保守拒绝。
        return Err(SnapshotFailure {
            reason: "内容无法验证，且没有可解释的修复动作".to_string(),
            text: rejoined,
            merged,
        });
    };
    match snapshot_strict(&repair.text, own_session_id, sibling_ids) {
        Ok(mut snapshot) => {
            snapshot.repairs.merged = merged;
            snapshot.repairs.dropped = repair.dropped_lines;
            Ok(snapshot)
        }
        Err(failure) => Err(SnapshotFailure {
            reason: failure.reason,
            text: repair.text,
            merged,
        }),
    }
}
/// `Lossless` 口径：先做跨行合并预扫描，再按严格口径校验合并后的文本。
///
/// 合并是**无损**的：被折叠的几行只把行间换行换成空格，记录内容一个字节不丢；因此
/// 合并成功后产出的快照只多一点「哪里合并过」的记账，内容身份与严格口径完全一致。
fn snapshot_lossless(
    text: &str,
    own_session_id: &str,
    sibling_ids: &[String],
) -> Result<ContentSnapshot, SnapshotFailure> {
    let (rejoined, merged) = super::content_repair::rejoin_wrapped_lines(text, own_session_id);
    if merged.is_empty() {
        // 没有可合并的段：一次多余的字符串拷贝都不做（正常会话必然走这里）。
        return snapshot_strict(text, own_session_id, sibling_ids);
    }
    match snapshot_strict(&rejoined, own_session_id, sibling_ids) {
        Ok(mut snapshot) => {
            snapshot.repairs.merged = merged;
            Ok(snapshot)
        }
        // 合并后仍读不出来：诊断要在合并后的文本上定位（那才是这次解析用的文本），
        // 行号稍后由 `merged_line_to_original` 映射回磁盘上的行。
        Err(failure) => Err(SnapshotFailure {
            reason: failure.reason,
            text: rejoined,
            merged,
        }),
    }
}

/// 严格口径：逐行合法才产出快照（`Strict` 策略的唯一实现，也是所有写路径的口径）。
fn snapshot_strict(
    text: &str,
    own_session_id: &str,
    sibling_ids: &[String],
) -> Result<ContentSnapshot, SnapshotFailure> {
    let full_digest = full_digest_of(text.as_bytes());
    // 归一化与「正文最新时间戳」共用同一趟逐行解析：不为后者再扫一遍正文（见
    // `normalize_jsonl_masking_with_latest` 的文件头说明）。
    match normalize_jsonl_masking_with_latest(text, own_session_id, sibling_ids) {
        Ok((normalized, latest_at)) => Ok(ContentSnapshot {
            text: text.to_string(),
            full_digest,
            normalized,
            latest_at,
            list_facts: None,
            repairs: RepairSummary::default(),
        }),
        Err(reason) => Err(SnapshotFailure {
            reason,
            text: text.to_string(),
            merged: Vec::new(),
        }),
    }
}

/// 在失败文本里定位第一个坏行，拼出诊断；定位不到（不是行级问题）时返回 `None`。
///
/// 判定口径与 [`normalize_jsonl_with_latest`] 逐字对齐：末尾空行不算记录、`\r` 不属于
/// 行内容、空行也算坏行。因此行号与用户用编辑器看到的行号一致。
fn locate_failure(path: &Path, reason: &str, text: &str) -> Option<ContentDiagnostic> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    for (index, raw) in lines.iter().enumerate() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let is_last = index + 1 == lines.len();
        let make = |column: usize| ContentDiagnostic {
            reason: reason.to_string(),
            path: path.to_path_buf(),
            line: index + 1,
            column,
            bytes: line.len(),
            excerpt: line_excerpt(line),
            is_last,
        };
        if line.trim().is_empty() {
            return Some(make(1));
        }
        if let Err(error) = serde_json::from_str::<serde::de::IgnoredAny>(line) {
            return Some(make(error.column()));
        }
    }
    None
}

// ---------------------------------------------------------------------------
// 「最后一条 assistant 消息停在 incomplete」的归一（纯文本变换，不做读写与校验改动）
// ---------------------------------------------------------------------------

/// 把正文里**最后一条 assistant 消息**的 `status` 从 `incomplete` 归一为 `completed`。
///
/// 背景：assistant 消息停在 `status = "incomplete"`（用户中断 / 429 限流 / 500 报错）时，
/// 客户端按**正文**判定「仍在运行」，会把会话永久显示成「思考中」、处理时间一直累加。
/// 复制与同步都在**写正文之前**调用它（写完再改会让行摘要与 `total_digest` 变化，
/// 写后完整性校验必然失败，口径见 `copy/body.rs::write_copy_body`）；`at` 是留痕时间戳，
/// `reason` 写明调用场景（`copy normalize` / `sync normalize`），便于事后追溯来源。
///
/// 命中条件（任一不满足即原样返回 `None`，调用方按原文处理）：
/// - 正文里存在 `type == "message"` 且 `role == "assistant"` 的记录，定位**最后一条**
///   （口径与存量脚本 `fix-incomplete-turns.py` 一致：只看 `role` 会把
///   `{"type":"event","role":"assistant",...}` 之类的非消息记录也当成候选）；
/// - 该记录的 `status` 必须恰好是可识别的 `"incomplete"` 字面量。
///
/// 定位口径是「最后一条 assistant 消息」而不是「最后一条记录」：一轮对话结束后正文
/// 常常还跟着 tool 结果行（`function_call_result` 等），此时客户端仍然会显示「正在执行
/// 工具」，用户看到的还是转圈。这个口径与存量修复脚本
/// `scripts/diagnostics/fix-incomplete-turns.py` 一致，同一批数据两边判断才不会打架。
///
/// 变换只动两处：该行 `status` 的值（`"incomplete"` → `"completed"`）与
/// `_meta.incompleteNormalized` 留痕（插在该行自己的 `}` 前，不是插到文件末尾）。
/// 其余字节一律原样保留——行数、行序、其它行（含其后的 tool 行）全文都不动
/// （摘要按行计算，多余的字节改动都会被当成「内容变了」）。
pub fn normalize_last_incomplete(text: &str, at: &str, reason: &str) -> Option<String> {
    let (start, end) = last_assistant_record_span(text)?;
    let raw = &text[start..end];
    // CRLF 正文很常见：行内容按去 `\r` 的口径解析（与 `normalize_jsonl` 一致），
    // 但这个 `\r` 属于行字节，必须原样补回去，不能悄悄把行尾换行风格改掉。
    let (line, line_ending) = match raw.strip_suffix('\r') {
        Some(line) => (line, "\r"),
        None => (raw, ""),
    };
    let record: serde_json::Value = serde_json::from_str::<serde_json::Value>(line).ok()?;
    let object = record.as_object()?;
    // 防御性复查：定位阶段已按 `type == "message"` + `role == "assistant"` 过滤，
    // 这里再确认一次（宁可不动，也不改错行）。
    if object.get("type").and_then(serde_json::Value::as_str) != Some("message") {
        return None;
    }
    if object.get("role").and_then(serde_json::Value::as_str) != Some("assistant") {
        return None;
    }
    if object.get("status").and_then(serde_json::Value::as_str) != Some("incomplete") {
        return None;
    }
    // 值必须是可定位的字面量 `"incomplete"`：转义等异常写法一律不动（宁可不改）。
    let (status_start, status_end) = top_level_value_span(line, "status")?;
    if &line[status_start..status_end] != INCOMPLETE_STATUS_LITERAL {
        return None;
    }
    let mut patched = String::with_capacity(line.len() + 64);
    patched.push_str(&line[..status_start]);
    patched.push_str(COMPLETED_STATUS_LITERAL);
    patched.push_str(&line[status_end..]);
    let marker = serde_json::json!({"at": at, "reason": reason});
    let patched = with_incomplete_meta(&patched, marker)?;
    let mut out = String::with_capacity(text.len() + patched.len());
    out.push_str(&text[..start]);
    out.push_str(&patched);
    out.push_str(line_ending);
    out.push_str(&text[end..]);
    Some(out)
}

/// `status` 的两个字面量（含引号），供变换时做精确文本替换。
const INCOMPLETE_STATUS_LITERAL: &str = "\"incomplete\"";
const COMPLETED_STATUS_LITERAL: &str = "\"completed\"";

/// 留痕键名：与存量数据修复脚本 `scripts/diagnostics/fix-incomplete-turns.py` 保持一致。
const INCOMPLETE_META_KEY: &str = "incompleteNormalized";

/// 正文里最后一条 assistant 消息记录的字节区间（半开）。末尾换行（含多个）不算记录。
///
/// 逐行向前保留「最后一条命中」，因此尾部跟随的 tool 行不影响定位。
/// 先做 `"assistant"` 子串预筛再做 JSON 解析：正文动辄上千行，只有命中行才值得解析。
fn last_assistant_record_span(text: &str) -> Option<(usize, usize)> {
    let mut offset = 0usize;
    let mut found: Option<(usize, usize)> = None;
    for segment in text.split_inclusive('\n') {
        let start = offset;
        offset += segment.len();
        let body = segment.strip_suffix('\n').unwrap_or(segment);
        let line = body.strip_suffix('\r').unwrap_or(body);
        if line.trim().is_empty() || !line.contains("assistant") {
            continue;
        }
        if is_assistant_message(line) {
            found = Some((start, start + body.len()));
        }
    }
    found
}

/// 该行是否为一条 assistant **消息**记录。
///
/// 口径与存量修复脚本 `scripts/diagnostics/fix-incomplete-turns.py` 对齐：`type == "message"`
/// **且** `role == "assistant"`。只看 `role` 不够——正文里还有 `{"type":"event",
/// "role":"assistant",...}` 这类非消息记录，一旦它排在真正的末条消息之后，只按 role
/// 定位就会改到错误的行（真实数据暂未触发，但口径必须与脚本一致才好对账）。
fn is_assistant_message(line: &str) -> bool {
    let Ok(record) = serde_json::from_str::<serde_json::Value>(line) else {
        return false;
    };
    let field_is = |key: &str, expected: &str| {
        record
            .get(key)
            .and_then(serde_json::Value::as_str)
            .is_some_and(|value| value == expected)
    };
    field_is("type", "message") && field_is("role", "assistant")
}

/// 给单行 JSON 对象的 `_meta` 补一个留痕属性，只重排 `_meta` 这一段。
///
/// 没有任何 `_meta` 时插在顶层闭合花括号之前（单行对象的最后一个 `}` 就是它）。
fn with_incomplete_meta(line: &str, marker: serde_json::Value) -> Option<String> {
    let mut meta = serde_json::Map::new();
    meta.insert(INCOMPLETE_META_KEY.to_string(), marker);
    let payload = serde_json::Value::Object(meta.clone());
    match top_level_value_span(line, "_meta") {
        Some((start, end)) if line[start..end].starts_with('{') => {
            let mut merged = match serde_json::from_str::<serde_json::Value>(&line[start..end]) {
                Ok(serde_json::Value::Object(map)) => map,
                _ => return None,
            };
            for (key, value) in meta {
                merged.insert(key, value);
            }
            let serialized = serde_json::to_string(&serde_json::Value::Object(merged)).ok()?;
            Some(format!("{}{serialized}{}", &line[..start], &line[end..]))
        }
        // `_meta` 不是对象（异常形态）：整段换成只含留痕的对象，保证留痕一定落得下去。
        Some((start, end)) => {
            let serialized = serde_json::to_string(&payload).ok()?;
            Some(format!("{}{serialized}{}", &line[..start], &line[end..]))
        }
        None => {
            let close = line.rfind('}')?;
            let head = line[..close].trim_end();
            let separator = if head.ends_with('{') { "" } else { "," };
            let serialized = serde_json::to_string(&payload).ok()?;
            let mut out = String::with_capacity(line.len() + 64);
            out.push_str(head);
            out.push_str(separator);
            out.push_str("\"_meta\":");
            out.push_str(&serialized);
            // 闭合花括号及其后的空白原样保留。
            out.push_str(&line[close..]);
            Some(out)
        }
    }
}

/// 顶层对象里 `key` 对应值的字节区间（半开）。
///
/// 只按「键 → 值」顺序线性扫描顶层：嵌套对象/数组里的同名键不会被误认。
fn top_level_value_span(line: &str, key: &str) -> Option<(usize, usize)> {
    let bytes = line.as_bytes();
    let mut index = skip_json_ws(bytes, 0);
    if bytes.get(index) != Some(&b'{') {
        return None;
    }
    index += 1;
    loop {
        index = skip_json_ws(bytes, index);
        if index >= bytes.len() {
            return None;
        }
        match bytes[index] {
            b'}' => return None,
            b',' => {
                index += 1;
                continue;
            }
            b'"' => {}
            _ => return None,
        }
        let key_end = scan_json_string_end(bytes, index)?;
        let is_target = &line[index + 1..key_end - 1] == key;
        index = skip_json_ws(bytes, key_end);
        if bytes.get(index) != Some(&b':') {
            return None;
        }
        index = skip_json_ws(bytes, index + 1);
        let value_end = scan_json_value_end(bytes, index)?;
        if is_target {
            return Some((index, value_end));
        }
        index = value_end;
    }
}

fn skip_json_ws(bytes: &[u8], mut index: usize) -> usize {
    while index < bytes.len() && (bytes[index] == b' ' || bytes[index] == b'\t') {
        index += 1;
    }
    index
}

/// `start` 处的 JSON 字符串的结束位置（半开，含结束引号）。
fn scan_json_string_end(bytes: &[u8], start: usize) -> Option<usize> {
    if bytes.get(start) != Some(&b'"') {
        return None;
    }
    let mut index = start + 1;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => index += 2,
            b'"' => return Some(index + 1),
            _ => index += 1,
        }
    }
    None
}

/// `start` 处的 JSON 值的结束位置（半开）：字符串、对象/数组、数字与字面量都覆盖。
fn scan_json_value_end(bytes: &[u8], start: usize) -> Option<usize> {
    if start >= bytes.len() {
        return None;
    }
    match bytes[start] {
        b'"' => scan_json_string_end(bytes, start),
        b'{' | b'[' => {
            let mut depth = 0usize;
            let mut index = start;
            while index < bytes.len() {
                match bytes[index] {
                    b'"' => index = scan_json_string_end(bytes, index)?,
                    b'{' | b'[' => {
                        depth += 1;
                        index += 1;
                    }
                    b'}' | b']' => {
                        depth = depth.saturating_sub(1);
                        index += 1;
                        if depth == 0 {
                            return Some(index);
                        }
                    }
                    _ => index += 1,
                }
            }
            None
        }
        _ => {
            // 数字 / true / false / null：读到第一个分隔符为止。
            let mut index = start;
            while index < bytes.len() && !matches!(bytes[index], b',' | b'}' | b']' | b' ' | b'\t')
            {
                index += 1;
            }
            Some(index)
        }
    }
}

/// `prefix` 是否为 `full` 的有序前缀（用于基线继承校验）。
pub fn is_ordered_prefix(prefix: &[String], full: &[String]) -> bool {
    prefix.len() <= full.len() && full[..prefix.len()] == *prefix
}

/// 严格有序追加：前缀成立且确实更长（design §3.2 的 fastForward 前提之一）。
pub fn is_strict_ordered_extension(prefix: &[String], full: &[String]) -> bool {
    prefix.len() < full.len() && is_ordered_prefix(prefix, full)
}

// ---------------------------------------------------------------------------
// 正文记录的毫秒时间戳（客户端「活跃时间」的来源）
// ---------------------------------------------------------------------------

/// 正文里最新一条记录的毫秒时间戳（每行的 `timestamp` 整数）。
///
/// 只取时间戳、**不参与分歧判定**：判定口径仍是 `line_digests` /
/// `comparable_line_digests`，这里的结果只用于维护 `sessions.last_activity_at`
/// （客户端侧栏展示的「活跃时间」）。因此坏行、空行、缺字段、非整数/非正数一律跳过，
/// 不让「某一行的时间戳写坏了」升级成整篇内容不可读；返回 `None` 表示这篇正文
/// 一个可用时间戳都没有，调用方据此事保持原有行为。
///
/// 「可用」的定义只有一处：正数毫秒。0（1970）与负数都不是真实活动时间——复制与会话
/// 同步两条写路径都从这里取值，口径必须一致，不能一条写 1970、另一条当没有。
///
/// 逐行 `serde_json` 解析而不是先整篇归一：时间戳与内容校验是两条独立的口径，
/// 内容校验失败（`normalize_jsonl` 返回 Err）时这里仍可能拿到时间戳。
pub fn latest_record_timestamp(text: &str) -> Option<i64> {
    let mut latest: Option<i64> = None;
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let Some(timestamp) = record_timestamp_of(line) else {
            continue;
        };
        latest = Some(latest.map_or(timestamp, |previous| previous.max(timestamp)));
    }
    latest
}

/// 单行记录的毫秒时间戳；坏行、空行、缺 `timestamp`、**非正数（0 与负数）**与非整数
/// 一律 `None`。
///
/// 用「只声明一个字段」的结构体反序列化，而不是建 `Value` 树：正文动辄上千行，
/// 未知字段由 serde 直接跳过，不必为每行分配整棵 JSON 树（与 `normalize_jsonl`
/// 用 `IgnoredAny` 省掉建树的理由相同）。
pub fn record_timestamp_of(line: &str) -> Option<i64> {
    // 绝大多数行（工具结果、事件）没有时间戳：先做子串预筛，省掉解析开销。
    if line.trim().is_empty() || !line.contains("timestamp") {
        return None;
    }
    let probe: TimestampProbe = serde_json::from_str(line).ok()?;
    // 只有正数才是真实的活动时间：0 是 1970，不是「刚活跃过」，写进
    // `sessions.last_activity_at` 会让侧栏显示成 1970 年；负数更不可能来自客户端。
    // 这里统一过滤，复制与同步两条写路径因此共用同一套「可用时间」口径
    // （同步侧 `clamp_incoming_activity` 的同名过滤只是防御，不承担判定）。
    probe.timestamp.filter(|value| *value > 0)
}

/// `record_timestamp_of` 的解析目标：只关心 `timestamp` 一个字段。
///
/// `#[serde(default)]` 让缺字段的行（大量旧记录）解析成功并返回 `None`，
/// 而不是把「没有时间戳」当成整行损坏。
#[derive(serde::Deserialize)]
struct TimestampProbe {
    #[serde(default)]
    timestamp: Option<i64>,
}

// ---------------------------------------------------------------------------
// 预览用的内容指纹与进程内缓存（R5-16）
// ---------------------------------------------------------------------------
//
// 背景：切号弹窗打开即逐组预览，而预览原本逐组全量读取双方正文（某账号 106 个组、
// 约 988 MB）。第二次打开同一账号时内容根本没变，却又要重算一遍，用户看到的就是
// 「点切换、还没开始切就很卡」。
//
// 做法：只缓存**摘要指纹**（每条几百字节），正文读完立即丢弃。全库正文 2.28 GB，
// 缓存快照等于把整库正文留在内存里，**明令禁止**；因此这里的类型都没有 `text` 字段，
// 执行路径（真正要落盘的那几条）拿不到正文，也就无法顺手复用预览缓存。

/// 固定上限的进程内缓存：插入序淘汰（超出上限时丢弃最早的一半），不引入 LRU 依赖。
///
/// 只允许放**小值**（摘要指纹、判定标量）。容量按条目数计算，放进正文会让内存随会话
/// 体量线性增长；这条约束由 [`ContentFingerprint`] 与 `sync::preview` 的判定键共同保证。
pub(crate) struct BoundedCache<K, V> {
    inner: Mutex<BoundedCacheInner<K, V>>,
}

struct BoundedCacheInner<K, V> {
    entries: HashMap<K, V>,
    /// 插入顺序（重复写同一个键不会重复登记）。
    order: VecDeque<K>,
    capacity: usize,
}

impl<K: Eq + Hash, V> BoundedCache<K, V> {
    /// `capacity` 至少为 1：淘汰一次至少移除一条，否则永远缩不回去。
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self {
            inner: Mutex::new(BoundedCacheInner {
                entries: HashMap::new(),
                order: VecDeque::new(),
                capacity: capacity.max(1),
            }),
        }
    }

    /// 锁中毒时继续使用现有数据：缓存里只有整条插入的值，没有半写入状态。
    fn lock(&self) -> MutexGuard<'_, BoundedCacheInner<K, V>> {
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// 调整容量：扩容保留全部条目；缩容立即按插入序淘汰到新容量（A12 的「超上限回退固定容量」）。
    pub(crate) fn set_capacity(&self, capacity: usize) {
        let mut inner = self.lock();
        let capacity = capacity.max(1);
        if capacity == inner.capacity {
            return;
        }
        inner.capacity = capacity;
        while inner.entries.len() > capacity {
            match inner.order.pop_front() {
                Some(oldest) => {
                    inner.entries.remove(&oldest);
                }
                None => break,
            }
        }
    }

    /// 当前容量（单测断言动态扩容用）。
    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.lock().capacity
    }
}

impl<K: Eq + Hash + Clone, V: Clone> BoundedCache<K, V> {
    /// 命中返回值副本；未命中返回 `None`。
    pub(crate) fn get(&self, key: &K) -> Option<V> {
        self.lock().entries.get(key).cloned()
    }

    /// 写入并维持上限；超出上限时按插入顺序淘汰最早的一半。
    pub(crate) fn insert(&self, key: K, value: V) {
        let mut inner = self.lock();
        if inner.entries.insert(key.clone(), value).is_none() {
            inner.order.push_back(key);
        }
        let capacity = inner.capacity;
        if inner.entries.len() > capacity {
            let drop_count = (capacity / 2).max(1);
            for _ in 0..drop_count {
                match inner.order.pop_front() {
                    Some(oldest) => {
                        inner.entries.remove(&oldest);
                    }
                    None => break,
                }
            }
        }
    }

    /// 当前条目数（单测断言淘汰行为用）。
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.lock().entries.len()
    }
}

/// 预览判定用的内容指纹：**只有摘要与计数，绝不含正文**。
///
/// `normalized_digest` 按本副本的 `session_id` 归一，因此 `session_id` 是身份的一部分：
/// 缓存键漏掉它，不同成员的归一化摘要就会串味（R5-16 记的最危险错误）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentFingerprint {
    /// 实读字节数（与 [`ContentStamp`] 里的 `len` 应一致；不一致说明读取期间被追加）。
    pub len: u64,
    /// 文件 mtime（纳秒）；探测不到时记 0，此时指纹不参与缓存。
    pub mtime_ns: i128,
    /// 本副本的会话 id（归一化摘要的输入）。
    pub session_id: String,
    /// 原始字节摘要（含空白），与 [`ContentSnapshot::full_digest`] 同口径。
    pub full_digest: String,
    /// 归一化总摘要，与 [`NormalizedContent::total_digest`] 同口径。
    pub normalized_digest: String,
    /// 记录数（非空行数）。
    pub record_count: usize,
}

/// 正文文件的身份（一次 `metadata`）：缓存键的全部要素，**不读正文**。
///
/// `len` 与 `mtime_ns` 任一变化即视为内容已变；不做内容比对兜底——客户端写入必然改变
/// size，而同一 tick 内等长改写且 mtime 不变的概率可以忽略（design R5-16 §2）。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ContentStamp {
    /// 找不到正文文件（`projects/` 下没有对应的 `<sessionId>.jsonl`）。
    Missing,
    /// 文件存在且元数据可读。
    Stamped {
        /// 规范化后的绝对路径：同一文件的不同写法必须落在同一个键上。
        path: PathBuf,
        session_id: String,
        len: u64,
        mtime_ns: i128,
    },
    /// 元数据读不出来（权限 / IO 异常）：没有可靠的失效依据，因此不参与缓存。
    Unavailable(String),
}

/// 指纹口径的正文状态：与 [`ContentState`] 一一对应，但**没有 `text` 字段**。
///
/// 执行路径（复制 / 同步写正文）必须拿正文，因此天然无法复用预览缓存——这是编译期
/// 保证，不是注释约定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FingerprintedContent {
    Missing,
    Ready(ContentFingerprint),
    Unavailable(String),
}

impl FingerprintedContent {
    /// 可验证时的指纹。
    pub fn ready(&self) -> Option<&ContentFingerprint> {
        match self {
            Self::Ready(fingerprint) => Some(fingerprint),
            _ => None,
        }
    }

    /// 记录数（不可验证时为 0，仅用于展示，口径同原先的 `record_count_of`）。
    pub fn record_count(&self) -> usize {
        self.ready()
            .map_or(0, |fingerprint| fingerprint.record_count)
    }

    /// 由一次真实读取结果与读前的身份探测拼出指纹视图（正文不保留）。
    pub fn from_state(state: &ContentState, session_id: &str, stamp: &ContentStamp) -> Self {
        match state {
            ContentState::Missing => Self::Missing,
            ContentState::Unavailable(reason) => Self::Unavailable(reason.clone()),
            ContentState::Ready(snapshot) => {
                Self::Ready(fingerprint_of(stamp, session_id, snapshot))
            }
        }
    }
}

/// 指纹缓存的条目上限。每条几百字节（路径 + 两个 64 字符摘要 + 计数），
/// 1024 条约 0.4 MB，远低于「RSS 增长 < 30 MB」的验收口径。
pub const FINGERPRINT_CACHE_CAPACITY: usize = 1024;

/// 进程内共享的内容指纹缓存（不落盘：缓存与磁盘不一致会导致误判）。
pub struct FingerprintCache {
    entries: BoundedCache<ContentStamp, ContentFingerprint>,
}

impl FingerprintCache {
    pub fn new() -> Self {
        Self {
            entries: BoundedCache::with_capacity(FINGERPRINT_CACHE_CAPACITY),
        }
    }

    /// 命中返回指纹；未命中、`Missing`、`Unavailable` 一律 `None`。
    pub fn lookup(&self, stamp: &ContentStamp) -> Option<ContentFingerprint> {
        self.entries.get(stamp)
    }

    /// 回填指纹。返回是否真的写进了缓存。
    ///
    /// 落缓存前再核一次身份：读取期间被改写的指纹不能挂在旧键上（挂上去就会在下次
    /// 预览把这具「过期摘要」当成最新结果）；`Missing` / `Unavailable` 一律不缓存——
    /// 文件可能马上被创建或修复（design R5-16 §4）。
    pub fn store(&self, stamp: &ContentStamp, fingerprint: ContentFingerprint) -> bool {
        let ContentStamp::Stamped {
            path,
            session_id,
            len,
            mtime_ns,
        } = stamp
        else {
            return false;
        };
        if fingerprint.session_id != *session_id {
            return false;
        }
        let Ok(current) = std::fs::metadata(path) else {
            return false;
        };
        if current.len() != *len || mtime_nanos(&current) != Some(*mtime_ns) {
            return false;
        }
        self.entries.insert(stamp.clone(), fingerprint);
        true
    }
}

impl Default for FingerprintCache {
    fn default() -> Self {
        Self::new()
    }
}

/// 进程内唯一的指纹缓存。预览是顺序执行，单锁的竞争可以忽略。
pub fn fingerprint_cache() -> &'static FingerprintCache {
    static CACHE: OnceLock<FingerprintCache> = OnceLock::new();
    CACHE.get_or_init(FingerprintCache::new)
}

/// 探测正文文件的身份：一次 `metadata`，不读正文。
pub fn stamp_content(path: &Path, own_session_id: &str) -> ContentStamp {
    let meta = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == ErrorKind::NotFound => return ContentStamp::Missing,
        Err(error) => return ContentStamp::Unavailable(format!("内容无法读取：{error}")),
    };
    let Some(mtime_ns) = mtime_nanos(&meta) else {
        // 没有 mtime 就没有失效依据：走非缓存路径（调用方用真实读取兜底）。
        return ContentStamp::Unavailable("无法获取内容的修改时间".to_string());
    };
    ContentStamp::Stamped {
        path: normalize_cache_path(path),
        session_id: own_session_id.trim().to_string(),
        len: meta.len(),
        mtime_ns,
    }
}

/// mtime 的纳秒表示（早于 1970 的时钟用负值表达，仍是可比较、可区分变化的值）。
fn mtime_nanos(meta: &std::fs::Metadata) -> Option<i128> {
    let modified = meta.modified().ok()?;
    Some(match modified.duration_since(std::time::UNIX_EPOCH) {
        Ok(delta) => delta.as_nanos() as i128,
        Err(error) => -(error.duration().as_nanos() as i128),
    })
}

/// 缓存键里的路径统一成规范化的绝对路径；规范化失败时退回原路径（键仍可比）。
fn normalize_cache_path(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// 由读前的身份探测与真实读取结果拼出指纹。
fn fingerprint_of(
    stamp: &ContentStamp,
    own_session_id: &str,
    snapshot: &ContentSnapshot,
) -> ContentFingerprint {
    let mtime_ns = match stamp {
        ContentStamp::Stamped { mtime_ns, .. } => *mtime_ns,
        _ => 0,
    };
    ContentFingerprint {
        // 流式读取的快照不带正文，`text.len()` 恒为 0；字节数必须优先取内容戳上记录的
        // 真实文件长度，否则大文件的指纹会退化成「长度 0」，判定与缓存键都会失真。
        len: match stamp {
            ContentStamp::Stamped { len, .. } => *len,
            _ => snapshot.text.len() as u64,
        },
        mtime_ns,
        session_id: own_session_id.trim().to_string(),
        full_digest: snapshot.full_digest.clone(),
        normalized_digest: snapshot.normalized.total_digest.clone(),
        record_count: snapshot.normalized.record_count,
    }
}

// ---------------------------------------------------------------------------
// 单测用的真实读取计数（仅测试构建存在）
// ---------------------------------------------------------------------------
//
// R5-16 的验收要求「预览命中缓存时不再触发文件读取」。只比对返回值证明不了这件事
// （陈旧判定与新鲜判定的取值可能恰好相同），所以直接在 `read_content_snapshot`
// 入口计数：用例里取「前后差值」即可断言是否真的读了正文。
//
// 用线程局部而不是全局原子：cargo test 每个用例跑在独立线程里，线程局部计数让
// 前后差值不受并行用例干扰。

#[cfg(test)]
thread_local! {
    /// 当前线程累计的真实正文读取次数。
    static REAL_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// 当前线程累计的真实读取次数（仅测试构建存在）。
#[cfg(test)]
pub(crate) fn real_read_count() -> usize {
    REAL_READS.with(std::cell::Cell::get)
}

#[cfg(test)]
fn note_real_read() {
    REAL_READS.with(|count| count.set(count.get() + 1));
}

/// 生产构建：计数不存在，调用点保持零开销。
#[cfg(not(test))]
fn note_real_read() {}

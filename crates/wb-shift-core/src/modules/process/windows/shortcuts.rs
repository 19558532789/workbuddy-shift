//! Windows 快捷方式探测（issue #74 / T11）：从开始菜单与桌面的 `.lnk` 里读出目标路径。
//!
//! **为什么需要**：注册表 `App Paths` / `Uninstall` 只在安装器写好条目时才存在；绿色版、
//! 便携版、以及「安装后把目录改名」的用户机器上，注册表要么没有条目、要么指向旧位置。
//! 这类机器的共同点是**用户从开始菜单或桌面点图标启动**——那份 `.lnk` 里就写着真实路径。
//! 只补这一条来源，就能覆盖「注册表查不到、目录扫描又猜不到自定义目录名」的机型。
//!
//! 解析**不 shell out 到 WScript.Shell**：那需要跑一次 cscript/powershell（几百毫秒、
//! 还会闪窗），而且拿回来的是一行文本。这里直接按 MS-SHLLINK 结构读二进制，
//! 解析逻辑是无 I/O 的纯函数，三平台都能单测。
//!
//! 覆盖的形态（都是真实安装器写得出来的）：
//! - `LinkInfo` 的 `LocalBasePath`（ANSI，旧安装器）与 `LocalBasePathUnicode`
//!   （`HeaderSize >= 0x24` 的新形态）；
//! - `ExtraData` 里的 `EnvironmentVariableDataBlock`（`0xA0000001`）：带 `%ProgramFiles%`
//!   这类变量，需要展开后才可 stat；
//! - `RELATIVE_PATH` + `WORKING_DIR`（少数安装器只写相对路径）。
//!
//! 解析失败（含 `.lnk` 损坏、字段越界、目标不是绝对路径）一律**静默跳过**：探测链上
//! 还有注册表与目录扫描兜底，这里不该把「找不到」升级成错误。

use super::registry::{is_workbuddy_exe_file_name, launcher_from_running_exe, windows_path};
use crate::modules::variant::WbVariant;
use std::path::{Path, PathBuf};

/// Shell Link 二进制头长度（MS-SHLLINK 2.2）。
const HEADER_SIZE: usize = 0x4C;
/// 头里 `LinkFlags` 的偏移。
const LINK_FLAGS_OFFSET: usize = 0x14;
/// `HasLinkTargetIDList`。
const FLAG_ID_LIST: u32 = 0x0000_0001;
/// `HasLinkInfo`。
const FLAG_LINK_INFO: u32 = 0x0000_0002;
/// `HasName`。
const FLAG_NAME: u32 = 0x0000_0004;
/// `HasRelativePath`。
const FLAG_RELATIVE_PATH: u32 = 0x0000_0008;
/// `HasWorkingDir`。
const FLAG_WORKING_DIR: u32 = 0x0000_0010;
/// `IsUnicode`：StringData 按 UTF-16LE 存放。
const FLAG_UNICODE: u32 = 0x0000_0080;
/// `EnvironmentVariableDataBlock` 的签名。
const ENV_BLOCK_SIGNATURE: u32 = 0xA000_0001;
/// 环境变量块里 ANSI 目标字段的长度。
const ENV_BLOCK_ANSI_LEN: usize = 260;
/// 环境变量块里 Unicode 目标字段的长度（字节）。
const ENV_BLOCK_UNICODE_LEN: usize = 520;
/// 探测目录的最大递归深度：开始菜单通常只有 2–3 层，超过 4 层基本是用户的杂物目录。
const MAX_DIR_DEPTH: usize = 4;
/// 单次探测最多检查的 `.lnk` 数量：防止极端机器上翻遍整个开始菜单。
const MAX_SHORTCUTS: usize = 400;

fn u16_at(bytes: &[u8], offset: usize) -> Option<u16> {
    let end = offset.checked_add(2)?;
    let slice = bytes.get(offset..end)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let slice = bytes.get(offset..end)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// 读一段以 `\0` 结尾的 ANSI（单字节）字符串。
///
/// Windows 的 ANSI 是系统代码页（简中为 GBK），这里按 UTF-8 解码并在失败时保留字节
/// 的替换字符：**优先走 Unicode 字段**（现代安装器都写），ANSI 只作兜底；ASCII 路径
/// （`C:\Program Files\...`）在两种编码下完全一致，因此绝大多数机器不受影响。
fn cstr_ansi(bytes: &[u8], offset: usize) -> Option<String> {
    let rest = bytes.get(offset..)?;
    let end = rest
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(rest.len());
    let text = String::from_utf8_lossy(&rest[..end]).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

/// 读一段以 `\0\0` 结尾的 UTF-16LE 字符串（定长字段也走这里）。
fn cstr_wide(bytes: &[u8], offset: usize, byte_len: Option<usize>) -> Option<String> {
    // 定长字段（环境变量块）给长度；`None` 表示「读到 `\0` 为止」，上界就是剩余字节。
    let end = match byte_len {
        Some(len) => offset.checked_add(len)?.min(bytes.len()),
        None => bytes.len(),
    };
    if offset > end {
        return None;
    }
    let rest = bytes.get(offset..end)?;
    let mut units: Vec<u16> = Vec::new();
    let mut cursor = 0usize;
    while cursor + 2 <= rest.len() {
        let unit = u16::from_le_bytes([rest[cursor], rest[cursor + 1]]);
        cursor += 2;
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    let text = String::from_utf16_lossy(&units).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

/// 展开 `%VAR%` 形式的 Windows 环境变量（纯函数，解析器由调用方注入）。
///
/// 认不出（或解析出空值）的变量**原样保留**：宁可让后面的 `is_file()` 失败，也不要把
/// 路径悄悄截断成另一个真实存在的文件（例如 `%ProgramFiles%` 被删成 `\WorkBuddy\…`，
/// 在当前盘根下恰好有个同名目录时就会误判）。
pub(super) fn expand_percent_vars(raw: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('%') else {
            // 单个孤立的 `%`：原样写回，不吞字符。
            out.push_str(&rest[start..]);
            return out;
        };
        let name = &after[..end];
        match lookup(name) {
            Some(value) if !value.trim().is_empty() => out.push_str(value.trim()),
            _ => {
                out.push('%');
                out.push_str(name);
                out.push('%');
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// 拼接 Windows 路径片段：`base` 末尾、`suffix` 开头的分隔符都不重复。
///
/// 单独抽出来是因为 `CommonPathSuffix` 按规范**以 `\` 开头**，而 `Path::join` 在
/// 非 Windows 宿主上不认 `\`，单测会拼出 `C:\Dir\/sub\file.exe`。
pub(super) fn join_windows_path(base: &str, suffix: &str) -> String {
    let base = base.trim();
    let suffix = suffix.trim();
    if suffix.is_empty() {
        return base.to_string();
    }
    if base.is_empty() {
        return suffix.to_string();
    }
    let base_trimmed = base.trim_end_matches(['\\', '/']);
    let suffix_trimmed = suffix.trim_start_matches(['\\', '/']);
    format!("{base_trimmed}\\{suffix_trimmed}")
}

/// 解析结果里的一条候选目标（按可靠度排序，调用方取第一个可用的）。
pub(super) struct ShortcutFields {
    /// `EnvironmentVariableDataBlock` 的 Unicode 目标。
    pub(super) env_unicode: Option<String>,
    /// `EnvironmentVariableDataBlock` 的 ANSI 目标。
    pub(super) env_ansi: Option<String>,
    /// `LinkInfo` 的 Unicode 本地基路径。
    pub(super) local_base_unicode: Option<String>,
    /// `LinkInfo` 的 Unicode 公共路径后缀。
    pub(super) common_suffix_unicode: Option<String>,
    /// `LinkInfo` 的 ANSI 本地基路径。
    pub(super) local_base_ansi: Option<String>,
    /// `LinkInfo` 的 ANSI 公共路径后缀。
    pub(super) common_suffix_ansi: Option<String>,
    /// `WORKING_DIR`。
    pub(super) working_dir: Option<String>,
    /// `RELATIVE_PATH`。
    pub(super) relative_path: Option<String>,
}

/// 按 MS-SHLLINK 结构解析 `.lnk` 的字段。
///
/// 任何越界 / 头部不匹配都返回 `None`（调用方静默跳过）。字段级缺失不是错误：
/// 旧安装器的 `.lnk` 只有 `LinkInfo`，新的可能只有 `ExtraData`。
pub(super) fn parse_shortcut_fields(bytes: &[u8]) -> Option<ShortcutFields> {
    if bytes.len() < HEADER_SIZE {
        return None;
    }
    // HeaderSize 必须正好是本结构的长度：错位说明这不是 .lnk（或被截断）。
    if u32_at(bytes, 0)? as usize != HEADER_SIZE {
        return None;
    }
    let flags = u32_at(bytes, LINK_FLAGS_OFFSET)?;
    let mut cursor = HEADER_SIZE;

    if flags & FLAG_ID_LIST != 0 {
        let id_list_size = u16_at(bytes, cursor)? as usize;
        // IDListSize 含它自己那 2 字节；`0` / `1` 都是破损值。
        if id_list_size < 2 {
            return None;
        }
        cursor = cursor.checked_add(id_list_size)?;
        if cursor > bytes.len() {
            return None;
        }
    }

    let mut fields = ShortcutFields {
        env_unicode: None,
        env_ansi: None,
        local_base_unicode: None,
        common_suffix_unicode: None,
        local_base_ansi: None,
        common_suffix_ansi: None,
        working_dir: None,
        relative_path: None,
    };

    if flags & FLAG_LINK_INFO != 0 {
        let info_start = cursor;
        let info_size = u32_at(bytes, info_start)? as usize;
        if info_size < 0x1C {
            return None;
        }
        let info_end = info_start.checked_add(info_size)?;
        if info_end > bytes.len() {
            return None;
        }
        let info_flags = u32_at(bytes, info_start + 0x04)?;
        // bit0 = VolumeIDAndLocalBasePath：只有置位时 LocalBasePath 才有效。
        if info_flags & 0x01 != 0 {
            let local_off = u32_at(bytes, info_start + 0x0C)? as usize;
            let suffix_off = u32_at(bytes, info_start + 0x14)? as usize;
            if local_off != 0 {
                fields.local_base_ansi = cstr_ansi(bytes, info_start.checked_add(local_off)?);
            }
            if suffix_off != 0 {
                fields.common_suffix_ansi = cstr_ansi(bytes, info_start.checked_add(suffix_off)?);
            }
            // HeaderSize >= 0x24 才有 Unicode 偏移字段（Vista 之后的安装器基本都写）。
            if info_size >= 0x24 {
                let local_u = u32_at(bytes, info_start + 0x18)? as usize;
                let suffix_u = u32_at(bytes, info_start + 0x1C)? as usize;
                if local_u != 0 {
                    fields.local_base_unicode =
                        cstr_wide(bytes, info_start.checked_add(local_u)?, None);
                }
                if suffix_u != 0 {
                    fields.common_suffix_unicode =
                        cstr_wide(bytes, info_start.checked_add(suffix_u)?, None);
                }
            }
        }
        cursor = info_end;
    }

    // StringData：顺序固定，按标志位逐个读，缺一个不影响后面的。
    let unicode_strings = flags & FLAG_UNICODE != 0;
    for (flag, target) in [
        (FLAG_NAME, 0u8),
        (FLAG_RELATIVE_PATH, 1u8),
        (FLAG_WORKING_DIR, 2u8),
    ] {
        if flags & flag == 0 {
            continue;
        }
        let count = u16_at(bytes, cursor)? as usize;
        cursor = cursor.checked_add(2)?;
        let text = if unicode_strings {
            let byte_len = count.checked_mul(2)?;
            let value = cstr_wide(bytes, cursor, Some(byte_len));
            cursor = cursor.checked_add(byte_len)?;
            value
        } else {
            // ANSI StringData 的 `CountCharacters` 不含结尾的 `\0`；`count == 0` 表示空串，
            // 没有可消费的字节。破损文件里找不到 `\0` 时按「到末尾」处理，让这条字段缺失
            // 而不是整条解析失败（后面的候选仍然可用）。
            let value = cstr_ansi(bytes, cursor);
            let consumed = if count == 0 {
                0
            } else {
                match bytes
                    .get(cursor..)
                    .and_then(|rest| rest.iter().position(|b| *b == 0))
                {
                    Some(index) => index + 1,
                    None => bytes.len().saturating_sub(cursor),
                }
            };
            cursor = cursor.checked_add(consumed)?;
            value
        };
        match target {
            1 => fields.relative_path = text,
            2 => fields.working_dir = text,
            _ => {}
        }
        if cursor > bytes.len() {
            return None;
        }
    }

    // ExtraData：块序列，`0x00000000` 结束。
    while cursor + 8 <= bytes.len() {
        let block_size = u32_at(bytes, cursor)? as usize;
        if block_size < 8 {
            break;
        }
        let signature = u32_at(bytes, cursor + 4)?;
        if signature == ENV_BLOCK_SIGNATURE {
            let ansi_start = cursor + 8;
            fields.env_ansi = cstr_ansi(bytes, ansi_start);
            fields.env_unicode = cstr_wide(
                bytes,
                ansi_start + ENV_BLOCK_ANSI_LEN,
                Some(ENV_BLOCK_UNICODE_LEN),
            );
        }
        cursor = match cursor.checked_add(block_size) {
            Some(next) => next,
            None => break,
        };
    }

    Some(fields)
}

/// 把字段整理成**有序**候选路径（靠前的更可信）。
///
/// 顺序的取舍：
/// 1. `EnvironmentVariableDataBlock` 的 Unicode 目标——安装器显式声明的「最终目标」；
/// 2. `LinkInfo` 的 Unicode 基路径（+ 公共后缀）——Vista 起的主路径来源；
/// 3. `LinkInfo` 的 ANSI 基路径（+ 公共后缀）——旧安装器兜底；
/// 4. `WORKING_DIR` + `RELATIVE_PATH`——少数只写相对路径的安装器。
///
/// 只保留**看起来是绝对路径**的候选（盘符或 UNC）：相对路径在这里没法解析，
/// 交给 `is_file()` 只会得到一次 `false`，不如直接丢弃，避免误把工作目录当目标。
pub(super) fn shortcut_candidates(
    fields: &ShortcutFields,
    lookup: impl Fn(&str) -> Option<String>,
) -> Vec<PathBuf> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |value: String| {
        let normalized = value.trim().replace('/', "\\");
        let normalized = normalized.trim();
        if normalized.is_empty() || out.iter().any(|existing| existing == normalized) {
            return;
        }
        if !is_absolute_windows_path(normalized) {
            return;
        }
        out.push(normalized.to_string());
    };

    if let Some(raw) = fields.env_unicode.as_deref() {
        push(expand_percent_vars(raw, &lookup));
    }
    if let Some(raw) = fields.env_ansi.as_deref() {
        push(expand_percent_vars(raw, &lookup));
    }
    if let Some(base) = fields.local_base_unicode.as_deref() {
        if let Some(suffix) = fields.common_suffix_unicode.as_deref() {
            push(join_windows_path(base, suffix));
        }
        push(base.to_string());
    }
    if let Some(base) = fields.local_base_ansi.as_deref() {
        if let Some(suffix) = fields.common_suffix_ansi.as_deref() {
            push(join_windows_path(base, suffix));
        }
        push(base.to_string());
    }
    if let (Some(dir), Some(relative)) = (
        fields.working_dir.as_deref(),
        fields.relative_path.as_deref(),
    ) {
        push(join_windows_path(dir, relative));
    }
    out.into_iter().map(PathBuf::from).collect()
}

/// 盘符绝对路径（`C:\…` / `C:/…`）或 UNC（`\\server\share`）。
pub(super) fn is_absolute_windows_path(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() >= 3 {
        let drive = bytes[0];
        if drive.is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'\\' || bytes[2] == b'/')
        {
            return true;
        }
    }
    value.starts_with("\\\\")
}

/// 解析一个 `.lnk` 的全部候选目标（生产入口：环境变量走本进程）。
pub(super) fn shortcut_candidates_from_bytes(bytes: &[u8]) -> Vec<PathBuf> {
    let Some(fields) = parse_shortcut_fields(bytes) else {
        return Vec::new();
    };
    shortcut_candidates(&fields, |name| std::env::var(name).ok())
}

/// 快捷方式的搜索根目录（纯函数：环境变量值由调用方注入，便于三平台单测）。
///
/// 四类位置都要看：开始菜单（用户 + 公共）与桌面（用户 + 公共）。OneDrive 重定向
/// 过的机器桌面在 `%OneDrive%\Desktop`，不补这一条会漏掉一半用户。
pub(super) fn shortcut_search_dirs(
    appdata: Option<&str>,
    programdata: Option<&str>,
    userprofile: Option<&str>,
    public: Option<&str>,
    onedrive: Option<&str>,
) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut push = |path: PathBuf| {
        if !out.iter().any(|existing| existing == &path) {
            out.push(path);
        }
    };
    let trimmed = |value: Option<&str>| {
        value
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    };
    if let Some(appdata) = trimmed(appdata) {
        push(windows_path(&[
            &appdata,
            "Microsoft",
            "Windows",
            "Start Menu",
            "Programs",
        ]));
    }
    if let Some(programdata) = trimmed(programdata) {
        push(windows_path(&[
            &programdata,
            "Microsoft",
            "Windows",
            "Start Menu",
            "Programs",
        ]));
    }
    if let Some(home) = trimmed(userprofile) {
        push(windows_path(&[&home, "Desktop"]));
    }
    if let Some(public) = trimmed(public) {
        push(windows_path(&[&public, "Desktop"]));
    }
    if let Some(onedrive) = trimmed(onedrive) {
        push(windows_path(&[&onedrive, "Desktop"]));
    }
    out
}

/// 递归收集 `dir` 下的 `.lnk`（深度与总数都有上限）。
fn collect_shortcuts(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > MAX_DIR_DEPTH || out.len() >= MAX_SHORTCUTS {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        // 目录不存在 / 无权限：静默跳过（公共桌面在单用户机器上也常缺）。
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= MAX_SHORTCUTS {
            return;
        }
        let path = entry.path();
        let file_type = match entry.file_type() {
            Ok(value) => value,
            Err(_) => continue,
        };
        if file_type.is_dir() {
            collect_shortcuts(&path, depth + 1, out);
            continue;
        }
        let is_lnk = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"));
        if is_lnk {
            out.push(path);
        }
    }
}

/// 开始菜单 / 桌面快捷方式里指向本档位客户端的 exe（按候选顺序去重）。
///
/// 命中 `versions\<ver>\<Name>-app.exe` 时先映射回启动器 `<root>\<Name>.exe`：
/// 快捷方式可能直接指向版本目录里的运行程序，而缓存必须写启动器（否则绕过版本管理）。
/// 文件不存在的一律丢弃——这里不代表探测失败，只是这条来源没有可用结果。
pub(super) fn windows_shortcut_exe_candidates(variant: WbVariant) -> Vec<PathBuf> {
    let appdata = std::env::var("APPDATA").ok();
    let programdata = std::env::var("PROGRAMDATA").ok();
    let userprofile = std::env::var("USERPROFILE").ok();
    let public = std::env::var("PUBLIC").ok();
    let onedrive = std::env::var("OneDrive").ok();
    let dirs = shortcut_search_dirs(
        appdata.as_deref(),
        programdata.as_deref(),
        userprofile.as_deref(),
        public.as_deref(),
        onedrive.as_deref(),
    );

    let mut shortcuts: Vec<PathBuf> = Vec::new();
    for dir in dirs {
        collect_shortcuts(&dir, 0, &mut shortcuts);
        if shortcuts.len() >= MAX_SHORTCUTS {
            break;
        }
    }

    let mut out: Vec<PathBuf> = Vec::new();
    for shortcut in shortcuts {
        let Ok(bytes) = std::fs::read(&shortcut) else {
            continue;
        };
        for candidate in shortcut_candidates_from_bytes(&bytes) {
            let resolved = launcher_from_running_exe(&candidate).unwrap_or(candidate);
            if !is_workbuddy_exe_file_name(&resolved, variant) {
                continue;
            }
            if !resolved.is_file() {
                continue;
            }
            if !out.iter().any(|existing| existing == &resolved) {
                out.push(resolved);
            }
        }
    }
    out
}

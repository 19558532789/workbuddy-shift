//! 安装路径与注册表探测：候选 exe、注册表 probe 脚本、exe 路径解析与持久化。

use super::parsing::*;
use super::processes::*;
use super::shortcuts::{is_absolute_windows_path, windows_shortcut_exe_candidates};
use super::*;

pub(super) fn windows_path(parts: &[&str]) -> PathBuf {
    PathBuf::from(parts.join("\\"))
}

/// 环境变量默认目录 + 盘符扫描候选（不访问文件系统，便于非 Windows 单测）。
pub(super) fn windows_fallback_exe_candidates(
    local_appdata: Option<&str>,
    program_files: Option<&str>,
    program_files_x86: Option<&str>,
    username: Option<&str>,
    drives: &[char],
    variant: WbVariant,
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut push = |p: PathBuf| {
        if !out.iter().any(|e| e == &p) {
            out.push(p);
        }
    };
    let mut push_win_dir = |parts: &[&str]| {
        for exe in windows_exe_names(variant) {
            let mut wb = parts.to_vec();
            wb.push(&exe);
            push(windows_path(&wb));
        }
    };

    if let Some(local) = local_appdata.map(str::trim).filter(|s| !s.is_empty()) {
        for dir in variant.windows_image_names() {
            push_win_dir(&[local, "Programs", dir]);
        }
    }
    if let Some(pf) = program_files.map(str::trim).filter(|s| !s.is_empty()) {
        for dir in variant.windows_image_names() {
            push_win_dir(&[pf, dir]);
        }
    }
    if let Some(pf86) = program_files_x86.map(str::trim).filter(|s| !s.is_empty()) {
        for dir in variant.windows_image_names() {
            push_win_dir(&[pf86, dir]);
        }
    }

    let user = username.map(str::trim).filter(|s| !s.is_empty());
    for drive in drives {
        let letter = drive.to_ascii_uppercase();
        if !letter.is_ascii_alphabetic() {
            continue;
        }
        let root = format!("{letter}:");
        if let Some(user) = user {
            for dir in variant.windows_image_names() {
                push_win_dir(&[&root, "Users", user, "AppData", "Local", "Programs", dir]);
            }
        }
        for dir in variant.windows_image_names() {
            push_win_dir(&[&root, "Program Files", dir]);
        }
        // 便携版 / 自定义安装目录：常见做法是直接放在盘根（如 `D:\WorkBuddy\WorkBuddy.exe`），
        // 既不在 Program Files 也不在 LOCALAPPDATA。不覆盖这类布局时，按进程路径取不到
        // （例如客户端以管理员身份运行、当前进程读不到它的 Path）就彻底找不到 exe。
        for dir in variant.windows_image_names() {
            push_win_dir(&[&root, dir]);
        }
    }
    out
}

/// 路径最后一段必须是本档位的 WorkBuddy 映像名（忽略 .exe）。
pub(super) fn is_workbuddy_exe_file_name(path: &Path, variant: WbVariant) -> bool {
    let owned = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| image_name_from_path_str(&path.to_string_lossy()).to_string());
    is_workbuddy_image_name(&owned, variant)
}

/// 卸载项 `InstallLocation`（安装目录）→ 候选 exe 路径（纯函数，issue #74 / T11）。
///
/// 为什么不直接让 PowerShell 拼：`InstallLocation` 是**目录**，拼装规则必须和缓存校验
/// 用同一份映像名（`WorkBuddy` / `WorkBuddyAI`），且要能单测「带引号 / 带尾分隔符 /
/// 相对路径 / 空值」这些真实脏数据。脚本只负责把目录原样打印出来（`IL|` 前缀），
/// 拼装留在这里。
///
/// 只接受**绝对路径**：注册表里偶尔会写相对路径（安装器缺陷），拼出来的东西在当前
/// 工作目录下可能正好存在同名目录，那不是用户装的客户端。
pub(super) fn install_location_exe_candidates(location: &str, variant: WbVariant) -> Vec<PathBuf> {
    let raw = location.trim().trim_matches('"').trim();
    if raw.is_empty() || !is_absolute_windows_path(raw) {
        return Vec::new();
    }
    let base = raw.trim_end_matches(['\\', '/']);
    if base.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<PathBuf> = Vec::new();
    for name in windows_exe_names(variant) {
        let candidate = PathBuf::from(format!("{base}\\{}", name.trim()));
        if !out.iter().any(|existing| existing == &candidate) {
            out.push(candidate);
        }
    }
    out
}

#[cfg(target_os = "windows")]
pub(super) fn is_existing_workbuddy_exe(path: &Path, variant: WbVariant) -> bool {
    path.is_file() && is_workbuddy_exe_file_name(path, variant)
}

/// 把「版本目录里的运行程序」映射回启动器：`<root>\versions\<ver>\<Name>-app.exe`
/// → `<root>\<Name>.exe`（启动器存在才返回）。
///
/// 只映射 `-app` 后缀的精确形态，且**要求中间目录就叫 `versions`**：
/// - 非 `versions` 布局（例如 `D:\WorkBuddy\WorkBuddy-app.exe`）返回 `None`；
/// - 启动器文件缺失也返回 `None`（调用方据此回退到缓存 / 注册表 / 兜底候选，
///   绝不能把 `-app.exe` 当安装路径缓存下来）。
///
/// 纯字符串切分（同时接受 `\` 与 `/`），不依赖 `Path::file_name`——后者在非 Windows
/// 宿主上不会按 `\` 切分，单测需要三平台都能跑；存在性检查才是唯一 I/O。
pub(crate) fn launcher_from_running_exe(path: &Path) -> Option<PathBuf> {
    let raw = path.to_string_lossy();
    let sep = if raw.contains('\\') { '\\' } else { '/' };
    let parts: Vec<&str> = raw.split(['\\', '/']).collect();
    // 至少要到 `<root 段…>\versions\<ver>\<file>`：file / ver / versions 占最后三节。
    if parts.len() < 4 {
        return None;
    }
    let file = *parts.last()?;
    let stem = image_stem(file);
    let base = strip_app_suffix(stem)?;
    if base.is_empty() {
        return None;
    }
    // `versions` 是**文件往上第三节**（倒数第二是版本号目录）。
    if !parts[parts.len() - 3].eq_ignore_ascii_case("versions") {
        return None;
    }
    let root = parts[..parts.len() - 3].join(&sep.to_string());
    if root.is_empty() {
        return None;
    }
    let launcher = PathBuf::from(format!("{root}{sep}{base}.exe"));
    if launcher.is_file() {
        Some(launcher)
    } else {
        None
    }
}

/// 去掉精确的 `-app` 后缀（大小写不敏感），其余一律不动。
///
/// 只匹配后缀，所以 `workbuddy-cu` / `workbuddy-cua` / `WorkBuddyAI` 都不会被改写。
/// 用 `get(cut..)` 定位而不是字节切片：文件名可能含多字节字符，`-4` 处的字节切片
/// 若落在字符中间会 panic（零 panic 约束）。
fn strip_app_suffix(stem: &str) -> Option<&str> {
    const SUFFIX: &str = "-app";
    let cut = stem.len().checked_sub(SUFFIX.len())?;
    if cut == 0 {
        return None;
    }
    let tail = stem.get(cut..)?;
    if tail.eq_ignore_ascii_case(SUFFIX) {
        stem.get(..cut)
    } else {
        None
    }
}

/// 注册表测试写入的目录名前缀（`workbuddy-shift-registry-probe-<tag>-<pid>`）。
#[cfg(test)]
const REGISTRY_PROBE_PREFIX: &str = "workbuddy-shift-registry-probe-";

/// 某个注册表默认值是否是**上一轮测试遗留**的假路径。
///
/// 判据必须同时成立：① 路径前缀在系统 TEMP 下；② 路径含
/// [`REGISTRY_PROBE_PREFIX`]。只看前缀不够（真实安装也可能在自定义目录），
/// 只看前缀包含也不够（`D:\Temp\…` 这类非系统 TEMP 目录不能算）。
/// 路径比较按 Windows 语义归一：`/` → `\`、忽略大小写、去首尾引号与空白。
#[cfg(test)]
pub(super) fn is_probe_leftover(value: &str) -> bool {
    is_probe_leftover_at(value, &std::env::temp_dir())
}

/// [`is_probe_leftover`] 的可注入版本（TEMP 目录由调用方给，单测才能三平台确定）。
#[cfg(test)]
pub(super) fn is_probe_leftover_at(value: &str, temp_dir: &Path) -> bool {
    let value = value.trim().trim_matches('"').trim();
    if value.is_empty() {
        return false;
    }
    let normalized = value.replace('/', "\\").to_ascii_lowercase();
    if !normalized.contains(REGISTRY_PROBE_PREFIX) {
        return false;
    }
    let temp = temp_dir
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    let temp = temp.trim_end_matches('\\');
    if temp.is_empty() {
        return false;
    }
    normalized == temp || normalized.starts_with(&format!("{temp}\\"))
}

/// 清理 App Paths 合成项时该拿「原默认值」怎么办。
#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(super) enum AppPathsCleanup {
    /// 直接删键，不写回。
    DeleteKey,
    /// 写回真实原默认值（本机真装了客户端时不能把用户的键删掉）。
    Restore(String),
}

/// 纯决策：`prev` 为 `None`（原本没有值）或 [`is_probe_leftover`] 命中的残留时只删键。
///
/// 把残留写回去等于把一轮测试的垃圾永久传给下一轮——本机
/// `App Paths\WorkBuddy.exe` 的 TEMP 假路径就是这样被传了好几轮。
#[cfg(test)]
pub(super) fn app_paths_cleanup_action(prev: Option<&str>) -> AppPathsCleanup {
    match prev.map(str::trim).filter(|value| !value.is_empty()) {
        Some(value) if !is_probe_leftover(value) => AppPathsCleanup::Restore(value.to_string()),
        _ => AppPathsCleanup::DeleteKey,
    }
}

/// 记住已存在的 exe；缓存已是同一路径则不重复写。
#[cfg(target_os = "windows")]
pub(crate) fn persist_workbuddy_exe(path: &Path, variant: WbVariant) {
    if !is_existing_workbuddy_exe(path, variant) {
        return;
    }
    if config::load_workbuddy_exe_cache(variant).as_deref() == Some(path) {
        return;
    }
    let _ = config::save_workbuddy_exe_cache(variant, path);
}

/// 注册表探测脚本模板：`__APP_EXE_NAMES__` 替换为 `'X.exe','Y.exe'`，
/// `__DISPLAY_MATCH__` 替换为本档位映像名正则（Uninstall 项过滤）。
pub(super) const WINDOWS_REGISTRY_PROBE_TEMPLATE: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
$out = @()
$appNames = @(__APP_EXE_NAMES__)
$appHives = @(
  'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths',
  'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths',
  'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths'
)
foreach ($hive in $appHives) {
  foreach ($n in $appNames) {
    $key = Join-Path $hive $n
    $props = Get-ItemProperty -LiteralPath $key
    if ($props) {
      $def = $props.'(default)'
      if ($def) { $out += [string]$def }
      if ($props.Path) { $out += [string](Join-Path $props.Path $n) }
    }
  }
}
$unHives = @(
  'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall',
  'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall',
  'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall'
)
foreach ($hive in $unHives) {
  Get-ChildItem -LiteralPath $hive | ForEach-Object {
    $dn = $_.GetValue('DisplayName')
    if (-not $dn) { return }
    $dnl = [string]$dn
    if ($dnl -match 'workbuddy-shift|workbuddy-shift-desktop') { return }
    if ($dnl -notmatch '__DISPLAY_MATCH__') { return }
    $icon = $_.GetValue('DisplayIcon')
    if ($icon) { $out += [string]$icon }
    $loc = $_.GetValue('InstallLocation')
    if ($loc) {
      # 只打印目录本身（`IL|` 前缀），拼 `<dir>\<Name>.exe` 交给 Rust 侧纯函数：
      # 拼装规则必须与缓存校验共用同一份映像名，写在脚本里就没法单测脏数据。
      $out += ('IL|' + [string]$loc)
    }
  }
}
$out | ForEach-Object { $_ }
"#;

/// 注册表探测脚本（App Paths + Uninstall，含 WOW6432Node）。
/// 按档位替换映像名与 DisplayName 匹配模式，避免跨档位互相发现。
pub(super) fn windows_registry_probe_script(variant: WbVariant) -> String {
    let quoted_exes: Vec<String> = windows_exe_names(variant)
        .iter()
        .map(|name| format!("'{name}'"))
        .collect();
    let app_names = quoted_exes.join(",");
    let display_match = variant.windows_image_names().join("|");
    WINDOWS_REGISTRY_PROBE_TEMPLATE
        .replace("__APP_EXE_NAMES__", &app_names)
        .replace("__DISPLAY_MATCH__", &display_match)
}

#[cfg(target_os = "windows")]
pub(super) fn windows_registry_exe_candidates(variant: WbVariant) -> Vec<PathBuf> {
    let Some(stdout) = ps_output(&windows_registry_probe_script(variant), 8) else {
        return Vec::new();
    };
    parse_windows_registry_path_lines(&stdout, variant)
}

/// 这条命中来自探测链的哪一级（`client_paths` 接口原样回给前端展示）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientPathSource {
    /// 用户在设置页手动指定（且通过校验）。
    Manual,
    /// 运行中进程的可执行文件路径。
    Process,
    /// 上次成功解析到的缓存。
    Cache,
    /// 注册表（App Paths / Uninstall 的 DisplayIcon 或 InstallLocation）。
    Registry,
    /// 开始菜单 / 桌面的 `.lnk`。
    Shortcut,
    /// LOCALAPPDATA / Program Files / 各盘符常见目录扫描。
    Scan,
    /// 由客户端自己的模块解析（macOS `.app`、IDE 两档位、Linux）。
    Auto,
}

impl ClientPathSource {
    /// 稳定状态码（前端据此显示「来源：快捷方式」这类标签）。
    pub fn code(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Process => "process",
            Self::Cache => "cache",
            Self::Registry => "registry",
            Self::Shortcut => "shortcut",
            Self::Scan => "scan",
            Self::Auto => "auto",
        }
    }
}

/// Windows：动态查找 WorkBuddy 可执行文件路径。
///
/// 顺序：**手动指定** → 运行中进程 Path → 上次成功路径缓存 → 注册表 App Paths / Uninstall
/// （含 WOW6432Node、DisplayIcon、InstallLocation）→ 开始菜单 / 桌面快捷方式
/// → LOCALAPPDATA/Program Files 与各盘符常见目录。
/// 命中且文件存在则写入缓存；缓存指向丢失文件则丢弃。
///
/// **手动指定为什么排第一**（issue #74 / T12）：它是用户**明确指认**的路径，比任何
/// 猜测都权威；只有它失效（文件已删除）时才静默回退到后面几级，让「客户端被卸载」
/// 不会把整个流程卡死。
///
/// **快捷方式为什么排在注册表之后、目录扫描之前**：它比目录扫描可靠（用户点过的图标
/// 就是真实路径），但注册表条目更权威（安装器自己写的）；两者都拿不到时，目录扫描只能
/// 靠「常见目录名」猜。新增来源全部**静默跳过失败**，既有四级顺序的结果不变。
#[cfg(target_os = "windows")]
pub fn windows_workbuddy_exe_path_with_source(
    variant: WbVariant,
) -> Option<(PathBuf, ClientPathSource)> {
    if let Some(manual) = config::manual_workbuddy_path(variant) {
        persist_workbuddy_exe(&manual, variant);
        return Some((manual, ClientPathSource::Manual));
    }

    // 失败负缓存（issue #73 / T14）：窗口内直接回答「没找到」，不起 PowerShell、
    // 不扫盘。手动指定在上面已经处理过——它是一次 stat，不受窗口限制（用户刚指认的
    // 路径必须立刻生效，`client_paths::set_client_path` 也依赖这一点）。
    if probe_cache::failure_window_active_for(variant) {
        return None;
    }

    let found = windows_workbuddy_probe_chain(variant);
    match found {
        Some(hit) => {
            // 探测成功就清掉失败时间戳：留着它只会让下一次「刚失败过」的判断被旧记录污染。
            probe_cache::clear_probe_failure(variant);
            Some(hit)
        }
        None => {
            probe_cache::record_probe_failure(variant);
            None
        }
    }
}

/// 完整探测链：运行中进程 → 缓存 → 注册表 → 快捷方式 → 常见目录扫描。
///
/// 与 [`windows_workbuddy_exe_path_with_source`] 拆开是 T14 的要求：入口负责手动指定与
/// 失败负缓存，这里只回答「探测本身找到了什么」，两者的日志/落盘副作用互不牵连。
#[cfg(target_os = "windows")]
fn windows_workbuddy_probe_chain(variant: WbVariant) -> Option<(PathBuf, ClientPathSource)> {
    if let Some(p) = windows_running_workbuddy_exe(variant) {
        persist_workbuddy_exe(&p, variant);
        return Some((p, ClientPathSource::Process));
    }

    if let Some(cached) = config::load_workbuddy_exe_cache(variant) {
        if is_existing_workbuddy_exe(&cached, variant) {
            return Some((cached, ClientPathSource::Cache));
        }
        config::clear_workbuddy_exe_cache(variant);
    }

    for p in windows_registry_exe_candidates(variant) {
        if is_existing_workbuddy_exe(&p, variant) {
            persist_workbuddy_exe(&p, variant);
            return Some((p, ClientPathSource::Registry));
        }
    }

    // 开始菜单 / 桌面快捷方式：注册表没有条目的绿色版、便携版机器靠这一档。
    for p in windows_shortcut_exe_candidates(variant) {
        if is_existing_workbuddy_exe(&p, variant) {
            persist_workbuddy_exe(&p, variant);
            return Some((p, ClientPathSource::Shortcut));
        }
    }

    let local = std::env::var("LOCALAPPDATA").ok();
    let pf = std::env::var("PROGRAMFILES").ok();
    let pf86 = std::env::var("PROGRAMFILES(X86)").ok();
    let user = std::env::var("USERNAME").ok();
    let drives = existing_windows_drives();
    let candidates = windows_fallback_exe_candidates(
        local.as_deref(),
        pf.as_deref(),
        pf86.as_deref(),
        user.as_deref(),
        &drives,
        variant,
    );
    for p in candidates {
        if is_existing_workbuddy_exe(&p, variant) {
            persist_workbuddy_exe(&p, variant);
            return Some((p, ClientPathSource::Scan));
        }
    }
    None
}

/// 只读缓存的应用路径：**不触发任何探测**（状态接口每几秒调用一次）。
///
/// 顺序：手动指定（校验通过，见 `config::manual_workbuddy_path`）→ 上次成功路径缓存。
/// 两处都只做 `stat`，毫秒级；都没有就返回 `None`——状态接口据此报 `appPath: ""`，
/// 由 `installed` 与「点击重新检测」补齐，不在这里偷偷起 PowerShell。
#[cfg(target_os = "windows")]
pub fn windows_cached_workbuddy_app_path(variant: WbVariant) -> Option<PathBuf> {
    if let Some(manual) = config::manual_workbuddy_path(variant) {
        return Some(manual);
    }
    config::load_workbuddy_exe_cache(variant)
        .filter(|cached| is_existing_workbuddy_exe(cached, variant))
}

/// 默认安装路径是否存在（`stat` 一次，毫秒级）。
#[cfg(target_os = "windows")]
pub fn windows_default_app_path_installed(variant: WbVariant) -> bool {
    windows_default_app_path(variant).is_file()
}

/// 只要路径、不要来源的旧入口（账号页 / 切号 / 启动都走它）。
#[cfg(target_os = "windows")]
pub fn windows_workbuddy_exe_path(variant: WbVariant) -> Option<PathBuf> {
    windows_workbuddy_exe_path_with_source(variant).map(|(path, _)| path)
}

/// Windows 默认安装路径（探测全失败时的回落，供启动失败文案写出尝试路径）。
#[cfg(target_os = "windows")]
pub fn windows_default_app_path(variant: WbVariant) -> PathBuf {
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let dir = variant.windows_image_names()[0];
    windows_path(&[&local, "Programs", dir, &format!("{dir}.exe")])
}

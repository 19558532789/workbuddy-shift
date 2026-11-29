//! 安装路径与注册表探测：候选 exe、注册表 probe 脚本、exe 路径解析与持久化。

use super::parsing::*;
use super::processes::*;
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
      foreach ($e in @(__APP_EXE_NAMES__)) { $out += [string](Join-Path $loc $e) }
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

/// Windows：动态查找 WorkBuddy 可执行文件路径。
///
/// 顺序：运行中进程 Path → 上次成功路径缓存 → 注册表 App Paths / Uninstall
/// （含 WOW6432Node、DisplayIcon）→ LOCALAPPDATA/Program Files 与各盘符常见目录。
/// 命中且文件存在则写入缓存；缓存指向丢失文件则丢弃。
#[cfg(target_os = "windows")]
pub fn windows_workbuddy_exe_path(variant: WbVariant) -> Option<PathBuf> {
    if let Some(p) = windows_running_workbuddy_exe(variant) {
        persist_workbuddy_exe(&p, variant);
        return Some(p);
    }

    if let Some(cached) = config::load_workbuddy_exe_cache(variant) {
        if is_existing_workbuddy_exe(&cached, variant) {
            return Some(cached);
        }
        config::clear_workbuddy_exe_cache(variant);
    }

    for p in windows_registry_exe_candidates(variant) {
        if is_existing_workbuddy_exe(&p, variant) {
            persist_workbuddy_exe(&p, variant);
            return Some(p);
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
            return Some(p);
        }
    }
    None
}

/// Windows 默认安装路径（探测全失败时的回落，供启动失败文案写出尝试路径）。
#[cfg(target_os = "windows")]
pub fn windows_default_app_path(variant: WbVariant) -> PathBuf {
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let dir = variant.windows_image_names()[0];
    windows_path(&[&local, "Programs", dir, &format!("{dir}.exe")])
}

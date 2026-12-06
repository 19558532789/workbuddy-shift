//! WebView2 启动参数（D2）：把 `--disable-gpu` 透传给 WebView2。
//!
//! 从 `lib.rs` 拆出：这段是独立的进程环境处理，和窗口/命令装配无关，留在入口文件里
//! 只会把 `lib.rs` 顶过 500 行阈值。

/// 把 `--disable-gpu` 合并进 WebView2 的启动参数。
///
/// 白屏/花屏的常见兜底是禁用 GPU 加速。支持两条入口：
/// - 应用参数 `--disable-gpu`（快捷方式里加即可）；
/// - 直接设置 `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--disable-gpu`（WebView2 自己认）。
///
/// 本函数只负责第一条：**默认行为不变**（没有参数就一个字节都不改），也不做常驻 UI
/// 开关。返回合并后的值；`None` = 不需要改动。
///
/// 只有 Windows 的生产路径与跨平台单测会用到；其它平台编译 lib 时整段省略，
/// 否则 macOS 的 `-D dead-code` 会把「仅 Windows 调用」判成死代码。
#[cfg(any(target_os = "windows", test))]
fn merged_webview_args(
    existing: Option<&str>,
    args: impl IntoIterator<Item = String>,
) -> Option<String> {
    let wants = args
        .into_iter()
        .any(|arg| arg == "--disable-gpu" || arg == "--disable_gpu");
    if !wants {
        return None;
    }
    let existing = existing.unwrap_or("").trim();
    if existing
        .split_whitespace()
        .any(|flag| flag == "--disable-gpu")
    {
        return None;
    }
    Some(if existing.is_empty() {
        "--disable-gpu".to_string()
    } else {
        format!("{existing} --disable-gpu")
    })
}

/// 在创建任何 WebView 之前调用：把 `--disable-gpu` 透传给 WebView2。
pub(crate) fn apply_disable_gpu_flag() {
    #[cfg(target_os = "windows")]
    {
        let existing = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").ok();
        if let Some(merged) = merged_webview_args(existing.as_deref(), std::env::args()) {
            std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", merged);
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        // 其它平台没有 WebView2；参数本身由系统/WebKit 处理，这里不改任何环境。
    }
}

#[cfg(test)]
mod tests {
    use super::merged_webview_args;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn default_start_does_not_touch_webview_arguments() {
        assert_eq!(merged_webview_args(Some("--foo"), args(&[])), None);
        assert_eq!(merged_webview_args(None, args(&["--hidden"])), None);
    }

    #[test]
    fn disable_gpu_appends_to_existing_arguments_once() {
        assert_eq!(
            merged_webview_args(None, args(&["app.exe", "--disable-gpu"])),
            Some("--disable-gpu".to_string())
        );
        assert_eq!(
            merged_webview_args(Some("--foo --bar"), args(&["--disable-gpu"])),
            Some("--foo --bar --disable-gpu".to_string())
        );
        // 已经带过就不重复追加（环境变量入口与参数入口同时使用）。
        assert_eq!(
            merged_webview_args(Some("--disable-gpu --foo"), args(&["--disable-gpu"])),
            None
        );
    }
}

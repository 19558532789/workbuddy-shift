//! 平台相关的那一半：可执行文件解析、终端 argv 构造、聚焦助手（R9-10）。
//!
//! 这里全部是「同一件事在三个平台上的不同做法」，与「运行中该聚焦还是启动」的决策无关
//! （决策留在 `launcher::action_for`）。`launcher/mod.rs` 只按 `cfg` 之外的语义调用：
//! [`focus_app`] / [`launch_terminal`] / [`resolve_codebuddy_binary`] / [`current_platform`]。

use std::path::{Path, PathBuf};

// `process::cmd_builder` 只被 macOS / Windows 的聚焦实现使用；Linux 直接用
// `std::process::Command`，无条件导入会在 `-D warnings` 下报 unused import。
#[cfg(any(target_os = "macos", target_os = "windows"))]
use crate::modules::process;

/// 一条「在终端里执行某个可执行文件」的候选命令。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalCommand {
    pub program: String,
    pub args: Vec<String>,
}

/// 按平台构造打开终端的候选命令（纯函数，单测只断言 argv，不真正 spawn）。
///
/// - macOS：`osascript` 让「终端」执行绝对路径，并激活到前台；返回 1 条。
/// - Windows：`cmd /c start "" cmd /k "<path>"`（绝对路径，规避 PATH 差异）；返回 1 条。
/// - Linux：依次 `x-terminal-emulator` / `gnome-terminal` / `konsole` / `xterm`；返回 4 条，
///   运行时按顺序尝试，前一个不存在或失败再退到下一个。
pub fn build_terminal_command(platform: &str, path: &str) -> Result<Vec<TerminalCommand>, String> {
    if path.trim().is_empty() {
        return Err("终端命令缺少可执行文件路径".to_string());
    }
    match platform {
        "macos" => Ok(vec![TerminalCommand {
            program: "osascript".to_string(),
            args: vec![
                "-e".to_string(),
                // 以 `exec '<path>'` 交给终端 shell：单引号避免空格被拆词；
                // 关闭终端时 `exec` 让 CLI 直接成为该 shell，交互行为与手敲一致。
                format!(
                    "tell application \"Terminal\" to do script \"exec {}\"",
                    shell_single_quote(path)
                ),
                "-e".to_string(),
                "tell application \"Terminal\" to activate".to_string(),
            ],
        }]),
        "windows" => Ok(vec![TerminalCommand {
            program: "cmd".to_string(),
            args: vec![
                "/c".to_string(),
                "start".to_string(),
                // `start` 的第一个参数是窗口标题，这里给空标题，避免把命令当成标题。
                String::new(),
                "cmd".to_string(),
                "/k".to_string(),
                format!("\"{path}\""),
            ],
        }]),
        _ => Ok(vec![
            TerminalCommand {
                program: "x-terminal-emulator".to_string(),
                args: vec!["-e".to_string(), path.to_string()],
            },
            TerminalCommand {
                program: "gnome-terminal".to_string(),
                args: vec!["--".to_string(), path.to_string()],
            },
            TerminalCommand {
                program: "konsole".to_string(),
                args: vec!["-e".to_string(), path.to_string()],
            },
            TerminalCommand {
                program: "xterm".to_string(),
                args: vec!["-e".to_string(), path.to_string()],
            },
        ]),
    }
}

/// POSIX shell 单引号包裹（内部单引号转义为 `'\''`），防止路径含空格时被拆词。
fn shell_single_quote(path: &str) -> String {
    format!("'{}'", path.replace('\'', "'\\''"))
}

/// 当前平台标识（与 [`build_terminal_command`] 的 `platform` 入参对齐）。
pub(crate) fn current_platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    }
}

/// 在终端里执行 `path`。macOS 用 `osascript`（需检查返回码，拒绝自动化授权时给可读错误）；
/// Windows / Linux 直接 spawn 终端（终端进程常驻，spawn 成功即视为打开）。
pub(crate) fn launch_terminal(platform: &str, path: &str) -> Result<(), String> {
    let candidates = build_terminal_command(platform, path)?;
    if platform == "macos" {
        let mut last_error = String::new();
        for command in &candidates {
            match std::process::Command::new(&command.program)
                .args(&command.args)
                .output()
            {
                Ok(output) if output.status.success() => return Ok(()),
                Ok(output) => {
                    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                    last_error = if stderr.is_empty() {
                        "osascript 返回非零退出码".to_string()
                    } else {
                        stderr
                    };
                }
                Err(error) => last_error = error.to_string(),
            }
        }
        return Err(format!(
            "打开终端失败（{last_error}）。请在「系统设置 → 隐私与安全性 → 自动化」中允许本应用控制「终端」，或手动在终端执行：{path}"
        ));
    }
    let mut last_error = String::new();
    for command in &candidates {
        match std::process::Command::new(&command.program)
            .args(&command.args)
            .spawn()
        {
            Ok(_child) => return Ok(()),
            Err(error) => last_error = format!("{}：{error}", command.program),
        }
    }
    Err(format!(
        "打开终端失败（已尝试 {} 个终端程序）：{last_error}",
        candidates.len()
    ))
}

/// 解析 `codebuddy` 可执行文件绝对路径；找不到返回 `None`。
///
/// 供 CLI 打开终端与 CLI 状态探测（`installed` / `binaryPath`）共用。
pub fn resolve_codebuddy_binary() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        resolve_codebuddy_binary_windows()
    }
    #[cfg(not(target_os = "windows"))]
    {
        resolve_codebuddy_binary_unix()
    }
}

#[cfg(target_os = "windows")]
fn resolve_codebuddy_binary_windows() -> Option<PathBuf> {
    // `where codebuddy` 走当前进程 PATH（GUI 进程的 PATH 通常已含安装目录）。
    let mut command = std::process::Command::new("where.exe");
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = command.arg("codebuddy").output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .find(|path| path.is_file())
}

#[cfg(not(target_os = "windows"))]
fn resolve_codebuddy_binary_unix() -> Option<PathBuf> {
    // GUI 进程的 PATH 通常不含用户 shell rc（nvm / 自定义 PATH），先问登录 shell。
    // 与 `codebuddy_cli/helper.rs` 的 `-lic "command -v node"` 同一范式。
    for shell in ["/bin/zsh", "/bin/bash", "/bin/sh"] {
        if !Path::new(shell).exists() {
            continue;
        }
        if let Ok(output) = std::process::Command::new(shell)
            .args(["-lic", "command -v codebuddy"])
            .output()
        {
            if let Some(path) = first_codebuddy_path(&output.stdout) {
                return Some(path);
            }
        }
    }
    which_in_path("codebuddy")
}

/// 从 shell 输出里取最后一个 `codebuddy` 绝对路径（登录 shell 可能打印欢迎语）。
#[cfg(not(target_os = "windows"))]
fn first_codebuddy_path(stdout: &[u8]) -> Option<PathBuf> {
    String::from_utf8_lossy(stdout)
        .lines()
        .rev()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .find(|path| {
            path.is_absolute()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name == "codebuddy")
        })
}

/// PATH 里直接查找（登录 shell 兜底失败时使用）。
#[cfg(not(target_os = "windows"))]
fn which_in_path(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

/// 聚焦一个已经在运行的应用：按平台把已有窗口拉到前台，**不新增实例**。
///
/// 三种客户端（WorkBuddy / CodeBuddy IDE）共用这一处 `cfg` 分派，`product` 只用于错误文案。
pub(crate) fn focus_app(app_path: &Path, product: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        focus_macos_app(app_path, product)
    }
    #[cfg(target_os = "windows")]
    {
        focus_windows_exe(app_path, product)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        focus_unix_exe(app_path, product)
    }
}

/// macOS：`open -a <app>` **不带 `-n`**——应用已在运行时只是把它激活到前台，不新增实例。
#[cfg(target_os = "macos")]
fn focus_macos_app(app: &Path, product: &str) -> Result<(), String> {
    let output = process::cmd_builder("open")
        .arg("-a")
        .arg(app)
        .output()
        .map_err(|error| format!("聚焦 {product} 失败：{error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!("聚焦 {product} 失败，请手动切换到前台"))
    }
}

/// Windows：spawn 同一 exe，依赖 Electron 单实例机制——已有实例会把原窗口拉到前台并自身退出。
///
/// 实机确认过运行中点击不会新增第二个客户端（进程数不变、带窗口实例恒为 1）；若将来该行为
/// 失效，必须改用 Win32 `SetForegroundWindow`，不能把「多开」当成功。
#[cfg(target_os = "windows")]
fn focus_windows_exe(exe: &Path, product: &str) -> Result<(), String> {
    process::cmd_builder(exe)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|error| format!("聚焦 {product} 失败：{error}（路径：{}）", exe.display()))?;
    Ok(())
}

/// Linux：spawn 可执行文件（多数桌面客户端由单实例机制自行处理聚焦）。
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn focus_unix_exe(exe: &Path, product: &str) -> Result<(), String> {
    std::process::Command::new(exe)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|error| format!("聚焦 {product} 失败：{error}（路径：{}）", exe.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// macOS：只有一条 osascript，且不含 `-n`（不新开窗口），把绝对路径交给终端。
    #[test]
    fn terminal_command_macos_runs_osascript_without_new_instance() {
        let commands = build_terminal_command("macos", "/usr/local/bin/codebuddy").unwrap();
        assert_eq!(commands.len(), 1);
        let command = &commands[0];
        assert_eq!(command.program, "osascript");
        assert!(
            command
                .args
                .windows(2)
                .any(|pair| pair[0].as_str() == "-e" && pair[1].contains("do script")),
            "{:?}",
            command.args
        );
        assert!(
            command
                .args
                .iter()
                .any(|arg| arg.contains("/usr/local/bin/codebuddy")),
            "{:?}",
            command.args
        );
        assert!(
            !command.args.iter().any(|arg| arg == "-n"),
            "macOS 聚焦 / 终端都不得出现 -n：{:?}",
            command.args
        );
    }

    /// Windows：`cmd /c start "" cmd /k "<abs path>"`，绝对路径带引号。
    #[test]
    fn terminal_command_windows_uses_start_then_cmd_k() {
        let commands = build_terminal_command("windows", "C:\\tools\\codebuddy.exe").unwrap();
        assert_eq!(commands.len(), 1);
        let command = &commands[0];
        assert_eq!(command.program, "cmd");
        assert_eq!(
            command.args,
            vec![
                "/c".to_string(),
                "start".to_string(),
                String::new(),
                "cmd".to_string(),
                "/k".to_string(),
                "\"C:\\tools\\codebuddy.exe\"".to_string(),
            ]
        );
    }

    /// Linux：四个终端按回退顺序排列，路径原样透传；空路径报错。
    #[test]
    fn terminal_command_linux_lists_four_terminals_in_fallback_order() {
        let commands = build_terminal_command("linux", "/usr/bin/codebuddy").unwrap();
        let programs: Vec<&str> = commands
            .iter()
            .map(|command| command.program.as_str())
            .collect();
        assert_eq!(
            programs,
            vec!["x-terminal-emulator", "gnome-terminal", "konsole", "xterm"]
        );
        assert!(commands
            .iter()
            .all(|command| command.args.iter().any(|arg| arg == "/usr/bin/codebuddy")));

        assert!(build_terminal_command("linux", "   ").is_err());
    }

    /// 平台标识只有三档：未知平台按 Linux 处理（与 `current_platform` 的 else 分支一致）。
    #[test]
    fn terminal_command_unknown_platform_falls_back_to_linux() {
        let commands = build_terminal_command("freebsd", "/usr/bin/codebuddy").unwrap();
        assert_eq!(commands.len(), 4);
    }

    /// macOS 路径含空格 / 单引号时，交给终端的那段脚本仍是单引号包裹的安全形式。
    #[test]
    fn terminal_command_macos_quotes_paths_with_spaces() {
        let commands = build_terminal_command("macos", "/Users/a b/bin/codebuddy").unwrap();
        let script = &commands[0].args[1];
        assert!(script.contains("'/Users/a b/bin/codebuddy'"), "{script}");
    }
}

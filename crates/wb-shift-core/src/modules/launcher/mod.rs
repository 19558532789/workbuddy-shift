//! 客户端「打开 / 聚焦」入口（R9-10）。
//!
//! 与既有 `launch_*` 有本质区别：切换账号用的 `launch_workbuddy` / `launch_codebuddy_ide`
//! 会**先杀掉进程再 `open -n` 强制新开实例**，在「只是想看一眼」的场景下会打断当前会话
//! 并多开一个客户端。本模块的语义是：
//!
//! - 客户端**运行中** → 只把已有窗口拉到前台（聚焦），绝不新开实例、不杀进程；
//! - 客户端**未运行** → 才启动；
//! - CodeBuddy CLI → 解析可执行文件后新开一个终端执行（CLI 自身没有窗口可聚焦）。
//!
//! 覆盖 WorkBuddy（国内 / 国际）、CodeBuddy IDE（国内 / 国际）、CodeBuddy CLI 三种客户端。

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

use crate::modules::auth_file;
use crate::modules::codebuddy_cn_ide;
use crate::modules::codebuddy_ide;
use crate::modules::process;
use crate::modules::variant::WbVariant;

/// 可打开的客户端类型（与 Tauri / HTTP / 前端三处契约共用同一组字符串）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientKind {
    Workbuddy,
    CodebuddyIde,
    CodebuddyCli,
}

impl ClientKind {
    /// 对外字符串标识：`workbuddy` / `codebuddy-ide` / `codebuddy-cli`。
    pub fn as_str(self) -> &'static str {
        match self {
            ClientKind::Workbuddy => "workbuddy",
            ClientKind::CodebuddyIde => "codebuddy-ide",
            ClientKind::CodebuddyCli => "codebuddy-cli",
        }
    }

    /// 解析入参；非法值返回可读错误（列出全部可选值）。
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim() {
            "workbuddy" => Ok(ClientKind::Workbuddy),
            "codebuddy-ide" => Ok(ClientKind::CodebuddyIde),
            "codebuddy-cli" => Ok(ClientKind::CodebuddyCli),
            other => Err(format!(
                "未知的客户端类型「{other}」，可选值：workbuddy、codebuddy-ide、codebuddy-cli"
            )),
        }
    }
}

/// 打开动作：运行中只聚焦，未运行才启动。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenAction {
    Focus,
    Launch,
}

impl OpenAction {
    /// 返回给前端的动作标识：`focused` / `launched`。
    fn as_str(self) -> &'static str {
        match self {
            OpenAction::Focus => "focused",
            OpenAction::Launch => "launched",
        }
    }
}

/// 纯决策：运行中 → 聚焦；未运行 → 启动。与平台无关，便于单测覆盖两个分支。
pub fn action_for(running: bool) -> OpenAction {
    if running {
        OpenAction::Focus
    } else {
        OpenAction::Launch
    }
}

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
fn current_platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    }
}

/// 打开客户端：运行中聚焦，未运行启动；CLI 解析可执行文件后新开终端。
///
/// 返回 `{ ok, kind, variant, action, appPath }`，不含 token / 账号信息。
/// `variant` 对 CLI 无意义，返回 `null`。
pub fn open(kind: ClientKind, variant: WbVariant) -> Result<Value, String> {
    match kind {
        ClientKind::Workbuddy => open_workbuddy(variant),
        ClientKind::CodebuddyIde => open_codebuddy_ide(variant),
        ClientKind::CodebuddyCli => open_codebuddy_cli(),
    }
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

// ---------------------------------------------------------------------------
// WorkBuddy
// ---------------------------------------------------------------------------

fn open_workbuddy(variant: WbVariant) -> Result<Value, String> {
    let running = process::is_workbuddy_running(variant);
    let action = action_for(running);
    // 按档位解析应用路径：macOS 是 .app bundle，Windows / Linux 是可执行文件。
    // 探测全失败时返回默认安装路径，仅用于文案与返回值，不参与「是否安装」判定。
    let app_path = auth_file::workbuddy_app_path(variant);
    match action {
        OpenAction::Focus => focus_workbuddy(&app_path)?,
        OpenAction::Launch => process::launch_workbuddy(variant, None)?,
    }
    Ok(json!({
        "ok": true,
        "kind": ClientKind::Workbuddy.as_str(),
        "variant": variant.as_str(),
        "action": action.as_str(),
        "appPath": app_path.to_string_lossy().to_string(),
    }))
}

/// 聚焦 WorkBuddy（运行中）：按平台把已有窗口拉到前台，不新增实例。
fn focus_workbuddy(app_path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        focus_macos_app(app_path, "WorkBuddy")
    }
    #[cfg(target_os = "windows")]
    {
        focus_windows_exe(app_path, "WorkBuddy")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        focus_unix_exe(app_path, "WorkBuddy")
    }
}

// ---------------------------------------------------------------------------
// CodeBuddy IDE（国内 / 国际）
// ---------------------------------------------------------------------------

fn open_codebuddy_ide(variant: WbVariant) -> Result<Value, String> {
    // 国际版（ai）走 `codebuddy_ide`，国内版（cn）走 `codebuddy_cn_ide`，两者完全独立。
    let intl = variant == WbVariant::Ai;
    let (running, app_path) = if intl {
        (
            codebuddy_ide::is_codebuddy_ide_running(),
            codebuddy_ide::codebuddy_ide_app_path(),
        )
    } else {
        (
            codebuddy_cn_ide::is_codebuddy_cn_running(),
            codebuddy_cn_ide::codebuddy_cn_app_path(),
        )
    };
    let action = action_for(running);
    match action {
        OpenAction::Focus => {
            let path = app_path
                .as_deref()
                .ok_or_else(|| "未检测到 CodeBuddy IDE，无法聚焦".to_string())?;
            focus_codebuddy_ide(path)?;
        }
        OpenAction::Launch => {
            if intl {
                codebuddy_ide::launch_codebuddy_ide()?;
            } else {
                codebuddy_cn_ide::launch_codebuddy_cn()?;
            }
        }
    }
    Ok(json!({
        "ok": true,
        "kind": ClientKind::CodebuddyIde.as_str(),
        "variant": variant.as_str(),
        "action": action.as_str(),
        "appPath": app_path.map(|p| p.to_string_lossy().to_string()),
    }))
}

/// 聚焦 CodeBuddy IDE（运行中）：按平台把已有窗口拉到前台，不新增实例。
fn focus_codebuddy_ide(app_path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        focus_macos_app(app_path, "CodeBuddy IDE")
    }
    #[cfg(target_os = "windows")]
    {
        focus_windows_exe(app_path, "CodeBuddy IDE")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        focus_unix_exe(app_path, "CodeBuddy IDE")
    }
}

// ---------------------------------------------------------------------------
// CodeBuddy CLI
// ---------------------------------------------------------------------------

fn open_codebuddy_cli() -> Result<Value, String> {
    let binary = resolve_codebuddy_binary()
        .ok_or_else(|| "未检测到 CodeBuddy CLI，请确认已安装并在 PATH 中".to_string())?;
    let path_str = binary.to_string_lossy().to_string();
    launch_terminal(current_platform(), &path_str)?;
    Ok(json!({
        "ok": true,
        "kind": ClientKind::CodebuddyCli.as_str(),
        "variant": Value::Null,
        "action": "terminal",
        "appPath": path_str,
    }))
}

/// 在终端里执行 `path`。macOS 用 `osascript`（需检查返回码，拒绝自动化授权时给可读错误）；
/// Windows / Linux 直接 spawn 终端（终端进程常驻，spawn 成功即视为打开）。
fn launch_terminal(platform: &str, path: &str) -> Result<(), String> {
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

// ---------------------------------------------------------------------------
// 平台聚焦助手
// ---------------------------------------------------------------------------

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
/// 实机确认过运行中点击不会新增第二个客户端（进程数不变）；若将来该行为失效，
/// 必须改用 Win32 `SetForegroundWindow`，不能把「多开」当成功。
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

    /// kind 解析：合法值逐字命中；非法值返回可读错误并列出可选值。
    #[test]
    fn parse_accepts_known_kinds_and_rejects_unknown() {
        assert_eq!(
            ClientKind::parse("workbuddy").unwrap(),
            ClientKind::Workbuddy
        );
        assert_eq!(
            ClientKind::parse(" codebuddy-ide ").unwrap(),
            ClientKind::CodebuddyIde
        );
        assert_eq!(
            ClientKind::parse("codebuddy-cli").unwrap(),
            ClientKind::CodebuddyCli
        );

        let error = ClientKind::parse("codebuddy").unwrap_err();
        assert!(error.contains("未知的客户端类型"), "{error}");
        assert!(error.contains("codebuddy-cli"), "{error}");
        assert!(ClientKind::parse("").is_err());
    }

    /// 纯决策：运行中聚焦，未运行启动；动作字符串与前端约定一致。
    #[test]
    fn action_for_focuses_when_running_and_launches_when_stopped() {
        assert_eq!(action_for(true), OpenAction::Focus);
        assert_eq!(action_for(false), OpenAction::Launch);
        assert_eq!(OpenAction::Focus.as_str(), "focused");
        assert_eq!(OpenAction::Launch.as_str(), "launched");
    }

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
}

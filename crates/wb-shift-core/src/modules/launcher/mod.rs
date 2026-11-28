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
//!
//! 文件分工：本文件只放**与平台无关**的部分（kind 解析、动作决策、三种客户端的分派与
//! 返回值形状）；所有 `cfg(target_os)` 分支——可执行文件解析、终端 argv 构造、聚焦助手
//! ——都在 [`platform`]。

use serde_json::{json, Value};

use crate::modules::variant::WbVariant;
use crate::modules::{auth_file, codebuddy_cn_ide, codebuddy_ide, process};

mod platform;

// 平台相关的构造与解析留在 `platform`，这里按原样重导出，保持 `launcher::*` 的公开 API 不变。
pub use platform::{build_terminal_command, resolve_codebuddy_binary, TerminalCommand};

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

fn open_workbuddy(variant: WbVariant) -> Result<Value, String> {
    let running = process::is_workbuddy_running(variant);
    let action = action_for(running);
    // 按档位解析应用路径：macOS 是 .app bundle，Windows / Linux 是可执行文件。
    // 探测全失败时返回默认安装路径，仅用于文案与返回值，不参与「是否安装」判定。
    let app_path = auth_file::workbuddy_app_path(variant);
    match action {
        // 运行中只把已有窗口拉到前台：绝不走 `launch_workbuddy`（那条路径会杀进程 + 强制多开）。
        OpenAction::Focus => platform::focus_app(&app_path, "WorkBuddy")?,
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
            platform::focus_app(path, "CodeBuddy IDE")?;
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
        "appPath": app_path.map(|path| path.to_string_lossy().to_string()),
    }))
}

fn open_codebuddy_cli() -> Result<Value, String> {
    let binary = resolve_codebuddy_binary()
        .ok_or_else(|| "未检测到 CodeBuddy CLI，请确认已安装并在 PATH 中".to_string())?;
    let path_str = binary.to_string_lossy().to_string();
    platform::launch_terminal(platform::current_platform(), &path_str)?;
    Ok(json!({
        "ok": true,
        "kind": ClientKind::CodebuddyCli.as_str(),
        "variant": Value::Null,
        "action": "terminal",
        "appPath": path_str,
    }))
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

    /// 三种 kind 的字符串标识与前端 `OpenClientKind` 逐字一致（跨端契约）。
    #[test]
    fn kind_strings_match_frontend_contract() {
        assert_eq!(ClientKind::Workbuddy.as_str(), "workbuddy");
        assert_eq!(ClientKind::CodebuddyIde.as_str(), "codebuddy-ide");
        assert_eq!(ClientKind::CodebuddyCli.as_str(), "codebuddy-cli");
    }
}

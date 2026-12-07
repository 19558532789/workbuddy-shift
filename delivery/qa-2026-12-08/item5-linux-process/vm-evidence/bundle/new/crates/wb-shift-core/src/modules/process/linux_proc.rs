//! Linux 进程身份核实：**平台无关纯决策逻辑**（issue #82）。
//!
//! # 背景
//!
//! 旧实现用 `pgrep -f <pattern>` / `pkill -15 -f` / `pkill -9 -f` 按整条命令行
//! 子串匹配。本服务自身二进制名是 `workbuddy-shift` / `workbuddy-shift-desktop`，
//! npm launcher（`node …/npm/bin/workbuddy-shift.js`）命令行同样含 `workbuddy`，
//! 于是**自匹配、自我 SIGTERM**；国内版的 `workbuddy` 还会命中国际版的 `workbuddy-ai`。
//!
//! # 判定基准
//!
//! 目标身份只认 `/proc/<pid>/exe` 的真实路径：文件名与该档位期望名**精确等值**，
//! 或真实路径与已知目标路径（默认安装路径、手动指定路径，均已 canonicalize）等值。
//! 不再用命令行子串匹配。读不到 exe 时，仅当 argv[0] basename 与期望名精确相等才
//! 判「无法确认」（`Unknown`），绝不沉默当成非目标。
//!
//! # 分层
//!
//! 本文件只放可注入进程行、可注入信号闭包的纯逻辑，Windows 上也能 `cargo test`
//! 覆盖；读 `/proc`、解析 stat、发信号的适配层在 [`super::linux_proc_io`]（仅 Linux
//! 编译）；关闭编排纯逻辑在 [`linux_proc_close`]。
//
// 纯逻辑只在 Linux 适配层被库代码调用；Windows/macOS 库构建里走不到这些路径，
// 显式放行 dead_code（单测仍直接覆盖判定本身）。
#![cfg_attr(any(target_os = "macos", target_os = "windows"), allow(dead_code))]

use std::path::PathBuf;

use crate::modules::variant::WbVariant;

use super::{is_crashpad_helper_name, is_self_image_name};

#[path = "linux_proc_close.rs"]
mod linux_proc_close;
#[cfg_attr(any(target_os = "macos", target_os = "windows"), allow(unused_imports))]
pub(crate) use linux_proc_close::{close_verified, CloseOutcome, ProcSource, SignalKind};

/// shell / 脚本 / 语言运行时等解释器包装器进程名。
///
/// 即使 argv 里出现 `workbuddy` 字样（npm/pnpm launcher、`bash -c 'workbuddy …'`、
/// `grep workbuddy`、编辑器打开同名文件），这类进程也不是目标客户端本体。
const INTERPRETER_NAMES: &[&str] = &[
    "node", "nodejs", "python", "python2", "python3", "bash", "sh", "zsh", "fish", "dash", "csh",
    "tcsh", "perl", "ruby", "pwsh", "cmd", "env",
];

/// 一行进程的可注入快照（决策输入；IO 层从 `/proc` 填充，测试直接构造）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProcRow {
    pub pid: u32,
    pub ppid: u32,
    /// `/proc/<pid>/stat` 第 22 字段（启动时刻，jiffies）：PID 复用复核用。
    pub starttime: u64,
    /// `/proc/<pid>/exe` read_link 后的真实路径；读不到为 `None`。
    pub exe: Option<PathBuf>,
    /// argv[0]（cmdline 第一个 NUL 分隔段）。
    pub argv0: Option<String>,
    /// 完整 argv（CLI 路径的脚本 token 判定用；WorkBuddy 路径只用 argv0）。
    pub argv: Vec<String>,
    /// `/proc/<pid>/comm`（宿主家族名字判定用）。
    pub comm: Option<String>,
}

/// 核实上下文（纯数据；canonicalize 由 IO 层完成后注入）。
#[derive(Debug, Clone)]
pub(crate) struct IdentityCtx {
    pub variant: WbVariant,
    pub self_pid: u32,
    pub ancestors: Vec<u32>,
    /// 该档位已知目标路径（已 canonicalize）：默认安装路径 + 手动指定路径。
    pub target_paths: Vec<PathBuf>,
}

/// 单行判定结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RowVerdict {
    /// 已核实目标：pid + starttime + 脱敏身份名（仅文件名，不含完整路径）。
    Target {
        pid: u32,
        starttime: u64,
        identity: String,
    },
    /// 本进程自身。
    SelfPid,
    /// 本进程祖先链上的进程。
    Ancestor,
    /// 本工具自身映像名（`workbuddy-shift*`）。
    SelfImage,
    /// crashpad 等 helper 子进程。
    CrashpadHelper,
    /// shell / node / python 等解释器包装器。
    Interpreter,
    /// 明确不是目标。
    Other,
    /// exe 读不到且 argv[0] 与期望名精确相等：无法确认，不得当成非目标。
    Unknown { pid: u32, reason: String },
}

/// 已核实目标引用（pid + starttime 绑定，防止 PID 复用误杀）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TargetRef {
    pub pid: u32,
    pub starttime: u64,
    pub identity: String,
}

/// 一次枚举的关闭计划。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Plan {
    pub targets: Vec<TargetRef>,
    pub unknowns: Vec<(u32, String)>,
}

fn basename(name: &str) -> &str {
    name.rsplit(['\\', '/']).next().unwrap_or(name).trim()
}

fn is_interpreter_name(name: &str) -> bool {
    let stem = basename(name).to_ascii_lowercase();
    INTERPRETER_NAMES.contains(&stem.as_str())
}

/// exe 真实路径是否命中目标：文件名精确等值，或与已知目标路径等值。
fn exe_matches_target(exe: &std::path::Path, ctx: &IdentityCtx) -> Option<String> {
    let name = exe.file_name()?.to_str()?;
    let name = name.trim();
    if name.eq_ignore_ascii_case(ctx.variant.linux_process_exe_name()) {
        return Some(name.to_string());
    }
    if ctx.target_paths.iter().any(|known| known == exe) {
        return Some(name.to_string());
    }
    None
}

/// 单行判定纯函数。
pub(crate) fn classify(row: &ProcRow, ctx: &IdentityCtx) -> RowVerdict {
    if row.pid == ctx.self_pid {
        return RowVerdict::SelfPid;
    }
    if ctx.ancestors.contains(&row.pid) {
        return RowVerdict::Ancestor;
    }

    if let Some(exe) = &row.exe {
        let Some(name) = exe.file_name().and_then(|n| n.to_str()) else {
            return RowVerdict::Other;
        };
        if is_self_image_name(name) {
            return RowVerdict::SelfImage;
        }
        if is_crashpad_helper_name(name) {
            return RowVerdict::CrashpadHelper;
        }
        if let Some(identity) = exe_matches_target(exe, ctx) {
            return RowVerdict::Target {
                pid: row.pid,
                starttime: row.starttime,
                identity,
            };
        }
        if is_interpreter_name(name) {
            return RowVerdict::Interpreter;
        }
        return RowVerdict::Other;
    }

    // exe 读不到（权限不足 / 进程刚退出）：退到 argv[0]，不做命令行子串匹配。
    let argv0 = row.argv0.as_deref().map(basename);
    if let Some(a0) = argv0 {
        if is_self_image_name(a0) {
            return RowVerdict::SelfImage;
        }
        if is_crashpad_helper_name(a0) {
            return RowVerdict::CrashpadHelper;
        }
        if is_interpreter_name(a0) {
            return RowVerdict::Interpreter;
        }
        if a0.eq_ignore_ascii_case(ctx.variant.linux_process_exe_name()) {
            return RowVerdict::Unknown {
                pid: row.pid,
                reason: "无法读取该进程的 /proc/<pid>/exe，仅 argv[0] 与目标名相同".to_string(),
            };
        }
    }
    RowVerdict::Other
}

/// 把一批进程行收成关闭计划。
pub(crate) fn plan(rows: &[ProcRow], ctx: &IdentityCtx) -> Plan {
    let mut targets = Vec::new();
    let mut unknowns = Vec::new();
    for row in rows {
        match classify(row, ctx) {
            RowVerdict::Target {
                pid,
                starttime,
                identity,
            } => targets.push(TargetRef {
                pid,
                starttime,
                identity,
            }),
            RowVerdict::Unknown { pid, reason } => unknowns.push((pid, reason)),
            _ => {}
        }
    }
    Plan { targets, unknowns }
}

/// 计划里是否「可能在运行」：有已核实目标，或存在无法确认的候选（fail-closed：
/// 宁可报在运行，也不要漏判后去启动第二个实例）。
pub(crate) fn plan_is_live(plan: &Plan) -> bool {
    !plan.targets.is_empty() || !plan.unknowns.is_empty()
}

/// 复核：同一 pid、相同 starttime，且当前仍判定为目标。starttime 变了说明进程已退出
/// 或 PID 被复用，不得再对它发任何信号。
pub(crate) fn still_target(row: &ProcRow, target: &TargetRef, ctx: &IdentityCtx) -> bool {
    row.pid == target.pid
        && row.starttime == target.starttime
        && matches!(classify(row, ctx), RowVerdict::Target { .. })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(variant: WbVariant, self_pid: u32, ancestors: &[u32]) -> IdentityCtx {
        IdentityCtx {
            variant,
            self_pid,
            ancestors: ancestors.to_vec(),
            target_paths: Vec::new(),
        }
    }

    fn row(pid: u32, exe: Option<&str>, argv0: Option<&str>) -> ProcRow {
        ProcRow {
            pid,
            ppid: 1,
            starttime: 100,
            exe: exe.map(PathBuf::from),
            argv0: argv0.map(|value| value.to_string()),
            argv: Vec::new(),
            comm: None,
        }
    }

    #[test]
    fn self_process_is_excluded() {
        let c = ctx(WbVariant::Cn, 100, &[]);
        let row = row(100, Some("/usr/bin/workbuddy"), Some("workbuddy"));
        assert_eq!(classify(&row, &c), RowVerdict::SelfPid);
        assert!(plan(&[row], &c).targets.is_empty());
    }

    #[test]
    fn ancestor_chain_is_excluded() {
        let c = ctx(WbVariant::Cn, 100, &[55, 22]);
        let row = row(55, Some("/usr/bin/workbuddy"), Some("workbuddy"));
        assert_eq!(classify(&row, &c), RowVerdict::Ancestor);
    }

    #[test]
    fn cn_and_ai_are_isolated_by_exact_exe_name() {
        let cn = ctx(WbVariant::Cn, 100, &[]);
        let ai = ctx(WbVariant::Ai, 100, &[]);
        let ai_row = row(201, Some("/usr/bin/workbuddy-ai"), Some("workbuddy-ai"));
        // 国内版不得命中国际版进程。
        assert_eq!(classify(&ai_row, &cn), RowVerdict::Other);
        assert!(plan(std::slice::from_ref(&ai_row), &cn).targets.is_empty());
        // 国际版认得自己的进程。
        assert!(matches!(classify(&ai_row, &ai), RowVerdict::Target { .. }));

        let cn_row = row(202, Some("/usr/bin/workbuddy"), Some("workbuddy"));
        assert_eq!(classify(&cn_row, &ai), RowVerdict::Other);
    }

    #[test]
    fn npm_launcher_node_process_is_interpreter() {
        let c = ctx(WbVariant::Cn, 100, &[]);
        let launcher = ProcRow {
            pid: 301,
            ppid: 1,
            starttime: 100,
            exe: Some(PathBuf::from("/usr/bin/node")),
            argv0: Some("node".to_string()),
            argv: vec![
                "node".to_string(),
                "/home/u/.npm/bin/workbuddy-shift.js".to_string(),
            ],
            comm: None,
        };
        assert_eq!(classify(&launcher, &c), RowVerdict::Interpreter);
        assert!(plan(&[launcher], &c).targets.is_empty());
    }

    #[test]
    fn shell_wrapper_and_unrelated_matches_are_excluded() {
        let c = ctx(WbVariant::Cn, 100, &[]);
        let bash = row(401, Some("/usr/bin/bash"), Some("bash"));
        assert_eq!(classify(&bash, &c), RowVerdict::Interpreter);
        let grep = row(402, Some("/usr/bin/grep"), Some("grep"));
        assert_eq!(classify(&grep, &c), RowVerdict::Other);
        let editor = row(403, Some("/usr/bin/code"), Some("code"));
        assert_eq!(classify(&editor, &c), RowVerdict::Other);
    }

    #[test]
    fn self_image_name_and_crashpad_are_excluded() {
        let c = ctx(WbVariant::Cn, 100, &[]);
        let shift = row(501, Some("/opt/workbuddy-shift"), Some("workbuddy-shift"));
        assert_eq!(classify(&shift, &c), RowVerdict::SelfImage);
        let helper = row(502, Some("/opt/crashpad_handler"), Some("crashpad_handler"));
        assert_eq!(classify(&helper, &c), RowVerdict::CrashpadHelper);
    }

    #[test]
    fn exe_unreadable_with_matching_argv0_is_unknown() {
        let c = ctx(WbVariant::Cn, 100, &[]);
        let unknown = ProcRow {
            pid: 601,
            ppid: 1,
            starttime: 100,
            exe: None,
            argv0: Some("workbuddy".to_string()),
            argv: vec!["workbuddy".to_string()],
            comm: None,
        };
        assert!(matches!(classify(&unknown, &c), RowVerdict::Unknown { .. }));
        let plan = plan(&[unknown], &c);
        assert_eq!(plan.unknowns.len(), 1);
        assert!(plan_is_live(&plan));
    }

    #[test]
    fn exe_unreadable_with_unrelated_argv0_is_other() {
        let c = ctx(WbVariant::Cn, 100, &[]);
        let row = ProcRow {
            pid: 602,
            ppid: 1,
            starttime: 100,
            exe: None,
            argv0: Some("grep".to_string()),
            argv: vec!["grep".to_string(), "workbuddy".to_string()],
            comm: None,
        };
        assert_eq!(classify(&row, &c), RowVerdict::Other);
    }

    #[test]
    fn pid_reuse_is_not_still_target() {
        let c = ctx(WbVariant::Cn, 100, &[]);
        let tracked = TargetRef {
            pid: 701,
            starttime: 100,
            identity: "workbuddy".to_string(),
        };
        let mut reused = row(701, Some("/usr/bin/workbuddy"), Some("workbuddy"));
        reused.starttime = 99;
        assert!(
            !still_target(&reused, &tracked, &c),
            "starttime 已变不得复核通过"
        );
        let mut same = reused.clone();
        same.starttime = 100;
        assert!(still_target(&same, &tracked, &c));
    }

    #[test]
    fn known_manual_path_matches_target() {
        let mut c = ctx(WbVariant::Cn, 100, &[]);
        c.target_paths = vec![PathBuf::from("/opt/custom/workbuddy")];
        let row = row(801, Some("/opt/custom/workbuddy"), Some("workbuddy"));
        assert!(matches!(classify(&row, &c), RowVerdict::Target { .. }));
    }
}

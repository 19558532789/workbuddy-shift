//! CodeBuddy CLI 进程身份核实：**平台无关纯决策逻辑**（issue #82）。
//!
//! 旧 Linux 路径直接对整条 cmdline 做子串匹配，只排除自身 PID：没有祖先链 / 宿主
//! 检查，`bash -c 'echo @tencent-ai/codebuddy-code'` 这类包装器也会命中。这里把
//! 「一行进程快照 → CLI 目标 / 自身 / 祖先 / 宿主 / 无关」的判定收成纯函数，
//! `/proc` 采集与发信号在 switch.rs 的 Linux 分支完成。
//
// 纯逻辑只在 Linux 分支被库代码调用；Windows/macOS 库构建里走不到，放行 dead_code。
#![cfg_attr(any(target_os = "macos", target_os = "windows"), allow(dead_code))]

use crate::modules::process::{
    host_name_stem, is_host_process_name, is_self_image_name, ProcRow, TargetRef,
};

/// 判定上下文（纯数据）。
#[derive(Debug, Clone)]
pub(crate) struct CliCtx {
    pub self_pid: u32,
    pub ancestors: Vec<u32>,
}

/// 单行判定结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CliVerdict {
    /// 已核实的 CLI 进程。
    Target {
        pid: u32,
        starttime: u64,
        identity: String,
    },
    SelfPid,
    Ancestor {
        pid: u32,
    },
    Host {
        pid: u32,
        name: String,
    },
    SelfImage,
    Other,
}

fn basename(token: &str) -> &str {
    token.rsplit(['\\', '/']).next().unwrap_or(token).trim()
}

/// 单个 argv token 是否指向真实 CLI 安装物。
///
/// 必须是**路径形态**的 token（绝对路径 / `./` / `~/` / `.js` / `.cmd`），或 basename
/// 就是 CLI 可执行名；出现在 `bash -c '…'` 脚本正文里的字样不算。
fn cli_token_matches(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    let base = basename(&lower);
    if base == "cbc-prewarm" || base == "codebuddy" || base == "codebuddy.cmd" {
        return true;
    }
    let path_like = lower.starts_with('/')
        || lower.starts_with("./")
        || lower.starts_with('~')
        || lower.ends_with(".cmd")
        || lower.ends_with(".js");
    if !path_like {
        return false;
    }
    lower.contains("@tencent-ai/codebuddy-code")
        || lower.contains("codebuddy-code/dist-server")
        || lower.contains("codebuddy-code/bin/")
        || lower.ends_with("/bin/codebuddy")
        || lower.ends_with("\\bin\\codebuddy")
}

/// argv 是否指向真实 CodeBuddy CLI 进程（排除 IDE / 本工具 / CodeBuddy CN）。
pub(crate) fn argv_is_cli(argv: &[String]) -> bool {
    let lower: Vec<String> = argv.iter().map(|arg| arg.to_ascii_lowercase()).collect();
    if lower.iter().any(|token| token.contains("workbuddy-shift")) {
        return false;
    }
    if lower.iter().any(|token| token.contains(".app/contents/")) {
        return false;
    }
    if lower
        .iter()
        .any(|token| token.contains("codebuddy cn") || token.contains("codebuddycn"))
    {
        return false;
    }
    if lower.iter().any(|token| {
        token.contains("/programs/codebuddy/") || token.contains("\\programs\\codebuddy\\")
    }) {
        return false;
    }
    lower.iter().any(|token| cli_token_matches(token))
}

/// 路径 / 参数形态上属于 IDE 或 CodeBuddy CN（不是 CLI 本体）。
fn looks_like_ide_or_cn(exe: Option<&std::path::PathBuf>, argv: &[String]) -> bool {
    let mut haystack: Vec<String> = argv.iter().map(|arg| arg.to_ascii_lowercase()).collect();
    if let Some(exe) = exe.and_then(|path| path.to_str()) {
        haystack.push(exe.to_ascii_lowercase());
    }
    haystack.iter().any(|token| {
        token.contains(".app/contents/")
            || token.contains("/programs/codebuddy/")
            || token.contains("\\programs\\codebuddy\\")
            || token.contains("codebuddy cn")
            || token.contains("codebuddycn")
    })
}

fn row_identity(row: &ProcRow) -> String {
    row.exe
        .as_ref()
        .and_then(|path| path.file_name().and_then(|name| name.to_str()))
        .map(str::to_string)
        .or_else(|| row.argv0.clone())
        .unwrap_or_else(|| "codebuddy-cli".to_string())
}

/// 单行判定。`host_names` 是 `pid → comm` 映射，供宿主家族名字核对。
pub(crate) fn classify_cli(row: &ProcRow, ctx: &CliCtx) -> CliVerdict {
    if row.pid == ctx.self_pid {
        return CliVerdict::SelfPid;
    }
    if ctx.ancestors.contains(&row.pid) {
        return CliVerdict::Ancestor { pid: row.pid };
    }

    if let Some(exe) = &row.exe {
        if exe
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(is_self_image_name)
        {
            return CliVerdict::SelfImage;
        }
    }

    // 先排除 IDE / CodeBuddy CN（路径形态），再做宿主家族判定。
    if looks_like_ide_or_cn(row.exe.as_ref(), &row.argv) {
        return CliVerdict::Other;
    }

    let display_name = row.comm.clone().or_else(|| {
        row.exe.as_ref().and_then(|path| {
            path.file_name()
                .and_then(|name| name.to_str().map(str::to_string))
        })
    });
    if let Some(name) = display_name.as_ref() {
        if is_host_process_name(name) {
            return CliVerdict::Host {
                pid: row.pid,
                name: host_name_stem(name),
            };
        }
    }

    if argv_is_cli(&row.argv) {
        return CliVerdict::Target {
            pid: row.pid,
            starttime: row.starttime,
            identity: row_identity(row),
        };
    }
    CliVerdict::Other
}

/// 一次枚举的关闭计划。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CliPlan {
    pub targets: Vec<TargetRef>,
    pub ancestor_hit: Option<u32>,
    pub host_hit: Option<(u32, String)>,
}

pub(crate) fn plan_cli(rows: &[ProcRow], ctx: &CliCtx) -> CliPlan {
    let mut plan = CliPlan::default();
    for row in rows {
        match classify_cli(row, ctx) {
            CliVerdict::Target {
                pid,
                starttime,
                identity,
            } => plan.targets.push(TargetRef {
                pid,
                starttime,
                identity,
            }),
            CliVerdict::Ancestor { pid } => plan.ancestor_hit = Some(pid),
            CliVerdict::Host { pid, name } => plan.host_hit = Some((pid, name)),
            _ => {}
        }
    }
    plan
}

/// 拒绝文案前缀（稳定词，供服务侧按「拒绝」而非「失败」分类）。
pub(crate) const REFUSAL_PREFIX: &str = "拒绝关闭 CodeBuddy CLI：";

/// 祖先 / 宿主命中时的拒绝文案：明确未关 CLI、未改账号状态。
pub(crate) fn refusal_message(ancestor: Option<u32>, host: Option<(u32, String)>) -> String {
    let body = match (ancestor, host) {
        (Some(pid), _) => format!(
            "目标进程 PID {pid} 是 WorkBuddy Shift 的祖先进程，关闭它会把 WorkBuddy Shift 一起结束"
        ),
        (None, Some((pid, name))) => format!(
            "WorkBuddy Shift 由宿主进程 {name}（PID {pid}）拉起，关闭 CLI 所在进程树会连带结束 WorkBuddy Shift"
        ),
        (None, None) => "无法核实 CLI 进程身份".to_string(),
    };
    format!("{REFUSAL_PREFIX}{body}。本次未关闭 CLI、未改动任何账号状态；请从独立终端重新启动后再切号。")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cli_ctx() -> CliCtx {
        CliCtx {
            self_pid: 100,
            ancestors: Vec::new(),
        }
    }

    fn row(pid: u32, argv: &[&str], exe: Option<&str>) -> ProcRow {
        ProcRow {
            pid,
            ppid: 1,
            starttime: 100,
            exe: exe.map(std::path::PathBuf::from),
            argv0: argv.first().map(|s| s.to_string()),
            argv: argv.iter().map(|arg| arg.to_string()).collect(),
            comm: None,
        }
    }

    #[test]
    fn real_script_path_matches_cli() {
        let ctx = cli_ctx();
        let script = row(
            201,
            &[
                "node",
                "/home/u/.nvm/.../node_modules/@tencent-ai/codebuddy-code/dist-server/cli.js",
            ],
            Some("/usr/bin/node"),
        );
        assert!(matches!(
            classify_cli(&script, &ctx),
            CliVerdict::Target { .. }
        ));
    }

    #[test]
    fn bash_script_body_mentioning_package_does_not_match() {
        let ctx = cli_ctx();
        let wrapper = row(
            202,
            &["bash", "-c", "echo @tencent-ai/codebuddy-code"],
            Some("/usr/bin/bash"),
        );
        assert_eq!(classify_cli(&wrapper, &ctx), CliVerdict::Other);
    }

    #[test]
    fn ide_and_self_and_cn_are_excluded() {
        let ctx = cli_ctx();
        let ide = row(
            203,
            &["/Applications/CodeBuddy.app/Contents/MacOS/CodeBuddy"],
            Some("/Applications/CodeBuddy.app/Contents/MacOS/CodeBuddy"),
        );
        assert_eq!(classify_cli(&ide, &ctx), CliVerdict::Other);
        let shift = row(
            204,
            &["node", "/opt/workbuddy-shift/bin/workbuddy-shift.js"],
            Some("/opt/workbuddy-shift"),
        );
        assert!(matches!(classify_cli(&shift, &ctx), CliVerdict::SelfImage));
        let cn = row(205, &["CodeBuddy CN"], Some("/usr/bin/CodeBuddy CN"));
        assert_eq!(classify_cli(&cn, &ctx), CliVerdict::Other);
    }

    #[test]
    fn ancestor_and_host_are_flagged_before_close() {
        let mut ctx = cli_ctx();
        ctx.ancestors = vec![301];
        let ancestor = row(301, &["/usr/bin/codebuddy"], Some("/usr/bin/codebuddy"));
        assert!(matches!(
            classify_cli(&ancestor, &ctx),
            CliVerdict::Ancestor { .. }
        ));

        let host = ProcRow {
            pid: 302,
            ppid: 1,
            starttime: 100,
            exe: Some(std::path::PathBuf::from("/opt/CodeBuddy/CodeBuddy")),
            argv0: Some("CodeBuddy".to_string()),
            argv: vec!["CodeBuddy".to_string()],
            comm: Some("CodeBuddy".to_string()),
        };
        assert!(matches!(classify_cli(&host, &ctx), CliVerdict::Host { .. }));

        let plan = plan_cli(&[ancestor, host], &ctx);
        assert_eq!(plan.ancestor_hit, Some(301));
        assert!(plan.host_hit.is_some());
        assert!(plan.targets.is_empty());
    }

    #[test]
    fn refusal_message_has_stable_prefix() {
        let message = refusal_message(Some(301), None);
        assert!(message.starts_with(REFUSAL_PREFIX));
        assert!(message.contains("未关闭 CLI"));
    }
}

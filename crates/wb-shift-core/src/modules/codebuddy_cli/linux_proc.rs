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

/// 单行判定。祖先链 / 宿主家族核对不在单行做：对齐 Windows `self_tree_risk`，
/// 先拿到已核实目标集合，再只对目标求交（见 [`plan_cli`]）。
pub(crate) fn classify_cli(row: &ProcRow, ctx: &CliCtx) -> CliVerdict {
    if row.pid == ctx.self_pid {
        return CliVerdict::SelfPid;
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

    // 先排除 IDE / CodeBuddy CN（路径形态）。
    if looks_like_ide_or_cn(row.exe.as_ref(), &row.argv) {
        return CliVerdict::Other;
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

/// 行的宿主家族核对名：优先 `comm`，其次 exe 文件名。
fn row_host_name(row: &ProcRow) -> Option<&str> {
    row.comm
        .as_deref()
        .or_else(|| row.exe.as_ref().and_then(|path| path.file_name()?.to_str()))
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
    let mut targets: Vec<TargetRef> = Vec::new();
    for row in rows {
        if let CliVerdict::Target {
            pid,
            starttime,
            identity,
        } = classify_cli(row, ctx)
        {
            targets.push(TargetRef {
                pid,
                starttime,
                identity,
            });
        }
    }

    // 祖先 / 宿主判定只针对已核实目标：非目标的祖先（bash / node 等）只是排除对象，
    // 不构成拒绝。与 Windows `self_tree_risk` 同一口径——目标 PID 命中祖先链才拒。
    for target in &targets {
        if ctx.ancestors.contains(&target.pid) {
            plan.ancestor_hit = Some(target.pid);
        }
    }
    for row in rows {
        if targets.iter().any(|target| target.pid == row.pid) {
            if let Some(name) = row_host_name(row) {
                if is_host_process_name(name) {
                    plan.host_hit = Some((row.pid, host_name_stem(name)));
                }
            }
        }
    }

    plan.targets = targets;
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
    fn target_outside_ancestor_chain_is_not_refused() {
        let mut ctx = cli_ctx();
        ctx.ancestors = vec![401, 402];
        let wrapper = row(401, &["bash", "-c", "sleep 1"], Some("/usr/bin/bash"));
        let node = row(402, &["node", "--version"], Some("/usr/bin/node"));
        let target = row(
            403,
            &[
                "node",
                "/home/u/.nvm/.../node_modules/@tencent-ai/codebuddy-code/dist-server/cli.js",
            ],
            Some("/usr/bin/node"),
        );
        let plan = plan_cli(&[wrapper, node, target], &ctx);
        assert_eq!(plan.targets.len(), 1);
        assert_eq!(plan.ancestor_hit, None);
        assert_eq!(plan.host_hit, None);
    }

    #[test]
    fn target_that_is_direct_parent_is_refused() {
        let mut ctx = cli_ctx();
        ctx.ancestors = vec![403];
        let target = row(
            403,
            &[
                "node",
                "/home/u/.nvm/.../node_modules/@tencent-ai/codebuddy-code/dist-server/cli.js",
            ],
            Some("/usr/bin/node"),
        );
        let plan = plan_cli(&[target], &ctx);
        assert_eq!(plan.ancestor_hit, Some(403));
    }

    #[test]
    fn no_targets_is_clear_not_refused() {
        let mut ctx = cli_ctx();
        ctx.ancestors = vec![401];
        let wrapper = row(
            401,
            &["bash", "-c", "echo @tencent-ai/codebuddy-code"],
            Some("/usr/bin/bash"),
        );
        let plan = plan_cli(&[wrapper], &ctx);
        assert!(plan.targets.is_empty());
        assert_eq!(plan.ancestor_hit, None);
        assert_eq!(plan.host_hit, None);
    }

    #[test]
    fn target_matching_host_stem_flagged_as_host() {
        let ctx = cli_ctx();
        let mut host_target = row(
            404,
            &[
                "node",
                "/home/u/.nvm/.../node_modules/@tencent-ai/codebuddy-code/dist-server/cli.js",
            ],
            Some("/usr/bin/node"),
        );
        host_target.comm = Some("workbuddy".to_string());
        let plan = plan_cli(&[host_target], &ctx);
        assert!(plan.host_hit.is_some());
    }

    #[test]
    fn refusal_message_has_stable_prefix() {
        let message = refusal_message(Some(301), None);
        assert!(message.starts_with(REFUSAL_PREFIX));
        assert!(message.contains("未关闭 CLI"));
    }
}

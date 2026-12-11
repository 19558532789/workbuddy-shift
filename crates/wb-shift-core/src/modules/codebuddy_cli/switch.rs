//! 切换与安装：CLI 进程识别/关闭、安装 helper、切换账号与写 state 顺序。

use super::helper::*;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
use super::linux_proc::{plan_cli, CliCtx};
use super::settings::*;
use super::state::*;
use super::*;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use std::time::Duration;
#[cfg(target_os = "macos")]
use std::time::Instant;

/// 只认 CodeBuddy CLI / prewarm 的包路径，排除 IDE（`.app` / `Programs\CodeBuddy`）
/// 和本工具。禁止用 `codebuddy` 单字去匹配。
///
/// 仅 macOS 运行路径与单元测试使用；Windows 走 PowerShell 查询，Linux 走
/// [`super::linux_proc`] 的独立 token 判定。Windows / Linux 的非测试构建
/// 会报 dead_code，CI 带 `-D warnings`，故按平台收窄放行（保留测试可用）。
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(super) fn is_codebuddy_cli_process_args(args: &str) -> bool {
    let lower = args.to_ascii_lowercase();
    // 自排除：命令行含本工具产物名（`workbuddy-shift` 子串已涵盖
    // `workbuddy-shift-desktop`）即不是 CodeBuddy CLI 进程。
    if lower.contains("workbuddy-shift") {
        return false;
    }
    if lower.contains(".app/contents/") {
        return false;
    }
    if lower.contains("codebuddy cn") || lower.contains("codebuddycn") {
        return false;
    }
    if lower.contains("\\programs\\codebuddy\\") || lower.contains("/programs/codebuddy/") {
        return false;
    }
    lower.contains("@tencent-ai/codebuddy-code")
        || lower.contains("codebuddy-code/dist-server")
        || lower.contains("codebuddy-code\\dist-server")
        || lower.contains("codebuddy-code/bin/")
        || lower.contains("codebuddy-code\\bin\\")
        || lower.contains("/bin/codebuddy")
        || lower.contains("\\bin\\codebuddy")
        || lower.contains("codebuddy.cmd")
        || lower.contains("cbc-prewarm")
}

pub(super) fn current_cli_variant(accounts: &[Value], state: &Value) -> Option<WbVariant> {
    let active = if cfg!(windows) {
        read_json_file(&settings_path())
            .as_ref()
            .and_then(settings_env_token)
            .and_then(|token| account_index_by_token(accounts, token))
    } else {
        state_account_index(state, accounts)
    }?;
    accounts.get(active.0).map(WbVariant::from_account)
}

/// 仅 macOS / Windows 运行路径调用；Linux 关闭编排走 [`super::linux_close`]，
/// 本函数在 Linux 非测试构建下不被引用，按平台收窄放行 dead_code。
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
pub(super) fn list_codebuddy_cli_pids() -> Vec<u32> {
    #[cfg(target_os = "macos")]
    {
        let self_pid = std::process::id();
        let patterns = [
            "@tencent-ai/codebuddy-code".to_string(),
            "cbc-prewarm".to_string(),
            "/bin/codebuddy".to_string(),
        ];
        process::macos_rows_by_patterns(&patterns)
            .into_iter()
            .filter(|(pid, args)| *pid != self_pid && is_codebuddy_cli_process_args(args))
            .map(|(pid, _)| pid)
            .collect()
    }
    #[cfg(target_os = "windows")]
    {
        match probe_codebuddy_cli() {
            CliProbe::Pids(pids) => pids,
            // 快照拿不到 / 身份无法核实时，列表侧返回空（拒绝由关闭路径给出文案）。
            CliProbe::UnknownIdentity => Vec::new(),
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let self_pid = std::process::id();
        let Some(ancestors) = process::proc_ancestor_pids() else {
            return Vec::new();
        };
        let ctx = CliCtx {
            self_pid,
            ancestors,
        };
        let Ok(rows) = process::collect_proc_rows(self_pid) else {
            return Vec::new();
        };
        plan_cli(&rows, &ctx)
            .targets
            .into_iter()
            .map(|target| target.pid)
            .collect()
    }
}

/// 疑似 CodeBuddy CLI 家族的映像名（node 启动器 / codebuddy 命名 / prewarm 进程）。
///
/// 命令行匹配才是最终判据；这里只圈定「哪些 PID 需要读 PEB」，避免对全表进程做 VM_READ。
///
/// 只有 Windows 走「快照 + PEB」这条路径（macOS 用 `ps` 匹配、Linux 用 `/proc` token
/// 判定），所以本常量按平台收窄：非 Windows 构建里它没有任何调用点，CI 带 `-D warnings`
/// 会把「未使用常量」当错误（2026-12-10 ubuntu/macos job 实测）。
#[cfg(target_os = "windows")]
const CLI_FAMILY_IMAGES: [&str; 4] = [
    "node.exe",
    "codebuddy.exe",
    "codebuddy-cli.exe",
    "cbc-prewarm.exe",
];

/// CLI 进程身份探测结果。
///
/// 仅 Windows 的 `probe_codebuddy_cli` 产出它；macOS/Linux 走各自的匹配口径，不经过本类型。
#[cfg(target_os = "windows")]
pub(super) enum CliProbe {
    /// 命令行可核实的候选 PID。
    Pids(Vec<u32>),
    /// 快照/核实链路整体不可用时的占位结论：保留以兼容拒绝文案与调用方匹配。
    /// `probe_codebuddy_cli` 对单个读不到命令行的进程改为「跳过」而非「拒绝」，
    /// 因此正常路径不再产出本变体；仅快照失败等极端分支可能用到。
    UnknownIdentity,
}

/// 身份无法核实时的拒绝结论；`code` 前缀（`SHIFT-CLI-PROCESS-UNKNOWN`）稳定，
/// 供宿主错误信封按前缀解析（前端过渡口径见 ISS-05 宿主侧说明）。
///
/// 运行路径只有 Windows 用到；单测（`codebuddy_cli::tests::fixtures`）在全部平台校验
/// 前缀与文案，所以按 `windows | test` 收窄（非 Windows 非测试构建会报 unused）。
#[cfg(any(target_os = "windows", test))]
pub(super) fn unknown_identity_refusal() -> String {
    "[SHIFT-CLI-PROCESS-UNKNOWN] 已取消切换：无法核实正在运行的 CodeBuddy CLI 进程身份（命令行读取失败）。本次未关闭进程、未改动认证文件。请在启动 CodeBuddy CLI 的终端里手动退出该进程后重试。".to_string()
}

/// Windows：Toolhelp32 快照 + PEB 命令行核实（无 WMI）。
#[cfg(target_os = "windows")]
fn probe_codebuddy_cli() -> CliProbe {
    let self_pid = std::process::id();
    let images: Vec<String> = CLI_FAMILY_IMAGES
        .iter()
        .map(|name| (*name).to_string())
        .collect();
    let rows = process::snapshot_rows_for_images(&images);
    let mut pids = Vec::new();
    for row in rows {
        if row.pid == self_pid {
            continue;
        }
        // 命令行读不到（32/64 位不匹配、权限不足、内存已回收）时，无法确认它就是 CLI：
        // 跳过该进程，而不是据此拒绝整个切换。第三方沙箱（剪映/豆包等）的 node.exe 常因
        // 权限/位数差异读不到命令行，若据此拒绝会把「宁可错杀」误升级为「切换永久卡死」。
        // 能读出命令行且参数命中 CLI 特征的，才纳入待关闭清单。
        let Some(cmdline) = process::process_command_line(row.pid) else {
            continue;
        };
        if is_codebuddy_cli_process_args(&cmdline) {
            pids.push(row.pid);
        }
    }
    CliProbe::Pids(pids)
}

/// 关闭已列出的 CLI 进程，返回最终残留（复核通过、仍在运行）的 PID。
///
/// 关闭计数只按「列出数 − 残留数」算，不把列出数当成实际关闭数。
/// 仅 macOS / Windows 运行路径调用；Linux 关闭编排走 [`super::linux_close`]，
/// 本函数在 Linux 非测试构建下不被引用，按平台收窄放行 dead_code。
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
pub(super) fn terminate_codebuddy_cli_pids(pids: &[u32]) -> Vec<u32> {
    if pids.is_empty() {
        return Vec::new();
    }
    #[cfg(target_os = "macos")]
    {
        let owned: Vec<String> = std::iter::once("-15".to_string())
            .chain(pids.iter().map(u32::to_string))
            .collect();
        let args: Vec<&str> = owned.iter().map(String::as_str).collect();
        let _ = process::run_cmd_timeout("kill", &args, 10);
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(200));
        }
        process::kill_macos_pids(pids);
        // macOS 没有可靠的 /proc 复核口径：残留探测沿用模式匹配，本轮不扩大范围。
        Vec::new()
    }
    #[cfg(target_os = "windows")]
    {
        // **必须在任何破坏性动作之前**：本工具若从 CodeBuddy 的终端启动，目标就在我们的
        // 祖先链上；它退出会关掉控制台/ConPTY 会话，把本工具一起收走（用不用 `/T` 都一样）。
        // 关闭不阻断切换，所以这里记录原因并跳过关闭，而不是把整次切换判失败；跳过视作
        // 全部残留（关闭数 0）。
        let guard = process::inspect_self(pids);
        match &guard.risk {
            process::SelfTreeRisk::InTargetTree { target_pid } => {
                let message = process::in_target_tree_message("CodeBuddy CLI", *target_pid);
                crate::modules::error_log::record("backend", "跳过关闭 CodeBuddy CLI", &message);
                eprintln!("[codebuddy-cli] close skipped: {message}");
                return pids.to_vec();
            }
            process::SelfTreeRisk::InHostTree {
                host_pid,
                host_name,
            } => {
                let message = process::in_host_tree_message("CodeBuddy CLI", host_name, *host_pid);
                crate::modules::error_log::record("backend", "跳过关闭 CodeBuddy CLI", &message);
                eprintln!("[codebuddy-cli] close skipped: {message}");
                return pids.to_vec();
            }
            process::SelfTreeRisk::Unknown { reason } => {
                let message = process::unknown_ancestors_message("CodeBuddy CLI", reason);
                crate::modules::error_log::record("backend", "跳过关闭 CodeBuddy CLI", &message);
                eprintln!("[codebuddy-cli] close skipped: {message}");
                return pids.to_vec();
            }
            process::SelfTreeRisk::Clear => {}
        }
        let tree_kill = guard.allow_tree_kill();
        for pid in pids {
            let pid_s = pid.to_string();
            let args: &[&str] = if tree_kill {
                &["/PID", &pid_s, "/T"]
            } else {
                &["/PID", &pid_s]
            };
            let _ = process::run_cmd_timeout("taskkill", args, 10);
        }
        let remaining = process::wait_windows_pids_gone(pids, Duration::from_secs(3));
        // CLI 是终端进程，没有可以投 `SC_CLOSE` 的窗口：`window_pids` 传空集 = 残留全部可
        // 强杀（与旧行为等价）。判定仍走 [`process::force_kill_targets`]，与三条 GUI 关闭
        // 路径共用同一份「只强杀无窗口进程」的约束，不在这里另写一份。
        for pid in process::force_kill_targets(&remaining, &[]) {
            let pid_s = pid.to_string();
            let args: &[&str] = if tree_kill {
                &["/PID", &pid_s, "/T", "/F"]
            } else {
                &["/PID", &pid_s, "/F"]
            };
            let _ = process::run_cmd_timeout("taskkill", args, 10);
        }
        let leftover = process::wait_windows_pids_gone(&remaining, Duration::from_secs(2));
        if !leftover.is_empty() {
            // 关闭不阻断切换（见 `close_running_codebuddy_cli` 的契约），所以文案进错误日志
            // 而不是返回值：点名残留 PID，用户可在日志页看到并手动处理。
            let message = process::close_timeout_error_message("CodeBuddy CLI", &leftover, &[]);
            crate::modules::error_log::record("backend", "关闭 CodeBuddy CLI 超时", &message);
            eprintln!("[codebuddy-cli] close timeout: {message}");
        }
        leftover
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        // Linux 走 [`linux_close_cli`] 的核实关闭编排，不经过本函数。
        Vec::new()
    }
}

/// 关闭结果：拒绝时零信号、零状态写入（注入测试用）。
#[cfg_attr(any(target_os = "macos", target_os = "windows"), allow(dead_code))]
pub(super) enum CloseOutcome {
    /// 没有发现需要关闭的 CLI 进程。
    None,
    /// 实际成功终止 `usize` 个进程。
    Closed(usize),
    /// 自检拒绝（祖先链 / 宿主树 / 身份无法核实），未发任何信号、未改状态。
    Refused(String),
}

pub(super) fn close_running_codebuddy_cli() -> CloseOutcome {
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        super::linux_close::close_cli()
    }
    #[cfg(target_os = "macos")]
    {
        let pids = list_codebuddy_cli_pids();
        if pids.is_empty() {
            return CloseOutcome::None;
        }
        let leftover = terminate_codebuddy_cli_pids(&pids);
        let closed = pids.len().saturating_sub(leftover.len());
        if closed == 0 {
            CloseOutcome::None
        } else {
            CloseOutcome::Closed(closed)
        }
    }
    #[cfg(target_os = "windows")]
    {
        match probe_codebuddy_cli() {
            CliProbe::UnknownIdentity => CloseOutcome::Refused(unknown_identity_refusal()),
            CliProbe::Pids(pids) => {
                if pids.is_empty() {
                    return CloseOutcome::None;
                }
                let leftover = terminate_codebuddy_cli_pids(&pids);
                let closed = pids.len().saturating_sub(leftover.len());
                if closed == 0 {
                    CloseOutcome::None
                } else {
                    CloseOutcome::Closed(closed)
                }
            }
        }
    }
}

/// 进程核实快照（dry-run 展示用）：与真实关闭走同一套核实逻辑。
///
/// 字段：`count` / `pids` / `processes`（pid + 脱敏身份名）/ `selfTree`
/// （`clear` = 不在祖先/宿主树；`refused` = 命中祖先或宿主；`unknown` = 探测失败；
/// `unsupported` = 当前平台未接入核实口径）。不含完整路径与命令行原文。
pub fn process_snapshot() -> Value {
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        super::linux_close::snapshot()
    }
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        let pids = list_codebuddy_cli_pids();
        let processes = pids
            .iter()
            .map(|pid| json!({ "pid": pid, "identity": "codebuddy-cli" }))
            .collect::<Vec<_>>();
        json!({
            "count": pids.len(),
            "pids": pids,
            "processes": processes,
            "selfTree": "unsupported",
            "note": "当前平台未接入进程身份核实，计数来自命令行匹配",
        })
    }
}

/// 切换结果文案（唯一构造点）：**始终**说明是否关闭了正在运行的 CLI。
///
/// 有进程 → 报出关闭数量（用户需要知道当前会话被打断）；
/// 无进程 → 明说"未发现"，避免用户以为提示语是模板敷衍。
pub(super) fn region_switch_message(
    variant: WbVariant,
    region_changed: bool,
    closed_count: usize,
) -> String {
    let region = if variant == WbVariant::Ai {
        "国际版"
    } else {
        "国内版"
    };
    match (region_changed, closed_count) {
        (true, 0) => format!("已切换到{region}。未发现正在运行的 CodeBuddy CLI，新开会话即可"),
        (true, closed_count) => format!(
            "已切换到{region}并关闭正在运行的 CodeBuddy CLI（{closed_count} 个进程）。请重新打开 CLI 后再发会话"
        ),
        (false, 0) => {
            "CodeBuddy CLI 默认账号已更新。未发现正在运行的 CodeBuddy CLI，新开会话即可".to_string()
        }
        (false, closed_count) => format!(
            "CodeBuddy CLI 默认账号已更新，并关闭正在运行的 CodeBuddy CLI（{closed_count} 个进程）。请重新打开 CLI 后再发会话"
        ),
    }
}

/// 关闭进程之后发生的失败：CLI 已经退出，但账号没切成功。
///
/// 关闭不可回滚，所以错误必须显式说明"我已经把你的 CLI 关了"——否则用户只会看到
/// "写文件失败"，然后奇怪为什么终端里的会话掉了。无进程可关时不追加这句。
pub(super) fn after_close_error(error: String, closed_count: usize) -> String {
    if closed_count == 0 {
        return error;
    }
    format!("{error}；已关闭 {closed_count} 个正在运行的 CodeBuddy CLI，但账号未切换成功，请重试")
}

/// 切换的写入阶段：**先关闭正在运行的 CLI，再写 `state.json`**。
///
/// 顺序不可互换——先写 state 会留下「新 state + 旧进程仍活」的窗口：旧进程仍持旧 key，
/// 还可能把旧站点缓存写回去。关闭成功与否都不阻断切换（关不掉就只告警计数）。
///
/// 抽成函数只为可测：单测注入 `close` 回调与临时路径，断言关闭发生在写入之前。
pub(super) fn close_then_write_state<F>(
    state_file: &Path,
    content: &str,
    close: F,
) -> Result<(bool, usize), String>
where
    F: FnOnce() -> CloseOutcome,
{
    match close() {
        // 自检拒绝：零信号、零状态写入，直接把拒绝文案交回调用方。
        CloseOutcome::Refused(message) => Err(message),
        CloseOutcome::None => atomic_write(state_file, content)
            .map(|_| (false, 0))
            .map_err(|_| {
                helper_validation_error("状态阶段", "无法写入所选账号状态，请检查文件权限")
            }),
        CloseOutcome::Closed(closed_count) => atomic_write(state_file, content)
            .map(|_| (true, closed_count))
            .map_err(|_| {
                after_close_error(
                    if cfg!(windows) {
                        auth_config_error("状态阶段", "无法写入所选 CLI 账号状态，请检查文件权限")
                    } else {
                        helper_validation_error("状态阶段", "无法写入所选账号状态，请检查文件权限")
                    },
                    closed_count,
                )
            }),
    }
}

/// Windows 写入 settings env 认证；其他平台安装/升级项目提供的 helper。
/// 只有用户显式调用这个命令时才会修改用户级配置。
///
/// 兼容旧版：早期 helper 是 `helper.sh`（bash + python3），若当前配置的是
/// workbuddy-shift 的旧 helper，允许直接原地升级，并清理旧文件。
pub fn install_helper() -> Result<Value, String> {
    if cfg!(windows) {
        return install_env_auth();
    }
    let target = rotate_dir().join(HELPER_FILE);
    let logic_target = rotate_dir().join(LOGIC_FILE);
    let legacy_target = rotate_dir().join(LEGACY_HELPER_FILE);
    let legacy_windows_target = rotate_dir().join(LEGACY_WINDOWS_HELPER_FILE);
    if let Some(current_command) = helper_command() {
        let Some(current) = command_path(&current_command) else {
            return Err("已有其他 CodeBuddy CLI apiKeyHelper 命令；请先确认后再替换".to_string());
        };
        if !same_path(&current, &target, cfg!(windows))
            && !same_path(&current, &legacy_target, cfg!(windows))
            && !same_path(&current, &legacy_windows_target, cfg!(windows))
        {
            return Err("已有其他 CodeBuddy CLI helper；请先确认后再替换".to_string());
        }
    }

    let settings = settings_path();
    let previous_settings = std::fs::read_to_string(&settings).ok();
    let previous_logic = std::fs::read_to_string(&logic_target).ok();
    let mut settings_value = if let Some(content) = previous_settings.as_ref() {
        serde_json::from_str(content).map_err(|_| "CodeBuddy settings.json 不是有效 JSON")?
    } else {
        json!({})
    };
    if !settings_value.is_object() {
        return Err("CodeBuddy settings.json 顶层不是对象".to_string());
    }

    std::fs::create_dir_all(rotate_dir()).map_err(|_| {
        helper_validation_error("安装阶段", "无法创建 helper 目录，请检查用户目录权限")
    })?;
    // 各平台都直接配置这份 helper.cjs。
    atomic_write(&logic_target, STANDARD_HELPER)
        .map_err(|_| helper_validation_error("安装阶段", "无法写入 helper.cjs，请检查文件权限"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::set_permissions(&logic_target, std::fs::Permissions::from_mode(0o700)).is_err()
        {
            restore_file(&logic_target, previous_logic.as_deref());
            return Err(helper_validation_error(
                "安装阶段",
                "无法设置 helper 执行权限",
            ));
        }
    }
    // CodeBuddy 2.138.0 会先将 apiKeyHelper 当作文件路径解析，然后在
    // Windows Git Bash eval 前将 `C:\\...` 归一化为 `C:/...`。这里必须
    // 保持为未引号的绝对路径，否则 CLI 会错将它解析到当前工作目录。
    let configured_target = match configured_helper_path(&target) {
        Ok(path) => path,
        Err(error) => {
            restore_file(&logic_target, previous_logic.as_deref());
            return Err(error);
        }
    };
    let configured_command = configured_target.to_string_lossy().to_string();
    settings_value["apiKeyHelper"] = json!(configured_command);
    let content = match serde_json::to_string_pretty(&settings_value) {
        Ok(content) => content,
        Err(_) => {
            restore_file(&logic_target, previous_logic.as_deref());
            return Err(helper_validation_error(
                "配置阶段",
                "无法生成 CodeBuddy settings.json",
            ));
        }
    };
    if let Some(parent) = settings.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            restore_file(&logic_target, previous_logic.as_deref());
            return Err(helper_validation_error(
                "配置阶段",
                "无法创建 CodeBuddy 配置目录，请检查用户目录权限",
            ));
        }
    }
    if atomic_write(&settings, &content).is_err() {
        restore_file(&logic_target, previous_logic.as_deref());
        return Err(helper_validation_error(
            "配置阶段",
            "无法写入 CodeBuddy settings.json，请检查文件权限",
        ));
    }

    let accounts = account::load_accounts();
    let state = load_state();
    let active_account =
        state_account_index(&state, &accounts).and_then(|(index, _)| accounts.get(index));
    let variant = active_account.map(WbVariant::from_account);
    let validation = active_account
        .ok_or_else(|| {
            helper_validation_error("账号阶段", "当前没有可供 helper 验证的账号，请先添加账号")
        })
        .and_then(|account| validate_helper_for_account(&configured_command, account));
    if let Err(error) = validation {
        restore_file(&settings, previous_settings.as_deref());
        restore_file(&logic_target, previous_logic.as_deref());
        return Err(error);
    }
    if let Some(variant) = variant {
        if let Err(error) = persist_cli_region_env(variant) {
            restore_file(&settings, previous_settings.as_deref());
            restore_file(&logic_target, previous_logic.as_deref());
            return Err(error);
        }
    }

    // 验证通过后再清理旧版 helper.sh，避免失败时破坏旧配置。
    if legacy_target.exists() && legacy_target != target {
        let _ = std::fs::remove_file(&legacy_target);
    }
    if legacy_windows_target.exists() && legacy_windows_target != target {
        let _ = std::fs::remove_file(&legacy_windows_target);
    }

    Ok(json!({
        "ok": true,
        "configured": true,
        "authMode": "api-key-helper",
        "helperPresent": true,
        "helperSupportsAccountIds": true,
        "verified": true,
        "message": "CodeBuddy CLI 认证配置已更新；当前运行会话不会切换，请由 ACP 重新加载会话或重启 CLI 后生效",
    }))
}

/// 把 CodeBuddy CLI 的当前账号设为账号库中的目标账号（手动切换与自动轮换的唯一入口）。
///
/// 顺序固定：**前置校验 → 关闭正在运行的 CLI → 写 `state.json` → 校验 helper/区域环境**。
/// 先关后写是为了维持不变式「活着的 CLI 进程持有的 key == `state.json` 的 activeAccountId」：
/// key 是进程级快照，先写 state 就会留下「新 state + 旧进程仍活」的窗口。
///
/// 两个细节：
/// - 关闭失败 / 没有进程都不阻断切换（只影响返回文案里的数量）；
/// - 关闭**不可回滚**：后续任一阶段失败时，错误里都会说明 CLI 已被关闭。
pub fn switch_active_account(account_id: &str) -> Result<Value, String> {
    if cfg!(windows) {
        ensure_no_process_env_override()?;
    }
    if !cfg!(windows) && helper_migration_required() {
        return Err("检测到旧版 CodeBuddy CLI helper；请先在账号页升级 CLI helper".to_string());
    }
    if !cfg!(windows) && !helper_is_configured() {
        return Err(
            "未检测到 CodeBuddy CLI apiKeyHelper；请先在 ~/.codebuddy/settings.json 配置轮换 helper"
                .to_string(),
        );
    }

    let accounts = account::load_accounts();
    let Some((index, canonical_id)) = account_index(&accounts, account_id) else {
        return Err("账号不存在".to_string());
    };
    let variant = WbVariant::from_account(&accounts[index]);
    ensure_region_env_compatible(variant)?;

    // Windows 先验证并生成完整 settings 值（纯内存，不落盘），避免无效 JSON、
    // 缺失 token 等前置错误造成"CLI 已关、账号没切"。
    let windows_settings = if cfg!(windows) {
        let settings = settings_path();
        let token = settings_account_token(&accounts[index])?;
        let (previous, value) = prepare_settings_env_update(&settings, token, variant)?;
        Some((settings, previous, value, token.to_string()))
    } else {
        None
    };

    // 目录先建好：写 state 是"关进程之后"的事，那一段里不再留失败点。
    std::fs::create_dir_all(rotate_dir()).map_err(|_| {
        if cfg!(windows) {
            auth_config_error("状态阶段", "无法创建 CLI 账号状态目录，请检查用户目录权限")
        } else {
            helper_validation_error("状态阶段", "无法创建 helper 状态目录，请检查用户目录权限")
        }
    })?;

    let previous_state = std::fs::read_to_string(state_path()).ok();
    let switched_at = now_ms();
    let mut state = load_state();
    let previous_variant = current_cli_variant(&accounts, &state);
    state["active"] = json!(index);
    state["activeAccountId"] = json!(canonical_id);
    state["updatedAt"] = json!(switched_at);
    let content = serde_json::to_string_pretty(&state).map_err(|error| error.to_string())?;
    // 顺序关键点：关闭在前、写 state 在后（用例固定这个顺序）。
    let (cli_closed, closed_count) =
        close_then_write_state(&state_path(), &content, close_running_codebuddy_cli)?;

    if let Some((settings, previous_settings, settings_value, token)) = windows_settings {
        if let Err(error) = commit_settings_env_update(
            &settings,
            previous_settings.as_deref(),
            &settings_value,
            &token,
            variant,
        ) {
            restore_file(&state_path(), previous_state.as_deref());
            return Err(after_close_error(error, closed_count));
        }
    } else {
        // helper 校验必须在 state 写完之后：helper 是照 `state.json` 选 token 的，
        // 先校验等于拿旧账号去比对新账号。
        let validation = helper_command()
            .ok_or_else(|| helper_validation_error("配置阶段", "apiKeyHelper 配置为空"))
            .and_then(|command| validate_helper_for_account(&command, &accounts[index]))
            .and_then(|_| persist_cli_region_env(variant));
        if let Err(error) = validation {
            restore_file(&state_path(), previous_state.as_deref());
            return Err(after_close_error(error, closed_count));
        }
    }

    let region_changed = previous_variant != Some(variant);

    // 「最近切换」时间戳（issue #184）：state 与 helper/区域环境都已落盘，切换确实生效后才写。
    // 位置与 `switch::execute` / `codebuddy_ide::switch` 一致——上面任一失败都会提前返回 Err，
    // 那种情况下不记录，避免「提示失败但卡片显示刚切过」。
    // 失败只影响卡片徽标与排序，不得回滚已写入的 state、不得把成功改成报错。
    //
    // 用 `canonical_id`（账号的 `id` 字段）而不是入参 `account_id`：入参允许是 `uid`
    // （见 `account_index`），而 `touch_last_used` 只按 `id` 定位账号。
    let _ = account::touch_last_used(&canonical_id, "cli");

    Ok(json!({
        "ok": true,
        "configured": true,
        "synced": true,
        "verified": true,
        "authMode": if cfg!(windows) { "settings-env" } else { "api-key-helper" },
        "activeIndex": index,
        "activeAccountId": canonical_id,
        "regionChanged": region_changed,
        "cliClosed": cli_closed,
        "closedProcessCount": closed_count,
        "message": region_switch_message(variant, region_changed, closed_count),
    }))
}

//! 进程枚举与关闭：镜像名判定、tasklist/PowerShell 行查询、PID 等待与 close。

#[cfg(target_os = "windows")]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(target_os = "windows")]
use super::super::{
    close_timeout_error_message, close_wait_targets, force_kill_targets,
    post_close_to_visible_windows, utf8_script, visible_window_pids, window_titles,
};
use super::parsing::*;
use super::registry::*;
use super::*;

/// 精确匹配本档位的 WorkBuddy 映像，禁止子串命中其它档位或 workbuddy-shift。
///
/// 这里是**安装/启动名**口径（`WorkBuddy` / `WorkBuddyAI`），用于 exe 文件名校验与
/// 注册表条目解析：`-app` 不属于安装名，否则缓存会被写成版本目录里的子程序。
pub(super) fn is_workbuddy_image_name(name: &str, variant: WbVariant) -> bool {
    let stem = image_stem(image_name_from_path_str(name));
    variant
        .windows_image_names()
        .iter()
        .any(|candidate| stem.eq_ignore_ascii_case(candidate))
}

/// 精确匹配本档位的**运行中**进程映像（含 `WorkBuddy-app`），禁止模糊匹配。
///
/// 只给「进程是否在运行」这条链路用（行过滤 → 页头 / 切号关进程 / 会话门禁 /
/// 清理锁 / 诊断 / 托盘）。负向样本必须保持不命中：`workbuddy-cu`、`workbuddy-cua`、
/// `workbuddy-shift-desktop`、`crashpad_handler`。
pub(super) fn is_workbuddy_process_image_name(name: &str, variant: WbVariant) -> bool {
    let stem = image_stem(image_name_from_path_str(name));
    variant
        .windows_process_image_names()
        .iter()
        .any(|candidate| stem.eq_ignore_ascii_case(candidate))
}

/// 本档位的 Windows 可执行文件名（安装/启动名）。
pub(crate) fn windows_exe_names(variant: WbVariant) -> Vec<String> {
    variant
        .windows_image_names()
        .iter()
        .map(|name| format!("{name}.exe"))
        .collect()
}

/// 本档位**运行中进程**的可执行文件名（含 `-app`），专供 tasklist 映像过滤。
///
/// 与 [`windows_exe_names`] 分开：后者是安装名，任何「拿它去 tasklist 查进程」或
/// 「拿它当启动路径」的调用都不应该看到 `-app`。
pub(crate) fn windows_process_exe_names(variant: WbVariant) -> Vec<String> {
    variant
        .windows_process_image_names()
        .iter()
        .map(|name| format!("{name}.exe"))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowsProcessRow {
    pub(crate) pid: u32,
    pub(crate) name: String,
    pub(crate) exe_path: Option<PathBuf>,
}

/// Windows：执行 PowerShell 并取 stdout。
///
/// 脚本统一经 [`utf8_script`] 前置 UTF-8 输出编码：否则 PowerShell 按控制台代码页
/// （简中 = GBK）写 stdout，含中文的路径会解成 `U+FFFD`，后续 spawn 直接 `os error 3`。
#[cfg(target_os = "windows")]
pub(crate) fn ps_output(script: &str, timeout_secs: u64) -> Option<String> {
    let encoded = utf8_script(script);
    let out = run_cmd_timeout(
        "powershell",
        &["-NoProfile", "-NonInteractive", "-Command", &encoded],
        timeout_secs,
    )?;
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

#[cfg(target_os = "windows")]
pub(crate) fn windows_tasklist_image_rows(image: &str) -> Vec<WindowsProcessRow> {
    let filter = format!("IMAGENAME eq {image}");
    let Some(out) = run_cmd_timeout("tasklist", &["/FI", &filter, "/FO", "CSV", "/NH"], 5) else {
        return Vec::new();
    };
    parse_tasklist_csv(&String::from_utf8_lossy(&out.stdout))
}

/// 无 WMI 首选：Toolhelp32 快照 + 按映像名精确匹配，逐行补全完整路径。
///
/// 供 CodeBuddy CLI / IDE / JetBrains 等探测器替代旧的 `Get-CimInstance Win32_Process`。
/// 快照失败（权限不足 / 句柄耗尽）返回空集合，调用方自行回退
/// [`windows_tasklist_image_rows`] 的 `tasklist` 兜底；映像名按 stem 比较，口径与
/// [`windows_tasklist_image_rows`] 一致。
#[cfg(target_os = "windows")]
pub(crate) fn snapshot_rows_for_images(images: &[String]) -> Vec<WindowsProcessRow> {
    let rows = match toolhelp::snapshot_process_rows() {
        Ok(rows) => rows,
        Err(_) => return Vec::new(),
    };
    rows.into_iter()
        .filter(|row| {
            let stem = row
                .name
                .rsplit('.')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            images.iter().any(|image| {
                let want_stem = image
                    .rsplit('.')
                    .next()
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                stem == want_stem || row.name.eq_ignore_ascii_case(image)
            })
        })
        .map(|row| WindowsProcessRow {
            pid: row.pid,
            name: row.name,
            exe_path: toolhelp::full_process_image_path(row.pid),
        })
        .collect()
}

/// 精确映像名收集本档位 WorkBuddy PID，排除本工具、自身 PID 与 crashpad。
///
/// 用**运行名**（含 `-app`）过滤：国内版真正运行的是 `versions\<ver>\WorkBuddy-app.exe`，
/// 只查安装名会得到空集（本机 2026-11-29 实测）。
///
/// **数据来源是 Toolhelp32 快照**（issue #73 / T15）：一次内核查询拿全表映像名，不起子进程。
/// 只有快照本身拿不到时才退回旧的 `tasklist` 路径（再不行由调用方的 PowerShell 兜底接住）。
#[cfg(target_os = "windows")]
pub(crate) fn windows_workbuddy_process_rows(variant: WbVariant) -> Vec<WindowsProcessRow> {
    match toolhelp::snapshot_image_rows() {
        Ok(images) => toolhelp::workbuddy_rows_from_images(&images, variant),
        Err(_) => {
            // 兜底 1：tasklist 逐个映像名查询（旧实现，慢但兼容权限受限/句柄耗尽的环境）。
            let mut rows = Vec::new();
            for exe in windows_process_exe_names(variant) {
                rows.extend(windows_tasklist_image_rows(&exe));
            }
            let self_pid = std::process::id();
            filter_windows_workbuddy_rows(&rows, variant)
                .into_iter()
                .filter(|r| r.pid != self_pid)
                .collect()
        }
    }
}

/// 同上，但为每行补上**完整路径**（`QueryFullProcessImageNameW`，只对命中的 PID 调用）。
///
/// 供「从运行中客户端反推安装路径」这条链路用；判「在不在跑」不要走这里，
/// 那一步不需要路径，多一次 `OpenProcess` 没有任何收益。
#[cfg(target_os = "windows")]
pub(crate) fn windows_workbuddy_process_rows_with_paths(
    variant: WbVariant,
) -> Vec<WindowsProcessRow> {
    let mut rows = windows_workbuddy_process_rows(variant);
    if !rows.is_empty() {
        for row in &mut rows {
            row.exe_path = toolhelp::full_process_image_path(row.pid);
        }
        return rows;
    }
    // 快照路径上已经确认「没有命中」时，唯一还需要麻烦 PowerShell 的情形是：
    // 快照拿到的是空表且调用方要求路径（客户端可能刚启动，快照恰好在它之前拍的）。
    // 这里保持旧行为：快照不可用 / 无命中时用 PowerShell 再确认一次带 Path 的结果。
    windows_ps_process_rows(variant)
}

/// PowerShell 进程探测脚本：`Id|ProcessName|Path`，一行一个进程。
///
/// **`-Name` 必须是精确名字列表**（[`WbVariant::windows_process_image_names`]，国内版即
/// `WorkBuddy,WorkBuddy-app`）。**不得**写成 `-like "workbuddy*"` / `Where-Object Name -match`
/// 之类的前缀或正则：本机同时存在 `workbuddy-cu`、`workbuddy-cua`（computer-use 插件）、
/// `workbuddy-shift` / `workbuddy-shift-desktop`（本工具）与 `crashpad_handler`，模糊匹配会把
/// 它们当成客户端，进而误判「正在运行」——页头常亮、切号去关别人的进程、会话复制被误拦。
///
/// 抽成独立函数是为了让「脚本里到底写了什么名字」可以被单测断言（真跑 PowerShell 的
/// 探针无法在非 Windows 上执行）。
pub(super) fn windows_ps_process_rows_script(variant: WbVariant) -> String {
    let names = variant.windows_process_image_names().join(",");
    format!(
        "Get-Process -Name {names} -ErrorAction SilentlyContinue | \
         ForEach-Object {{ $p = ''; try {{ $p = $_.Path }} catch {{}}; '{{0}}|{{1}}|{{2}}' -f $_.Id, $_.ProcessName, $p }}"
    )
}

/// 解析 PowerShell 进程探测输出并做精确过滤（含排除本进程）。
///
/// 生产与单测共用这一份：单测喂合成的 `pid|name|path` 行即可覆盖「精确名字命中」与
/// 全部负向样本（`workbuddy-cu` / `workbuddy-cua` / `workbuddy-shift` /
/// `workbuddy-shift-desktop` / `crashpad_handler` / `MyWorkBuddy-app` /
/// `notworkbuddy-app` / `WorkBuddy Helper`），不需要真的起 PowerShell。
pub(super) fn workbuddy_rows_from_ps_stdout(
    stdout: &str,
    variant: WbVariant,
) -> Vec<WindowsProcessRow> {
    let self_pid = std::process::id();
    filter_windows_workbuddy_rows(&parse_windows_process_rows(stdout), variant)
        .into_iter()
        .filter(|r| r.pid != self_pid)
        .collect()
}

/// 「WorkBuddy 是否在运行」的两段式判定：tasklist 优先，**仅在未命中时**用 PowerShell 兜底。
///
/// # 为什么只在未命中时兜底
///
/// 页头每几秒轮询一次这条链路。`tasklist` 命中时（绝大多数情况）再挂一个 PowerShell 冷启动
/// （实测 200~600ms）纯属浪费，会让页头明显变慢。而要修的故障只有一边：`tasklist`
/// 在部分机器 / 负载下偶发返回**空集** → 假阴性（页头误报「未运行」；更严重的是切号据此
/// 跳过「关闭客户端」，随后的会话文件复制会在客户端持锁时失败）。所以只补假阴性，
/// 「运行中」的判定路径一字未改。
///
/// # 可测性
///
/// 外部进程调用通过 `ps_stdout` 闭包注入：`None` = PowerShell 不可用 / 超时 / 起不来；
/// `Some(stdout)` = 原始输出，走与生产完全相同的解析 + 精确过滤
/// （[`workbuddy_rows_from_ps_stdout`]）。三种必须覆盖的情形都在单测里：
/// tasklist 空 + PS 命中 → `true`；tasklist 空 + PS 失败 → `false`（回落 tasklist 结论）；
/// tasklist 命中 → 不调用 PS。
///
/// 任何情况下都不返回 `Err`、不 panic、不阻塞调用方超过 `ps_stdout` 自身的超时。
pub(super) fn workbuddy_running_with(
    variant: WbVariant,
    tasklist_rows: &[WindowsProcessRow],
    ps_stdout: impl FnOnce() -> Option<String>,
) -> bool {
    if !tasklist_rows.is_empty() {
        return true;
    }
    match ps_stdout() {
        Some(stdout) => !workbuddy_rows_from_ps_stdout(&stdout, variant).is_empty(),
        // PowerShell 不可用 / 超时 / 起不来 → 回落 tasklist 的结论（未运行）。
        None => false,
    }
}

/// PowerShell 侧再查一次进程（带 `Path`），供「tasklist 取不到」时兜底。
///
/// 两条独立来源是有意的：`tasklist /FI IMAGENAME` 在进程刚换代、权限受限或
/// 本地化输出异常时可能为空，而关进程与取 exe 路径都仍然需要 PID。
#[cfg(target_os = "windows")]
pub(crate) fn windows_ps_process_rows_with_timeout(
    variant: WbVariant,
    timeout_secs: u64,
) -> Vec<WindowsProcessRow> {
    let Some(stdout) = ps_output(&windows_ps_process_rows_script(variant), timeout_secs) else {
        return Vec::new();
    };
    workbuddy_rows_from_ps_stdout(&stdout, variant)
}

/// 兜底探测的默认时间预算（秒）：关进程 / 取 exe 路径这条链路可以等满 5s。
#[cfg(target_os = "windows")]
pub(crate) fn windows_ps_process_rows(variant: WbVariant) -> Vec<WindowsProcessRow> {
    windows_ps_process_rows_with_timeout(variant, 5)
}

/// 「运行中」判定专用时间预算（秒）。
///
/// **硬上限 3s**：页头轮询走这条路径（tasklist 假阴性时每轮都会起一个 PowerShell），
/// 再长会把页头渲染拖到秒级。`run_cmd_timeout` 到点即 kill 子进程并返回 `None`，
/// 不会留下挂死的 PowerShell。
#[cfg(target_os = "windows")]
pub(super) const PS_RUNNING_PROBE_TIMEOUT_SECS: u64 = 3;

/// 同一进程内只记一次「tasklist 假阴性被兜住」的日志：页头轮询会让它每几秒触发一次，
/// 不加闸门会把 `error.log`（环形 200 行）刷满。
#[cfg(target_os = "windows")]
static PS_RUNNING_RESCUE_LOGGED: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "windows")]
fn log_ps_running_rescue(variant: WbVariant) {
    if PS_RUNNING_RESCUE_LOGGED.swap(true, Ordering::Relaxed) {
        return;
    }
    crate::modules::error_log::record(
        "backend",
        "tasklist 未命中，PowerShell 兜底确认 WorkBuddy 正在运行",
        &format!("variant={variant:?}（本进程内只记一次，供事后解释页头延迟）"),
    );
}

/// 「WorkBuddy 是否在运行」：Toolhelp32 快照优先，**快照拿不到时**才退回 tasklist → PowerShell。
///
/// # 为什么「快照为空」不再触发 PowerShell 兜底
///
/// 旧的 `tasklist` 路径有个真实故障：它偶发返回空集（假阴性），于是补了一层「空就用
/// PowerShell 再确认」。但页头每几秒轮询一次，客户端**没在跑**的机器上「空」是常态——
/// 结果每轮都挂一个 PowerShell 冷启动（实测 200~600ms），任务管理器里全是短命进程
/// （issue #73 正是这么报上来的）。
///
/// Toolhelp32 快照不经过外部命令，不存在那种「命令本身没起来」导致的假阴性：拍到了就是
/// 拍到了，表里没有就是没在跑。因此兜底条件收窄为「快照调用失败」（权限异常、句柄耗尽等）。
///
/// # 可测性
///
/// 判定逻辑全在 [`toolhelp::workbuddy_running_decision`] 与 [`workbuddy_running_with`] 里，
/// 这两处都能在非 Windows 上跑单测；这里只负责真的调 Win32 与真的起 PowerShell。
#[cfg(target_os = "windows")]
pub(crate) fn windows_workbuddy_running(variant: WbVariant) -> bool {
    let snapshot = toolhelp::snapshot_image_rows().map_err(|_| ());
    let degraded_hit = std::cell::Cell::new(false);
    let running = toolhelp::workbuddy_running_decision(variant, snapshot, || {
        let tasklist_rows = windows_workbuddy_process_rows(variant);
        let hit = workbuddy_running_with(variant, &tasklist_rows, || {
            ps_output(
                &windows_ps_process_rows_script(variant),
                PS_RUNNING_PROBE_TIMEOUT_SECS,
            )
        });
        degraded_hit.set(hit && tasklist_rows.is_empty());
        hit
    });
    // 只有「快照不可用 → tasklist 空 → PowerShell 命中」值得记：它证明这条兜底链真的救过一次。
    if degraded_hit.get() {
        log_ps_running_rescue(variant);
    }
    running
}

/// 某 PID 是否还活着（关进程后的等待循环每 500ms 调一次）。
///
/// 走 Toolhelp32 快照（issue #73 / T15）：旧实现每次都要起一个 `tasklist`，等进程退出的
/// 十几轮下来就是十几个子进程；快照是一次内核查询。快照失败时退回 `tasklist`，且与旧行为
/// 一致——**查询失败按「仍存活」处理**（宁可多等一轮，也不要把没退干净的进程当已退出）。
#[cfg(target_os = "windows")]
pub(super) fn is_windows_pid_running(pid: u32) -> bool {
    match toolhelp::snapshot_image_rows() {
        Ok(images) => images.iter().any(|(row_pid, _)| *row_pid == pid),
        Err(_) => {
            let filter = format!("PID eq {pid}");
            match run_cmd_timeout("tasklist", &["/FI", &filter, "/FO", "CSV", "/NH"], 5) {
                Some(out) => parse_tasklist_csv(&String::from_utf8_lossy(&out.stdout))
                    .iter()
                    .any(|r| r.pid == pid),
                None => true,
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn wait_windows_pids_gone(pids: &[u32], timeout: Duration) -> Vec<u32> {
    if pids.is_empty() {
        return Vec::new();
    }
    let deadline = Instant::now() + timeout;
    loop {
        let alive: Vec<u32> = pids
            .iter()
            .copied()
            .filter(|pid| is_windows_pid_running(*pid))
            .collect();
        if alive.is_empty() || Instant::now() >= deadline {
            return alive;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn existing_windows_drives() -> Vec<char> {
    ('A'..='Z')
        .filter(|c| Path::new(&format!(r"{c}:\")).exists())
        .collect()
}

/// 运行中客户端的 exe 路径（**只返回安装/启动器路径**）。
///
/// 命中 `versions\<ver>\<Name>-app.exe` 时先映射回 `<root>\<Name>.exe` 再返回：
/// 调用方会把它写进 `workbuddy_exe.json` 缓存，缓存若变成 `-app` 就绕过了启动器的
/// 版本管理（升级后仍指向旧版本目录）。
///
/// 启动器缺失时映射返回 `None`，此处退回原路径继续走 [`is_existing_workbuddy_exe`]
/// 的安装名校验——`-app` 不是安装名，因此该行被跳过，解析继续走缓存 / 注册表 / 兜底候选，
/// **不会**把 `-app` 写进缓存。
#[cfg(target_os = "windows")]
pub(super) fn windows_running_workbuddy_exe(variant: WbVariant) -> Option<PathBuf> {
    // Toolhelp32 快照 + `QueryFullProcessImageNameW`（issue #73 / T15）；后者拿不到权限时
    // 该行 `exe_path` 为 `None`，外层会退回 PowerShell 带 Path 的兜底探测。
    for row in windows_workbuddy_process_rows_with_paths(variant) {
        let Some(p) = row.exe_path else {
            continue;
        };
        let resolved = launcher_from_running_exe(&p).unwrap_or(p);
        if is_existing_workbuddy_exe(&resolved, variant) {
            return Some(resolved);
        }
    }
    None
}

/// 对 `target_pid` 用 `/T` 会不会把本进程一起杀掉。
///
/// 判据：`target_pid` 出现在本进程的祖先链上。
///
/// **注意这只是第二道闸门**：真正决定「要不要在动手之前放弃」的是
/// [`self_tree_risk`]（fail-closed，见 `windows::self_guard`）。历史上这里曾是**唯一**
/// 的保护，且祖先链取不到时返回空集（fail-open）——2026-11-23 与 2026-11-29 两次
/// 「WorkBuddy 与 WorkBuddy Shift 一起消失」都发生在那一版上。现在即使走到这里，
/// 目标也已被证明不在祖先链上，命中只可能是探测期间进程树发生了变化，宁可少杀。
pub(super) fn tree_kill_hits_self(target_pid: u32, ancestors: &[u32]) -> bool {
    ancestors.contains(&target_pid)
}

/// 优雅关闭 WorkBuddy → 超时只强杀无窗口残留 → 报错点名残留 PID（+ 窗口标题）。
///
/// **为什么不是对每个 PID 直接 `taskkill /PID /T`**：不带 `/F` 时它只对「有窗口」的进程
/// 有效——对没有窗口的子进程只回一行「只能强制终止」，而这些子进程并不是真正要关的主
/// 窗口；主窗口本身则要靠目标进程自己走保存/退出流程。所以：
/// - 有可见窗口的 PID → 投 `SC_CLOSE`（等价用户点 ✕，保存提示由目标进程自己弹），
///   **不再**对它发 `taskkill /T`；
/// - 没有可见窗口的 PID → 保持旧行为，`taskkill /PID /T`（不带 `/F`）。
///
/// 超时后的 `/F` **只允许**打给「此刻仍没有可见窗口」的残留 PID（[`force_kill_targets`]）：
/// 对有窗口的进程强杀会丢用户未保存的内容，宁可超时报错让用户自己处理。
///
/// **第一件事是自我安全检查**（[`inspect_self`]）：证明不了「关这些目标不会把本进程也
/// 结束」就在动任何进程之前返回可读错误，见 `windows::self_guard` 的文件头。
#[cfg(target_os = "windows")]
pub(crate) fn close_workbuddy_windows(variant: WbVariant, timeout_secs: i64) -> Result<(), String> {
    let mut rows = windows_workbuddy_process_rows(variant);
    if rows.is_empty() {
        // 「tasklist 为空」不等于「没在运行」：切换账号时直接返回 Ok 会让客户端继续跑，
        // 新认证写下去也不生效。这里再用 PowerShell 独立确认一次，仍为空才认定未运行。
        rows = windows_ps_process_rows(variant);
    }
    if rows.is_empty() {
        return Ok(());
    }
    let pids: Vec<u32> = rows.iter().map(|r| r.pid).collect();
    let product = product_name(variant);

    // ---------------- 自我保护：先证明「关这些目标不会把本进程也关掉」，再动手 ----------
    //
    // **必须在任何破坏性动作之前**：旧实现把祖先链判定放在 SC_CLOSE 之后，判定再准也
    // 来不及 —— 真正致命的是「目标正常退出 → 它持有的 Job / 控制台会话被关」，
    // 那条链与我们用不用 `/T` 无关（详见 `windows::self_guard` 文件头）。
    let guard = inspect_self(&pids);
    match &guard.risk {
        SelfTreeRisk::InTargetTree { target_pid } => {
            let ancestors = guard.ancestors_or_empty();
            record_refusal_in_target_tree(*target_pid, ancestors, guard.in_job);
            return Err(in_target_tree_message(product, *target_pid));
        }
        SelfTreeRisk::InHostTree {
            host_pid,
            host_name,
        } => {
            record_refusal_in_host_tree(
                *host_pid,
                host_name,
                guard.ancestors_or_empty(),
                guard.in_job,
            );
            return Err(in_host_tree_message(product, host_name, *host_pid));
        }
        SelfTreeRisk::Unknown { reason } => {
            record_refusal_unknown(reason, guard.in_job);
            return Err(unknown_ancestors_message(product, reason));
        }
        // 已证明安全：继续按原策略关进程。在 Job 内时降级为「只结束目标进程本身」。
        SelfTreeRisk::Clear => {
            if guard.in_job {
                record_in_job_degrade(guard.ancestors_or_empty());
            }
        }
    }
    let tree_kill = guard.allow_tree_kill();

    let window_pids = visible_window_pids(&pids);
    for pid in &window_pids {
        // 返回值只表示「有没有命中窗口」：集合已经算过，这里忽略即可。
        let _ = post_close_to_visible_windows(*pid);
    }
    // `/T` 会连子进程一起收。上面已证明目标都不在我们的祖先链上，这里再兜一层：
    // 探测与投递之间进程树可能变化，命中就只杀目标 PID 本身。
    let ancestors = guard.ancestors_or_empty();
    let tree_kills_self = |pid: u32| tree_kill_hits_self(pid, ancestors);
    // 没有可见窗口的 PID 走旧行为（不带 `/F` 的 `/T`）。集合与「允许强杀的 PID」同源，
    // 故复用 [`force_kill_targets`]，不另写一份「pids - window_pids」。
    for pid in force_kill_targets(&pids, &window_pids) {
        let pid_s = pid.to_string();
        if tree_kill && !tree_kills_self(pid) {
            let _ = run_cmd_timeout("taskkill", &["/PID", &pid_s, "/T"], 10);
        } else {
            let _ = run_cmd_timeout("taskkill", &["/PID", &pid_s], 10);
        }
    }

    let started = Instant::now();
    let timeout = Duration::from_secs(timeout_secs.max(1) as u64);
    let graceful_budget = Duration::from_secs(8).min(timeout);
    // 等待判据收窄到「仍持有可见窗口的 PID」：后台子进程不参与落盘，等它们只会把
    // 「已经关掉了」误判成「等待退出超时」。
    let wait_targets = close_wait_targets(&pids, &window_pids);
    let remaining = wait_windows_pids_gone(&wait_targets, graceful_budget);
    if remaining.is_empty() {
        return Ok(());
    }

    // 重新探测而不是复用上面的 `window_pids`：窗口可能是在上一轮探测之后才建出来的。
    let still_windowed = visible_window_pids(&remaining);
    for pid in force_kill_targets(&remaining, &still_windowed) {
        let pid_s = pid.to_string();
        if tree_kill && !tree_kills_self(pid) {
            let _ = run_cmd_timeout("taskkill", &["/PID", &pid_s, "/T", "/F"], 10);
        } else {
            let _ = run_cmd_timeout("taskkill", &["/PID", &pid_s, "/F"], 10);
        }
    }
    let rest = timeout
        .saturating_sub(started.elapsed())
        .max(Duration::from_secs(1));
    let leftover = wait_windows_pids_gone(&remaining, rest);
    if leftover.is_empty() {
        return Ok(());
    }
    let titles = window_titles(&leftover);
    Err(close_timeout_error_message(product, &leftover, &titles))
}

#[cfg(test)]
mod self_tree_guard_tests {
    use super::*;

    /// `/T` 的二次闸门：只在目标**不是**我们的祖先时才允许。
    ///
    /// 主判定已经前移到 [`self_tree_risk`]（fail-closed，`windows::self_guard`），
    /// 这里保留的是「探测与投递之间进程树变化」的兜底。空祖先链在走到这里之前就会被
    /// [`self_tree_risk`] 判成 `Unknown` 并拒绝，所以这里的空集分支只表示「没有已知祖先」。
    #[test]
    fn tree_kill_is_refused_only_when_target_is_our_ancestor() {
        let ancestors = [4242, 1000, 4];
        assert!(tree_kill_hits_self(4242, &ancestors), "父进程必须命中");
        assert!(tree_kill_hits_self(4, &ancestors), "更上层祖先也要命中");
        assert!(
            !tree_kill_hits_self(9999, &ancestors),
            "无关进程应继续用 /T"
        );
        assert!(
            !tree_kill_hits_self(4242, &[]),
            "空链只表示没有已知祖先；拒绝决策不在这里做"
        );
    }
}

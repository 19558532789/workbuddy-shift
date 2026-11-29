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

/// 精确映像名收集本档位 WorkBuddy PID，排除本工具、自身 PID 与 crashpad。
///
/// 用**运行名**（含 `-app`）过滤：国内版真正运行的是 `versions\<ver>\WorkBuddy-app.exe`，
/// 只查安装名会得到空集（本机 2026-11-29 实测）。
#[cfg(target_os = "windows")]
pub(crate) fn windows_workbuddy_process_rows(variant: WbVariant) -> Vec<WindowsProcessRow> {
    let self_pid = std::process::id();
    let mut rows = Vec::new();
    for exe in windows_process_exe_names(variant) {
        rows.extend(windows_tasklist_image_rows(&exe));
    }
    filter_windows_workbuddy_rows(&rows, variant)
        .into_iter()
        .filter(|r| r.pid != self_pid)
        .collect()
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

/// Windows「WorkBuddy 是否在运行」：tasklist 优先，未命中时才用 PowerShell 兜底。
///
/// 与 [`workbuddy_running_with`] 的关系：这里负责真的起进程，判定逻辑全在那边。
#[cfg(target_os = "windows")]
pub(crate) fn windows_workbuddy_running(variant: WbVariant) -> bool {
    let tasklist_rows = windows_workbuddy_process_rows(variant);
    let running = workbuddy_running_with(variant, &tasklist_rows, || {
        ps_output(
            &windows_ps_process_rows_script(variant),
            PS_RUNNING_PROBE_TIMEOUT_SECS,
        )
    });
    // 只有「tasklist 空 → PowerShell 命中」值得记：它证明假阴性真实发生过，
    // 正是此前页头误报未运行 / 切号跳过关客户端的原因。
    if running && tasklist_rows.is_empty() {
        log_ps_running_rescue(variant);
    }
    running
}

#[cfg(target_os = "windows")]
pub(super) fn is_windows_pid_running(pid: u32) -> bool {
    let filter = format!("PID eq {pid}");
    match run_cmd_timeout("tasklist", &["/FI", &filter, "/FO", "CSV", "/NH"], 5) {
        Some(out) => parse_tasklist_csv(&String::from_utf8_lossy(&out.stdout))
            .iter()
            .any(|r| r.pid == pid),
        None => true,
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
    for row in windows_ps_process_rows(variant) {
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
/// 本进程的祖先 PID 链（父 → 祖父 → …，不含自身）。
///
/// 用途只有一个：`taskkill /T` 会连子树一起收，如果某个待杀目标是我们的祖先，
/// 整棵树就把本工具也杀了。见 [`tree_kill_hits_self`]。
///
/// 用 `Win32_Process` 逐级上溯而不是一次性拉全表：只读几条记录，代价可忽略；
/// 取不到（PowerShell 不可用、超时）时返回空集，等价于「不做保护、维持旧行为」。
#[cfg(target_os = "windows")]
fn own_ancestor_pids() -> Vec<u32> {
    let self_pid = std::process::id();
    let script = format!(
        "$p = Get-CimInstance Win32_Process -Filter \"ProcessId = {self_pid}\" -ErrorAction SilentlyContinue; \
         for ($i = 0; $i -lt 32 -and $p; $i++) {{ \
           $parent = $p.ParentProcessId; \
           if (-not $parent) {{ break }}; \
           $parent; \
           $p = Get-CimInstance Win32_Process -Filter \"ProcessId = $parent\" -ErrorAction SilentlyContinue \
         }}"
    );
    let Some(stdout) = ps_output(&script, 5) else {
        return Vec::new();
    };
    parse_pid_lines(&stdout)
}

/// 从「一行一个 PID」的输出里取 PID（去重、丢 0、忽略非数字噪声）。
fn parse_pid_lines(stdout: &str) -> Vec<u32> {
    let mut out = Vec::new();
    for token in stdout.split_whitespace() {
        if let Ok(pid) = token.trim().parse::<u32>() {
            if pid != 0 && !out.contains(&pid) {
                out.push(pid);
            }
        }
    }
    out
}

/// 对 `target_pid` 用 `/T` 会不会把本进程一起杀掉。
///
/// 判据：`target_pid` 出现在本进程的祖先链上。命中时必须退化成「只杀该 PID」，
/// 否则切换会在关 WorkBuddy 那一步把自己也结束，留下「两个应用一起消失」的现象
/// （2026-11-23 从 WorkBuddy 内置终端启动本工具时实际发生）。
pub(super) fn tree_kill_hits_self(target_pid: u32, ancestors: &[u32]) -> bool {
    ancestors.contains(&target_pid)
}

/// 记录一次「为避免自杀而降级」的处置，便于事后从 error.log 解释行为差异。
#[cfg(target_os = "windows")]
fn record_self_tree_guard(target_pid: u32) {
    crate::modules::error_log::record(
        "backend",
        "关闭 WorkBuddy 时命中自我保护：改为只杀目标进程，不带 /T",
        &format!("target_pid={target_pid}（本进程在它的子树里）"),
    );
}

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

    let window_pids = visible_window_pids(&pids);
    for pid in &window_pids {
        // 返回值只表示「有没有命中窗口」：集合已经算过，这里忽略即可。
        let _ = post_close_to_visible_windows(*pid);
    }
    // `/T` 会连子进程一起收。若本进程恰好是某个目标的**子孙**（例如从 WorkBuddy
    // 内置终端启动本工具），整棵树就把自己也杀了 —— 切换会停在半路，用户看到的是
    // 「WorkBuddy 和 WorkBuddy Shift 一起消失」。这种情形退化为只杀目标 PID 本身：
    // 目标仍是同一个进程，只是不连带它的子树，我们至少能活到把认证写完。
    let ancestors = own_ancestor_pids();
    let tree_kills_self = |pid: u32| tree_kill_hits_self(pid, &ancestors);
    // 没有可见窗口的 PID 走旧行为（不带 `/F` 的 `/T`）。集合与「允许强杀的 PID」同源，
    // 故复用 [`force_kill_targets`]，不另写一份「pids - window_pids」。
    for pid in force_kill_targets(&pids, &window_pids) {
        let pid_s = pid.to_string();
        if tree_kills_self(pid) {
            record_self_tree_guard(pid);
            let _ = run_cmd_timeout("taskkill", &["/PID", &pid_s], 10);
        } else {
            let _ = run_cmd_timeout("taskkill", &["/PID", &pid_s, "/T"], 10);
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
        if tree_kills_self(pid) {
            let _ = run_cmd_timeout("taskkill", &["/PID", &pid_s, "/F"], 10);
        } else {
            let _ = run_cmd_timeout("taskkill", &["/PID", &pid_s, "/T", "/F"], 10);
        }
    }
    let rest = timeout
        .saturating_sub(started.elapsed())
        .max(Duration::from_secs(1));
    let leftover = wait_windows_pids_gone(&remaining, rest);
    if leftover.is_empty() {
        return Ok(());
    }
    let product = variant
        .windows_image_names()
        .first()
        .copied()
        .unwrap_or("WorkBuddy");
    let titles = window_titles(&leftover);
    Err(close_timeout_error_message(product, &leftover, &titles))
}

#[cfg(test)]
mod self_tree_guard_tests {
    use super::*;

    /// `/T` 只在目标**不是**我们的祖先时才允许：否则杀树会连本进程一起收。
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
            "取不到祖先链时维持旧行为（不做保护），不能因为查询失败就放弃关进程"
        );
    }

    /// 上溯命令的输出可能带空行、重复 PID 与非数字噪声，解析要稳。
    #[test]
    fn parse_pid_lines_dedupes_and_drops_noise() {
        assert_eq!(
            parse_pid_lines("1234\r\n5678\r\n\r\n1234\r\nabc\r\n0\r\n"),
            vec![1234, 5678]
        );
        assert_eq!(parse_pid_lines(""), Vec::<u32>::new());
        assert_eq!(parse_pid_lines("not-a-pid"), Vec::<u32>::new());
    }
}

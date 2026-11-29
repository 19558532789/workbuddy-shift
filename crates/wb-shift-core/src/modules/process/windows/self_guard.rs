//! 关进程前的**自我保护**：证明「关掉这些目标不会把本进程自己也关掉」。
//!
//! # 为什么需要这一层（2026-11-29 复盘）
//!
//! `taskkill /T` 会连子树一起收，所以历史上加过一道降级：目标是我们的祖先时不带 `/T`。
//! 两次实测（2026-11-23、2026-11-29）都出现「WorkBuddy 与 WorkBuddy Shift 一起消失」，而
//! `error.log` 的最后一条正是那句降级记录 —— 说明**降级本身不足以保命**：
//!
//! 1. 真正致命的不是「我们怎么杀」，而是**目标自己怎么退**。`SC_CLOSE`（等价用户点 ✕）
//!    让客户端走正常退出流程，而客户端退出会关掉它持有的 **Job 对象**
//!    （Chromium 系家族的 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`）与它所在的控制台/ConPTY
//!    会话；从它那里启动的本工具若在里面，会被系统一起收掉，`/T` 用不用都一样。
//! 2. 祖先链探测原来是 **fail-open** 的：探测超时/不可用 → 返回空集 → 「没有祖先」
//!    → 判定全 false → 照旧 `/T`，而且不写任何日志（静默）。
//! 3. 顺序也不对：`SC_CLOSE` 投递在祖先链判定**之前**，判定再准也来不及。
//!
//! 所以本模块把「安全证明」前移到**任何破坏性动作之前**，并改成 fail-closed：
//! 证明不了安全就拒绝，把「两个应用凭空一起消失」换成「明确告诉用户怎么修」。
//!
//! # 为什么祖先链用进程内快照，而不是 PowerShell
//!
//! fail-closed 之后「探测失败」= 拒绝切号，所以探测**不能**依赖外部进程：
//! `Get-CimInstance Win32_Process` 单次 1220–1478 ms（本机 2026-11-29 实测）且有超时，
//! 慢机器、组策略/杀软禁用 PowerShell 时会从「偶发双杀」变成「所有用户永久切不了号」。
//! 改用 `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS)` + `Process32FirstW/NextW` 后，
//! 一次快照读完整张进程表，本机 debug 构建实测 9.2 ms（同一份祖先链改用 CIM 查询是
//! 1220–1478 ms），且不依赖任何外部程序与用户策略。
//!
//! # 为什么「拒绝」而不是「先脱离再关」
//!
//! 三条备选都评估过，目前在 Windows 上都不成立，故本轮只做「可解释的失败」：
//!
//! - **运行时脱离 Job**：Windows 没有「退出 Job」的 API；只能在**创建时**用
//!   `CREATE_BREAKAWAY_FROM_JOB`，而那要求目标 Job 带 `JOB_OBJECT_LIMIT_BREAKAWAY_OK`。
//!   客户端（Chromium 系）的 Job 是为 `KILL_ON_JOB_CLOSE` 建的，不保证带 breakaway；
//!   拿不到就直接 `CreateProcess` 失败（`ERROR_ACCESS_DENIED`）。
//! - **托管给一次性子进程**：子进程**默认继承父进程的 Job**，宿主 Job 关闭时它和父进程一起
//!   死；它死了以后没人写回认证、没人拉起客户端 —— 切换会**更**彻底地停在中途。
//! - **清掉 Job 的 `KILL_ON_JOB_CLOSE`**：需要 Job 句柄，而客户端建的是**匿名** Job；
//!   `IsProcessInJob` 只回答布尔值，拿不到句柄。
//!
//! 结论：本进程处在客户端进程树/Job 内时，唯一能保证「不把两个应用一起干掉」的行为就是
//! **什么都不做**，并把原因与修法说清楚。拒绝发生在关进程与写回认证之前，客户端仍在运行、
//! 认证未被改动，用户从开始菜单/快捷方式重开本工具即可正常切号。

use crate::modules::variant::WbVariant;

/// 祖先链最多上溯层数：既防止异常数据导致死循环，也覆盖到 `explorer.exe → …` 的常见深度。
///
/// `pub(crate)` 只为单测能断言「超深链被截断」；生产侧没有第二处消费方。
pub(crate) const MAX_ANCESTOR_DEPTH: usize = 32;

/// `PROCESSENTRY32W::szExeFile` 的定长缓冲（`MAX_PATH`），只用于对齐结构体布局。
const EXE_FILE_CHARS: usize = 260;

/// `CreateToolhelp32Snapshot` 的失败返回值。
const INVALID_HANDLE_VALUE: isize = -1;

/// `TH32CS_SNAPPROCESS`：快照包含全系统进程，且每条都带 `th32ParentProcessID`。
const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;

/// `Process32NextW` 走到表尾时 `GetLastError` 的取值 —— 属正常结束，不是失败。
const ERROR_NO_MORE_FILES: u32 = 18;

/// 关进程前的自检结论。
///
/// 只有 [`SelfTreeRisk::Clear`] 允许继续关进程；其余两种都必须**在动手之前**中止，
/// 否则「切换停在中途 + 两个应用一起消失」会重演。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SelfTreeRisk {
    /// 祖先链可用且不含任何待关目标 → 关进程不会连带本进程。
    Clear,
    /// 某个待关目标就是本进程的祖先（可证明）→ 关它会把本进程一起收掉。
    InTargetTree { target_pid: u32 },
    /// 拿不到祖先链 → **无法证明安全**，按 fail-closed 处理。
    Unknown { reason: String },
}

/// 自检判定（**纯函数**，进程快照探测在调用方）。
///
/// 语义边界：
/// - `pids` 为空 = 根本没有要关的目标 → [`SelfTreeRisk::Clear`]（无破坏性动作）；
/// - `ancestors` 为 `None`（探测失败：快照句柄无效 / 首条读不到 / 遍历出错）→
///   [`SelfTreeRisk::Unknown`]；
/// - `ancestors` 为空集 → 同样 [`SelfTreeRisk::Unknown`]：快照可用却一条父进程都没拿到，
///   只可能是本进程已脱离（父进程记录被回收）或权限异常，不能当成「我没有祖先」；
/// - 命中时返回**第一个**命中的目标（保持 `pids` 顺序），便于复现到底是谁的子树。
pub(crate) fn self_tree_risk(pids: &[u32], ancestors: Option<&[u32]>) -> SelfTreeRisk {
    if pids.is_empty() {
        return SelfTreeRisk::Clear;
    }
    let Some(chain) = ancestors else {
        return SelfTreeRisk::Unknown {
            reason: "进程快照不可用（Toolhelp32 快照创建或遍历失败）".to_string(),
        };
    };
    if chain.is_empty() {
        return SelfTreeRisk::Unknown {
            reason: "进程快照里没有本进程的父进程记录".to_string(),
        };
    }
    match pids.iter().find(|pid| chain.contains(pid)) {
        Some(pid) => SelfTreeRisk::InTargetTree { target_pid: *pid },
        None => SelfTreeRisk::Clear,
    }
}

/// 本次关闭是否允许用 `taskkill /T`（连子树一起收）。
///
/// 只有「已证明安全」且「不在任何 Job 内」才允许：
///
/// - 已证明安全 = 目标都不在我们的祖先链上，`/T` 收不到我们；
/// - 不在 Job 内 = 没有「宿主退出就把成员一起收掉」这条旁路。
///
/// 为什么 Job 成员资格只用于**禁用 `/T`**、不作为独立拒绝条件：Job 是通用机制，
/// Windows Terminal / IDE / 任务计划都可能把本工具放进一个与客户端无关的 Job；
/// 仅凭「在 Job 内」就拒绝切号会把正常场景判死。真正的拒绝条件是「目标就是我们的祖先」
/// 或「证明不了」，两者都由 [`self_tree_risk`] 给出。
pub(crate) fn allow_tree_kill(risk: &SelfTreeRisk, in_job: bool) -> bool {
    matches!(risk, SelfTreeRisk::Clear) && !in_job
}

/// `IsProcessInJob` 的调用结果 → 「是否必须按 Job 内处理」。
///
/// 调用**失败**一律保守当成「在 Job 内」：拿不到答案不等于安全 —— 这正是本缺陷里
/// fail-open 的直接教训。
pub(crate) fn in_job_from_probe(call_ok: bool, value: bool) -> bool {
    !call_ok || value
}

/// 本进程当前是否属于某个 Job 对象。
#[cfg(target_os = "windows")]
pub(crate) fn self_in_job_object() -> bool {
    /// `GetCurrentProcess` 的伪句柄（-1），直接用常量避免再声明一次 FFI。
    const CURRENT_PROCESS: isize = -1;
    let mut value = 0i32;
    // SAFETY: 两个参数都是伪句柄（当前进程 / 「任意 Job」用 0），第三个是栈上有效指针；
    // 调用失败只是返回 0，由 `in_job_from_probe` 保守处理。
    let call_ok = unsafe { IsProcessInJob(CURRENT_PROCESS, 0, &mut value) } != 0;
    in_job_from_probe(call_ok, value != 0)
}

/// `PROCESSENTRY32W`（`tlhelp32.h`）。字段顺序与 ABI 完全一致，一个字都不能挪。
///
/// 只用 `th32ProcessID` / `th32ParentProcessID`，其余字段必须保留以维持布局；
/// `szExeFile` 要留足 260 个 UTF-16 单元，否则内核会按 `dwSize` 判为非法参数。
#[repr(C)]
#[allow(non_snake_case, non_camel_case_types, dead_code)]
struct PROCESSENTRY32W {
    dwSize: u32,
    cntUsage: u32,
    th32ProcessID: u32,
    th32DefaultHeapID: usize,
    th32ModuleID: u32,
    cntThreads: u32,
    th32ParentProcessID: u32,
    pcPriClassBase: i32,
    dwFlags: u32,
    szExeFile: [u16; EXE_FILE_CHARS],
}

impl PROCESSENTRY32W {
    /// 全零条目，且 `dwSize` 已按 Win32 约定填好（漏设会被内核直接拒绝）。
    fn blank() -> Self {
        Self {
            dwSize: std::mem::size_of::<Self>() as u32,
            cntUsage: 0,
            th32ProcessID: 0,
            th32DefaultHeapID: 0,
            th32ModuleID: 0,
            cntThreads: 0,
            th32ParentProcessID: 0,
            pcPriClassBase: 0,
            dwFlags: 0,
            szExeFile: [0u16; EXE_FILE_CHARS],
        }
    }
}

/// 祖先链的**纯**推演：在「pid → ppid」快照上从 `start` 向上走。
///
/// 返回父 → 祖父 → …（**不含** `start`）。三种终止都算正常收尾、返回已收集的链：
///
/// 1. 走到链尾：起点不在快照里（已退出），或当前进程的父 PID 为 0；
/// 2. 遇到环：自指 `P → P`、回边 `A → B → A`、长环 `A → B → C → A`；
/// 3. 走满 [`MAX_ANCESTOR_DEPTH`] 层。
///
/// 抽成纯函数是为了让「链尾 / 环 / 深度」这些边界能脱离 Win32 单测 ——
/// 真快照里造不出自指环与长环。
pub(crate) fn ancestor_chain(start: u32, snapshot: &[(u32, u32)]) -> Vec<u32> {
    let mut chain: Vec<u32> = Vec::new();
    let mut cursor = start;
    while chain.len() < MAX_ANCESTOR_DEPTH {
        let Some(parent) = snapshot
            .iter()
            .find(|(pid, _)| *pid == cursor)
            .map(|(_, ppid)| *ppid)
        else {
            break;
        };
        // 0 = 没有父进程；`== cursor` 是自指；`== start` 是回到起点的环；
        // 已在链上说明是更长的环。三者都必须停，否则循环会跟着环一直转。
        if parent == 0 || parent == cursor || parent == start || chain.contains(&parent) {
            break;
        }
        chain.push(parent);
        cursor = parent;
    }
    chain
}

/// 一次 Toolhelp32 快照 → 「pid → ppid」对，覆盖全系统进程。
///
/// `None` **只**表示探测本身失败：句柄无效、首条读不到、遍历出错、缓冲申请失败。
/// 句柄在返回前一定会被 [`CloseHandle`] 关掉（含 early return 路径）。
#[cfg(target_os = "windows")]
fn process_parent_pairs() -> Option<Vec<(u32, u32)>> {
    // SAFETY: 两个参数都是常量（全系统进程快照），无输入指针。
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if raw == INVALID_HANDLE_VALUE || raw == 0 {
        return None;
    }
    let pairs = collect_parent_pairs(raw);
    // SAFETY: `raw` 是上面刚取得、尚未关闭的快照句柄，且只关这一次。
    let _ = unsafe { CloseHandle(raw) };
    pairs
}

/// 遍历快照句柄并收集 `(pid, ppid)`；句柄的关闭由调用方负责。
#[cfg(target_os = "windows")]
fn collect_parent_pairs(snapshot: isize) -> Option<Vec<(u32, u32)>> {
    let mut entry = PROCESSENTRY32W::blank();
    // SAFETY: 句柄有效；`entry` 是栈上按 ABI 对齐的结构，`dwSize` 已就位。
    if unsafe { Process32FirstW(snapshot, &mut entry) } == 0 {
        return None;
    }
    let mut pairs: Vec<(u32, u32)> = Vec::new();
    loop {
        if entry.th32ProcessID != 0 {
            // 快照可达数百条，预留失败（内存不足）按「探测失败」处理，不走会 panic 的路径。
            pairs.try_reserve(1).ok()?;
            pairs.push((entry.th32ProcessID, entry.th32ParentProcessID));
        }
        // SAFETY: 同首条；`entry` 一直是有效的栈上结构。
        if unsafe { Process32NextW(snapshot, &mut entry) } == 0 {
            // 返回 0 既可能是表尾也可能是真错误，靠 `GetLastError` 区分：
            // 只有真错误才放弃（表尾是正常结束）。
            // SAFETY: 无参数，读当前线程的错误码。
            let code = unsafe { GetLastError() };
            if code != 0 && code != ERROR_NO_MORE_FILES {
                return None;
            }
            break;
        }
    }
    Some(pairs)
}

/// 本进程的祖先 PID 链（父 → 祖父 → …，不含自身）。
///
/// `None` = **探测失败**（见 [`process_parent_pairs`]），调用方必须按 fail-closed 处理；
/// 「走到没有父进程了」是正常链尾，返回**已收集的链**，不是 `None`。
///
/// 用进程内快照而不是逐级查 `Win32_Process`：一次读完整张进程表（本机 debug 实测 9.2 ms，
/// 同一个问题改用 CIM 查询是 1220–1478 ms），
/// 不依赖 PowerShell 是否可用、也不会被组策略/杀软拦掉。
/// 注意 `th32ParentProcessID` 在父进程退出后**不会**被清空，PID 复用会让这条链在边界情形下
/// 失真 —— 因此命中时把整条链写进日志，事后可据日志分辨「真的在子树里」还是「PID 复用」。
#[cfg(target_os = "windows")]
pub(crate) fn own_ancestor_pids() -> Option<Vec<u32>> {
    let snapshot = process_parent_pairs()?;
    Some(ancestor_chain(std::process::id(), &snapshot))
}

/// 祖先链的日志/文案表示（空集合也要能读懂，不能只留一个空白）。
pub(crate) fn chain_text(chain: &[u32]) -> String {
    if chain.is_empty() {
        return "（空）".to_string();
    }
    chain
        .iter()
        .map(u32::to_string)
        .collect::<Vec<String>>()
        .join(",")
}

/// 「本进程在客户端子树内」的拒绝文案：说清为什么、以及用户该怎么做。
///
/// 必须点明三件事：**已取消**、**没有关闭/没有写入**、**从快捷方式重开再切**。
/// 只说「失败」会让用户反复重试同一个注定失败的路径。
pub(crate) fn in_target_tree_message(product: &str, target_pid: u32) -> String {
    format!(
        "已取消切换：WorkBuddy Shift 正运行在 {product} 的进程树内（父链命中 PID {target_pid}），\
关闭 {product} 会把 WorkBuddy Shift 自己一起结束，切换必然停在中途。\
本次未关闭 {product}、未改动认证文件。请从开始菜单或桌面快捷方式重新启动 WorkBuddy Shift 后再切号。"
    )
}

/// 「拿不到祖先链」的拒绝文案（fail-closed）。
pub(crate) fn unknown_ancestors_message(product: &str, reason: &str) -> String {
    format!(
        "已取消切换：无法确认 WorkBuddy Shift 是否运行在 {product} 的进程树内（{reason}）。\
为免把 WorkBuddy Shift 与 {product} 一起结束，本次未关闭 {product}、未改动认证文件。\
请重试；若反复出现，请从开始菜单重新启动 WorkBuddy Shift 后再切号。"
    )
}

/// 记录「检测到自身在待关目标的子树内 → 已在动手前取消」。
///
/// 与 [`record_refusal_unknown`] 的文案必须能一眼区分：前者是**已证明**，
/// 后者是**证明不了**（fail-closed）。
#[cfg(target_os = "windows")]
pub(crate) fn record_refusal_in_target_tree(target_pid: u32, ancestors: &[u32], in_job: bool) {
    crate::modules::error_log::record(
        "backend",
        "取消切号：WorkBuddy Shift 处在待关闭客户端的进程树内",
        &format!(
            "target_pid={target_pid}；祖先链={}；in_job={in_job}；\
未执行任何关闭动作（含 SC_CLOSE），客户端仍在运行",
            chain_text(ancestors)
        ),
    );
}

/// 记录「拿不到祖先链 → 保守放弃」。
#[cfg(target_os = "windows")]
pub(crate) fn record_refusal_unknown(reason: &str, in_job: bool) {
    crate::modules::error_log::record(
        "backend",
        "取消切号：拿不到自身祖先链，保守放弃（fail-closed）",
        &format!("reason={reason}；in_job={in_job}；未执行任何关闭动作（含 SC_CLOSE）"),
    );
}

/// 记录「在 Job 内 → 本次关闭禁用 `taskkill /T`」。
///
/// 这是**降级不是拒绝**：目标都不在祖先链上时可以关，但连子树一起收的风险不再承担。
#[cfg(target_os = "windows")]
pub(crate) fn record_in_job_degrade(ancestors: &[u32]) {
    crate::modules::error_log::record(
        "backend",
        "自身在 Job 对象内：本次关闭不使用 taskkill /T",
        &format!(
            "祖先链={}；只逐个结束目标进程本身（无法证明该 Job 与客户端无关，故不连子树）",
            chain_text(ancestors)
        ),
    );
}

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
extern "system" {
    fn IsProcessInJob(process: isize, job: isize, result: *mut i32) -> i32;
    /// 抓一次全系统进程快照；失败返回 [`INVALID_HANDLE_VALUE`]。
    fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> isize;
    /// 读快照里的第一条；返回 0 表示失败（含空快照）。
    fn Process32FirstW(snapshot: isize, entry: *mut PROCESSENTRY32W) -> i32;
    /// 读快照里的下一条；返回 0 表示到表尾或失败，靠 [`GetLastError`] 区分。
    fn Process32NextW(snapshot: isize, entry: *mut PROCESSENTRY32W) -> i32;
    /// 关闭内核句柄（快照必须显式关，否则泄漏句柄）。
    fn CloseHandle(object: isize) -> i32;
    /// 取上一次 Win32 调用的错误码（线程局部，紧邻调用才有效）。
    fn GetLastError() -> u32;
}

/// 供调用方判定「该不该继续关进程」的最小上下文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SelfGuard {
    /// 自检结论。
    pub(crate) risk: SelfTreeRisk,
    /// 祖先链（`None` = 没探到；拒绝分支里用空集合代替，仅用于日志）。
    pub(crate) ancestors: Option<Vec<u32>>,
    /// 本进程是否在 Job 对象内。
    pub(crate) in_job: bool,
}

impl SelfGuard {
    /// 本次关闭是否允许 `taskkill /T`。
    pub(crate) fn allow_tree_kill(&self) -> bool {
        allow_tree_kill(&self.risk, self.in_job)
    }

    /// 祖先链（拿不到时给空集合，供 `/T` 二次闸门使用）。
    pub(crate) fn ancestors_or_empty(&self) -> &[u32] {
        self.ancestors.as_deref().unwrap_or(&[])
    }
}

/// 采集一次自检（唯一会抓进程快照 / 问 Job 的入口）。
#[cfg(target_os = "windows")]
pub(crate) fn inspect_self(pids: &[u32]) -> SelfGuard {
    let ancestors = own_ancestor_pids();
    let risk = self_tree_risk(pids, ancestors.as_deref());
    let in_job = self_in_job_object();
    SelfGuard {
        risk,
        ancestors,
        in_job,
    }
}

/// 变体的对外产品名（错误文案用），与既有超时文案同源。
pub(crate) fn product_name(variant: WbVariant) -> &'static str {
    variant
        .windows_image_names()
        .first()
        .copied()
        .unwrap_or("WorkBuddy")
}

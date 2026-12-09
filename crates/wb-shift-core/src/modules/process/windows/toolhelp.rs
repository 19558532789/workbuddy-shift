//! Toolhelp32 进程枚举（issue #73 / T15）：用 Win32 快照代替 `tasklist` 判运行、取完整路径。
//!
//! # 为什么要换
//!
//! 旧实现判「客户端在不在跑」要先起一个 `tasklist.exe` 子进程，再（未命中时）起 PowerShell
//! 兜底。两者都是**进程创建**：页头每几秒问一次，任务管理器里就会不断冒出短命进程，
//! 老机器上还会闪窗、拖慢首屏。`CreateToolhelp32Snapshot` 是同一个进程内的一次内核查询，
//! 实测比 `tasklist` 快一个数量级，且**不产生任何子进程**。
//!
//! # 分工
//!
//! - [`snapshot_image_rows`]：一次快照拿全部 `(PID, 映像名)`；
//! - [`full_process_image_path`]：**只对筛出来的那几个 PID** 取完整路径（`OpenProcess` +
//!   `QueryFullProcessImageNameW`）。不为全表每个进程开句柄——那是几百次系统调用，且大多会
//!   因为权限失败；
//! - [`workbuddy_rows_from_images`]：纯函数过滤（本档位映像名、排除本工具与 crashpad、
//!   排除本进程），三平台都能单测。
//!
//! # 为什么直接 `extern "system"` 而不加 crate feature
//!
//! 与 `process::win_close` 同一取舍：只需要 6 个 kernel32 符号，引入
//! `windows` crate 的 `Win32_System_Diagnostics_ToolHelp` + `Win32_System_Threading`
//! feature 会扩大依赖面，也让「谁在调 Win32」变难追。结构体布局按 `#[repr(C)]` 手写，
//! `dwSize` 用 `size_of` 自己算（x86 / x64 各自正确）。
//!
//! # 失败语义
//!
//! [`snapshot_image_rows`] 返回 `Err` 只表示**快照本身拿不到**（权限、句柄耗尽等）；调用方
//! 据此退回旧的 `tasklist` → PowerShell 兜底链。返回 `Ok(空)` 是正常结论（客户端没在跑），
//! **不触发任何兜底**——否则「没装客户端」的机器每轮轮询都会起一个 PowerShell，
//! 正是本次要修的症状。

use super::parsing::*;
use super::*;

/// 快照行 → 本档位的运行中进程行（纯函数，三平台单测）。
///
/// `images` 是 `(PID, 映像名)` 列表（映像名含 `.exe` 后缀）。过滤口径与 PowerShell 兜底
/// 完全一致（[`filter_windows_workbuddy_rows`]）：精确匹配本档位运行名（含 `-app`），
/// 排除本工具、crashpad 与相似名，并排除本进程自己。
pub(super) fn workbuddy_rows_from_images(
    images: &[(u32, String)],
    variant: WbVariant,
) -> Vec<WindowsProcessRow> {
    let self_pid = std::process::id();
    let rows: Vec<WindowsProcessRow> = images
        .iter()
        .map(|(pid, name)| WindowsProcessRow {
            pid: *pid,
            name: name.clone(),
            // 快照只给映像名；完整路径由调用方按需再取（`full_process_image_path`）。
            exe_path: None,
        })
        .collect();
    filter_windows_workbuddy_rows(&rows, variant)
        .into_iter()
        .filter(|row| row.pid != self_pid)
        .collect()
}

/// 「运行中」判定：快照成功就**只信快照**，失败才走 `degraded`（旧的两段式兜底）。
///
/// 抽成可注入闭包的纯判定，是为了让「快照命中/为空/失败」三种情形在三平台单测里都能断言，
/// 而真跑 Win32 的那一层只在 Windows 上编译。
pub(super) fn workbuddy_running_decision(
    variant: WbVariant,
    snapshot: Result<Vec<(u32, String)>, ()>,
    degraded: impl FnOnce() -> bool,
) -> bool {
    match snapshot {
        Ok(images) => !workbuddy_rows_from_images(&images, variant).is_empty(),
        Err(()) => degraded(),
    }
}

#[cfg(target_os = "windows")]
pub(crate) use imp::{
    full_process_image_path, process_command_line, process_creation_time, snapshot_image_rows,
    snapshot_process_rows,
};

#[cfg(target_os = "windows")]
mod imp {
    use std::path::PathBuf;

    /// `TH32CS_SNAPPROCESS`：枚举进程（只要进程，不要模块/堆/线程）。
    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    /// `CreateToolhelp32Snapshot` 的失败返回值。
    const INVALID_HANDLE_VALUE: isize = -1;
    /// `Process32NextW` 走到表尾时 `GetLastError` 的取值 —— 属正常结束，不是失败。
    const ERROR_NO_MORE_FILES: u32 = 18;

    /// 快照里的一条进程记录：PIDs + 映像名。
    ///
    /// 与 [`super::WindowsProcessRow`] 的区别：这里是**原始快照行**（带 `ppid`、不做任何
    /// 过滤），`WindowsProcessRow` 是本档位过滤后的业务行。`self_guard` 的祖先链探测
    /// 需要 `ppid`，因此快照层同时供两处使用——一份 Win32 声明、一次遍历实现。
    pub(crate) struct ToolhelpRow {
        /// 进程 ID。
        pub pid: u32,
        /// 父进程 ID（父进程退出后不会被清空，PID 复用会让链在边界情形下失真）。
        pub ppid: u32,
        /// 映像名（含 `.exe` 后缀）。
        pub name: String,
    }
    /// 取路径只需要这一档权限：比 `PROCESS_QUERY_INFORMATION` 宽松，普通用户对
    /// 同会话进程基本都能拿到（客户端以管理员身份运行时会失败，这种情况交给兜底）。
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    /// `PROCESS_QUERY_INFORMATION`：读进程基本信息 / 创建时间。
    const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
    /// `PROCESS_VM_READ`：读目标进程内存（PEB 命令行读取需要）。
    const PROCESS_VM_READ: u32 = 0x0010;
    /// `PROCESSENTRY32W.szExeFile` 的长度（含结尾 NUL）。
    const MAX_PATH: usize = 260;
    /// `QueryFullProcessImageNameW` 的输出缓冲按**字符**计：取 Windows 长路径上限附近的值，
    /// 避免 `MAX_PATH` 装不下 `\\?\` 前缀或深层 `versions\<ver>\` 目录。
    const PATH_BUF_CHARS: usize = 32_768;
    /// 命令行读取的最大字节数（超长命令行截断，防止坏数据撑爆缓冲）。
    const CMDLINE_MAX_BYTES: usize = 32_768;

    /// `FILETIME`：两个 `DWORD` 拼成一个 64 位时间戳。
    #[repr(C)]
    struct FileTime {
        dw_low: u32,
        dw_high: u32,
    }

    /// `PROCESS_BASIC_INFORMATION`（x64 布局）：`PebBaseAddress` 在偏移 8。
    #[repr(C)]
    struct ProcessBasicInformation {
        reserved1: usize,
        peb_base_address: usize,
        reserved2_0: usize,
        reserved2_1: usize,
        unique_process_id: usize,
        reserved3: usize,
    }

    /// `UNICODE_STRING`（x64 布局）：长度（字节）/ 最大长度 / 宽字符缓冲指针。
    #[repr(C)]
    struct UnicodeString {
        length: u16,
        maximum_length: u16,
        buffer: usize,
    }

    /// `PROCESSENTRY32W`（`winnt.h` 同名结构，只保留实际读的字段，顺序与布局必须一致）。
    ///
    /// `th32DefaultHeapID` 在 C 里是 `ULONG_PTR`：x64 下 8 字节、x86 下 4 字节，因此这里用
    /// `usize` 让 `#[repr(C)]` 自动对齐/补齐；`dwSize` 用 `size_of` 计算后回填。
    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; MAX_PATH],
    }

    impl ProcessEntry32W {
        fn new() -> Self {
            Self {
                dw_size: std::mem::size_of::<Self>() as u32,
                cnt_usage: 0,
                th32_process_id: 0,
                th32_default_heap_id: 0,
                th32_module_id: 0,
                cnt_threads: 0,
                th32_parent_process_id: 0,
                pc_pri_class_base: 0,
                dw_flags: 0,
                sz_exe_file: [0; MAX_PATH],
            }
        }

        /// `szExeFile` 是 NUL 结尾的宽字符串。
        fn image_name(&self) -> String {
            let len = self
                .sz_exe_file
                .iter()
                .position(|unit| *unit == 0)
                .unwrap_or(self.sz_exe_file.len());
            String::from_utf16_lossy(&self.sz_exe_file[..len])
        }

        /// 进程 ID。
        fn pid(&self) -> u32 {
            self.th32_process_id
        }

        /// 父进程 ID（祖先链探测用；父进程退出后不会被清空）。
        fn ppid(&self) -> u32 {
            self.th32_parent_process_id
        }

        /// 重新填 `dwSize`。`Process32NextW` 在枚举失败时会改写它，因此**每次调用前**都要重填，
        /// 否则后续调用会被内核判为非法参数、枚举提前结束（表现为少读几条进程）。
        fn reset_size(&mut self) {
            self.dw_size = std::mem::size_of::<Self>() as u32;
        }
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> isize;
        fn Process32FirstW(h_snapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(h_snapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
        fn CloseHandle(h_object: isize) -> i32;
        fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> isize;
        fn QueryFullProcessImageNameW(
            h_process: isize,
            dw_flags: u32,
            lp_exe_name: *mut u16,
            lpdw_size: *mut u32,
        ) -> i32;
        fn GetProcessTimes(
            h_process: isize,
            creation_time: *mut FileTime,
            exit_time: *mut FileTime,
            kernel_time: *mut FileTime,
            user_time: *mut FileTime,
        ) -> i32;
        fn ReadProcessMemory(
            h_process: isize,
            base_address: *const std::ffi::c_void,
            buffer: *mut std::ffi::c_void,
            size: usize,
            number_of_bytes_read: *mut usize,
        ) -> i32;
        /// 取上一次 Win32 调用的错误码（线程局部，紧邻调用才有效）。
        fn GetLastError() -> u32;
    }

    #[link(name = "ntdll")]
    extern "system" {
        /// `ProcessBasicInformation`（class 0）：取目标进程的 `PEB` 基址。
        fn NtQueryInformationProcess(
            process_handle: isize,
            process_information_class: u32,
            process_information: *mut std::ffi::c_void,
            process_information_length: u32,
            return_length: *mut u32,
        ) -> i32;
    }

    /// 一次快照取全部进程行（`pid` / `ppid` / 映像名）。
    ///
    /// 返回 `Err` 只表示**快照本身没拿到**（权限异常、句柄耗尽、遍历中途真错误）；
    /// 拿到但为空是正常结论（`Ok(vec![])`），调用方不得据此触发任何兜底探测。
    ///
    /// 这份实现同时服务两处消费方：本模块的「在不在跑」判定与 `self_guard` 的祖先链探测
    /// （后者要 `ppid`）。因此 Win32 声明与遍历只有一份，不重复声明同名符号。
    pub(crate) fn snapshot_process_rows() -> Result<Vec<ToolhelpRow>, String> {
        // SAFETY: 传 0 = 当前进程的所有进程；返回值只当句柄用，下面必然 CloseHandle。
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == 0 || snapshot == INVALID_HANDLE_VALUE {
            return Err("CreateToolhelp32Snapshot 未能取得进程快照".to_string());
        }

        let mut out: Vec<ToolhelpRow> = Vec::new();
        let mut entry = ProcessEntry32W::new();
        // SAFETY: `entry` 是栈上合法的 PROCESSENTRY32W，`dw_size` 已按实际布局填好。
        let mut has_row = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
        while has_row {
            // PID 0 是 Idle 伪进程，没有可用的映像名与父进程语义。
            if entry.pid() != 0 {
                out.push(ToolhelpRow {
                    pid: entry.pid(),
                    ppid: entry.ppid(),
                    name: entry.image_name(),
                });
            }
            entry.reset_size();
            // SAFETY: 同上，句柄与结构体都仍然有效。
            has_row = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
        }

        // 返回 0 既可能是表尾也可能是真错误，靠 `GetLastError` 区分：只有真错误才算失败。
        // SAFETY: 无参数，读当前线程的错误码。
        let code = unsafe { GetLastError() };
        // SAFETY: 句柄来自上面的快照调用，且只关闭一次（提前返回前也要关，故此处统一关）。
        unsafe { CloseHandle(snapshot) };
        if code != 0 && code != ERROR_NO_MORE_FILES {
            return Err(format!(
                "Toolhelp32 进程枚举中途失败（GetLastError={code}）"
            ));
        }
        Ok(out)
    }

    /// 一次快照取全部 `(PID, 映像名)`。
    ///
    /// 过滤/判定逻辑在调用方；这里只负责原始数据。Win32 细节见 [`snapshot_process_rows`]。
    pub(crate) fn snapshot_image_rows() -> Result<Vec<(u32, String)>, String> {
        Ok(snapshot_process_rows()?
            .into_iter()
            .map(|row| (row.pid, row.name))
            .collect())
    }

    /// 取某 PID 的完整映像路径；拿不到（权限不足 / 进程已退出）返回 `None`。
    pub(crate) fn full_process_image_path(pid: u32) -> Option<PathBuf> {
        // SAFETY: 只查不写；句柄非 0 时下面必然关闭。
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle == 0 || handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut buf: Vec<u16> = vec![0u16; PATH_BUF_CHARS];
        let mut size = PATH_BUF_CHARS as u32;
        // SAFETY: 缓冲长度与传入的 `size`（字符数）一致，句柄有效。
        let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size) } != 0;
        // SAFETY: 同一个句柄只关闭一次。
        unsafe { CloseHandle(handle) };
        if !ok {
            return None;
        }
        let chars = (size as usize).min(buf.len());
        let text = String::from_utf16_lossy(&buf[..chars]);
        (!text.trim().is_empty()).then(|| PathBuf::from(text))
    }

    /// 读目标进程内存；失败返回 `false`（不部分成功）。
    ///
    /// SAFETY: `buffer` 长度与 `size` 一致；句柄由调用方持有。
    unsafe fn read_memory(handle: isize, address: usize, buffer: &mut [u8]) -> bool {
        let mut read: usize = 0;
        ReadProcessMemory(
            handle,
            address as *const std::ffi::c_void,
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            &mut read,
        ) != 0
    }

    /// 某 PID 的创建时间（FILETIME `u64`，1601-01-01 起的 100ns 计数）；读不到返回 `None`。
    ///
    /// 祖先链复核用：父进程创建时间必须早于本进程，配合
    /// [`super::super::self_guard::truncate_reused_ancestors`] 过滤 PID 复用。
    pub(crate) fn process_creation_time(pid: u32) -> Option<u64> {
        // SAFETY: 只查询基本信息；句柄非 0 时下面必然关闭。
        let handle = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, 0, pid) };
        if handle == 0 || handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut creation = FileTime {
            dw_low: 0,
            dw_high: 0,
        };
        let mut exit_time = FileTime {
            dw_low: 0,
            dw_high: 0,
        };
        let mut kernel = FileTime {
            dw_low: 0,
            dw_high: 0,
        };
        let mut user = FileTime {
            dw_low: 0,
            dw_high: 0,
        };
        // SAFETY: 四个出参都是栈上有效 `FileTime`。
        let ok = unsafe {
            GetProcessTimes(
                handle,
                &mut creation,
                &mut exit_time,
                &mut kernel,
                &mut user,
            )
        } != 0;
        // SAFETY: 同一个句柄只关闭一次。
        unsafe { CloseHandle(handle) };
        if !ok {
            return None;
        }
        Some(((creation.dw_high as u64) << 32) | (creation.dw_low as u64))
    }

    /// 读目标进程命令行（PEB → `RTL_USER_PROCESS_PARAMETERS.CommandLine`）；读不到返回 `None`。
    ///
    /// 布局按 **x64** PEB / 参数块解析：`ProcessParameters` 在 PEB 偏移 `0x20`，
    /// `CommandLine` 在参数块偏移 `0x58`（`UNICODE_STRING`）。目标是 32 位进程、权限不足、
    /// 或内存被回收时读取失败 → `None`，调用方必须按「身份无法核实」保守处理，**不得**
    /// 退回按映像名关进程。
    pub(crate) fn process_command_line(pid: u32) -> Option<String> {
        // SAFETY: 需要 VM_READ 读 PEB；句柄非 0 时下面必然关闭。
        let handle = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid) };
        if handle == 0 || handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let outcome = (|| -> Option<String> {
            let mut pbi = ProcessBasicInformation {
                reserved1: 0,
                peb_base_address: 0,
                reserved2_0: 0,
                reserved2_1: 0,
                unique_process_id: 0,
                reserved3: 0,
            };
            let mut returned: u32 = 0;
            // SAFETY: `pbi` 是栈上有效结构，长度按其大小传入。
            let ok = unsafe {
                NtQueryInformationProcess(
                    handle,
                    0,
                    &mut pbi as *mut _ as *mut std::ffi::c_void,
                    std::mem::size_of::<ProcessBasicInformation>() as u32,
                    &mut returned,
                )
            };
            if ok != 0 || pbi.peb_base_address == 0 {
                return None;
            }
            let mut peb = [0u8; 0x28];
            // SAFETY: `peb` 长度与读取长度一致。
            if !unsafe { read_memory(handle, pbi.peb_base_address, &mut peb) } {
                return None;
            }
            let parameters = usize::from_ne_bytes(peb.get(0x20..0x28)?.try_into().ok()?);
            if parameters == 0 {
                return None;
            }
            let mut params = [0u8; 0x68];
            // SAFETY: `params` 长度与读取长度一致。
            if !unsafe { read_memory(handle, parameters, &mut params) } {
                return None;
            }
            let cmdline = UnicodeString {
                length: u16::from_ne_bytes(params.get(0x58..0x5A)?.try_into().ok()?),
                maximum_length: u16::from_ne_bytes(params.get(0x5A..0x5C)?.try_into().ok()?),
                buffer: usize::from_ne_bytes(params.get(0x5C..0x64)?.try_into().ok()?),
            };
            if cmdline.buffer == 0 || cmdline.length == 0 {
                return None;
            }
            let byte_len = (cmdline.length as usize).min(CMDLINE_MAX_BYTES);
            let mut buffer = vec![0u8; byte_len];
            // SAFETY: `buffer` 长度与读取长度一致。
            if !unsafe { read_memory(handle, cmdline.buffer, &mut buffer) } {
                return None;
            }
            let units: Vec<u16> = buffer
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect();
            let text = String::from_utf16_lossy(&units);
            Some(text.trim_end_matches('\0').trim().to_string())
        })();
        // SAFETY: 同一个句柄只关闭一次。
        unsafe { CloseHandle(handle) };
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一行合成快照数据。
    fn image(pid: u32, name: &str) -> (u32, String) {
        (pid, name.to_string())
    }

    /// 进程枚举单测：本档位命中，相似名 / 本工具 / crashpad / 本进程全部挡掉。
    #[test]
    fn image_filter_matches_only_this_variant() {
        let mut images = vec![
            image(9001, "WorkBuddy.exe"),
            image(9002, "WorkBuddy-app.exe"),
            image(9003, "workbuddy-cu.exe"),
            image(9004, "workbuddy-cua.exe"),
            image(9005, "workbuddy-shift.exe"),
            image(9006, "workbuddy-shift-desktop.exe"),
            image(9007, "crashpad_handler.exe"),
            image(9008, "MyWorkBuddy-app.exe"),
            image(9009, "notworkbuddy-app.exe"),
            image(9010, "WorkBuddy Helper.exe"),
            image(9011, "WorkBuddyAI.exe"),
            // 本进程自己：即使映像名一模一样也必须排除（否则「运行中」永久为真）。
            image(std::process::id(), "WorkBuddy.exe"),
        ];
        images.extend([image(9012, "System"), image(9013, "explorer.exe")]);

        let cn = workbuddy_rows_from_images(&images, WbVariant::Cn);
        let cn_pids: Vec<u32> = cn.iter().map(|row| row.pid).collect();
        assert_eq!(
            cn_pids,
            vec![9001, 9002],
            "国内版只认 WorkBuddy / WorkBuddy-app，且必须排除本进程"
        );
        assert!(cn.iter().all(|row| row.pid != std::process::id()));

        let ai = workbuddy_rows_from_images(&images, WbVariant::Ai);
        assert_eq!(
            ai.iter().map(|row| row.pid).collect::<Vec<u32>>(),
            vec![9011],
            "国际版不得因国内版进程命中"
        );

        // 空快照 = 没在跑（正常结论，不是错误）。
        assert!(workbuddy_rows_from_images(&[], WbVariant::Cn).is_empty());
    }

    /// 判定优先级：快照成功（含空表）就绝不走兜底；快照失败才走。
    #[test]
    fn running_decision_prefers_snapshot_and_never_probes_when_it_succeeds() {
        // 命中：快照说有就运行中，且不调用 degraded。
        let hit = workbuddy_running_decision(
            WbVariant::Cn,
            Ok(vec![image(9101, "WorkBuddy-app.exe")]),
            || panic!("快照命中时不得触发兜底探测（会起 PowerShell）"),
        );
        assert!(hit);

        // 空表：结论是「未运行」，同样不触发兜底——这正是 T14/T15 要修的症状。
        let empty = workbuddy_running_decision(WbVariant::Cn, Ok(Vec::new()), || {
            panic!("快照成功但为空时不得触发兜底探测")
        });
        assert!(!empty);

        // 快照失败（权限异常等）：交给最底层兜底。
        let degraded = workbuddy_running_decision(WbVariant::Cn, Err(()), || true);
        assert!(degraded, "快照失败时必须允许兜底回答");
    }
}

//! 大文件传输预检（纯函数，ISS-04 第一步）。
//!
//! 只做「能不能传、要不要显式确认」的物理约束判定：本模块不读系统状态、不接计划/写入/
//! 宿主，可用内存与磁盘空间由调用方通过 [`PreflightSystem`] 注入。
//!
//! 接线点（待 ISS-01 流式复制提交后再接，避免同文件两路 owner）：
//! - 复制计划：`session/copy/plan_prepare.rs` / `plan_execute.rs` 在构造复制请求前调用
//!   [`preflight_large_transfer`]，`confirmLargeSessions` 透传为 `confirmed`；
//! - 同步计划：`session/sync/plan.rs` 在整写/追加计划前调用，内存口径走同步的 O(一行) 估算；
//! - 宿主/前端：`confirmLargeSessions` 缺省 `false`，env `WB_SHIFT_SYNC_LARGE_CONFIRM`
//!   只留给 CLI/测试，用户文案不得出现环境变量名。

/// 预检放行阈值：< 64 MiB 直接放行（与流式校验阈值同口径）。
pub const PREFLIGHT_THRESHOLD_BYTES: u64 = 64 * 1024 * 1024;
/// ≥ 1 GiB 需要用户显式确认。
pub const PREFLIGHT_CONFIRM_BYTES: u64 = 1024 * 1024 * 1024;
/// > 2 GiB 额外警示（分钟级耗时 + 中断临时文件）。
pub const PREFLIGHT_WARN_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// 流式路径内存峰值的下限：BufReader + 单行缓冲 + 固定结构。
const STREAM_MEM_FLOOR_BYTES: u64 = 32 * 1024 * 1024;
/// 流式路径内存峰值的规模系数：按源大小 1/16 估算摘要/指纹向量（2 GiB ≈ 128 MiB）。
///
/// 该系数只用于「是否还装得下」的判断，不参与任何正确性判定；流式路径的真实峰值与
/// 文件大小无线性关系，因此绝不能再按 3× 源大小估算（那会把 3 GiB 复制在 8 GiB 空闲
/// 内存的机器上误判为「还差 1 GiB」直接拒绝）。
const STREAM_MEM_DIVISOR: u64 = 16;
/// 整份读入内存的复制峰值上限：按文件大小 3 倍估算（口径 2–3× 的上界）。
const COPY_MEM_PEAK_FACTOR: u64 = 3;
/// 磁盘缓冲系数：复制 = 源 × 1.2（目标副本 + 临时文件）。
const COPY_DISK_BUFFER: u64 = 12;
const COPY_DISK_DENOM: u64 = 10;
/// 粗估吞吐：100 MiB/s（只用于给用户一个量级，不做精确承诺）。
const ESTIMATED_MIB_PER_SECOND: f64 = 100.0;

/// 传输模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferMode {
    /// 复制：源整体搬到目标账号（≥64 MB 走流式两遍写入，内存与文件大小不呈线性）。
    Copy,
    /// 复制但**整份读入内存**：仅当 `WB_SHIFT_STREAM_VERIFY=0` 关闭流式时的回退路径。
    ///
    /// 单独建模而不是「在 Copy 里再判一次环境变量」：预检必须是纯函数，内存口径由调用方
    /// 按实际要走的路径选择；两条路径的峰值差一个数量级，混用会误拒（ISS-04 回归）。
    CopyBuffered,
    /// 同步整写：目标正文被新内容整体覆盖。
    SyncFull,
    /// 同步追加：只把来源尾段追加到目标。
    SyncAppend,
}

/// 预检需要的本机物理约束（由调用方注入，模块本身不读系统状态）。
#[derive(Debug, Clone, Copy)]
pub struct PreflightSystem {
    /// 可用物理内存（字节）。
    pub available_mem_bytes: u64,
    /// 目标盘可用磁盘空间（字节）。
    pub free_disk_bytes: u64,
}

/// 需要显式确认时的五要素 + 额外警示。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreflightConfirm {
    /// 待传输正文大小（字节）。
    pub size_bytes: u64,
    /// 预计耗时（量级文案）。
    pub est_time: String,
    /// 预计内存峰值（字节）。
    pub est_mem_peak_bytes: u64,
    /// 需要的磁盘空间（字节）。
    pub disk_needed_bytes: u64,
    /// 中断后果说明。
    pub interrupt_risk: String,
    /// 额外警示（如 >2 GiB 的分钟级耗时提醒）。
    pub warnings: Vec<String>,
}

/// 预检结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreflightOutcome {
    /// 物理约束满足，可直接执行。
    Allowed,
    /// 需要用户显式确认后才能执行。
    NeedsConfirm(PreflightConfirm),
    /// 物理约束不满足，拒绝并给出具体差额。
    Rejected(String),
}

/// 预检一次大文件传输。
///
/// - `<64 MiB`：直接放行；
/// - `64 MiB–1 GiB`：检查物理内存与磁盘，不足给出**还差多少**并拒绝；
/// - `≥1 GiB`：未显式确认 → 需确认（带五要素），确认后放行；
/// - `>2 GiB`：不硬拒，额外提示分钟级耗时与中断临时文件。
pub fn preflight_large_transfer(
    source_len: u64,
    target_len: u64,
    mode: TransferMode,
    confirmed: bool,
    system: &PreflightSystem,
) -> PreflightOutcome {
    if source_len < PREFLIGHT_THRESHOLD_BYTES {
        return PreflightOutcome::Allowed;
    }

    let disk_needed = disk_needed_bytes(mode, source_len, target_len);
    let mem_peak = mem_peak_bytes(mode, source_len);

    if mem_peak > system.available_mem_bytes {
        let short = mem_peak - system.available_mem_bytes;
        return PreflightOutcome::Rejected(format!(
            "可用物理内存不足：预计需要 {}（{}），还差 {}（{}），请关闭占用内存的程序后重试",
            format_bytes(mem_peak),
            mem_peak,
            format_bytes(short),
            format_gib(short),
        ));
    }
    if disk_needed > system.free_disk_bytes {
        let short = disk_needed - system.free_disk_bytes;
        return PreflightOutcome::Rejected(format!(
            "磁盘空间不足：预计需要 {}（{}），还差 {}（{}）",
            format_bytes(disk_needed),
            disk_needed,
            format_bytes(short),
            format_gib(short),
        ));
    }

    if source_len < PREFLIGHT_CONFIRM_BYTES {
        return PreflightOutcome::Allowed;
    }
    if confirmed {
        return PreflightOutcome::Allowed;
    }

    let mut warnings = Vec::new();
    if source_len > PREFLIGHT_WARN_BYTES {
        warnings.push(
            "耗时可能到分钟级；中断会留下临时文件，需在「设置 → 未完成的写入」里处理".to_string(),
        );
    }
    PreflightOutcome::NeedsConfirm(PreflightConfirm {
        size_bytes: source_len,
        est_time: estimated_time(source_len),
        est_mem_peak_bytes: mem_peak,
        disk_needed_bytes: disk_needed,
        interrupt_risk: interrupt_risk(mode),
        warnings,
    })
}

/// 磁盘需求：复制 = 源 × 1.2；同步整写 = 目标 + 临时 + 备份；追加 = 目标 + 尾段 + 备份。
fn disk_needed_bytes(mode: TransferMode, source_len: u64, target_len: u64) -> u64 {
    match mode {
        TransferMode::Copy | TransferMode::CopyBuffered => {
            source_len * COPY_DISK_BUFFER / COPY_DISK_DENOM
        }
        TransferMode::SyncFull => source_len + target_len + source_len,
        TransferMode::SyncAppend => target_len + source_len + source_len,
    }
}

/// 内存峰值：流式路径按「固定下限 + 源大小 1/16」；仅整份读入的复制按 3× 文件大小。
fn mem_peak_bytes(mode: TransferMode, source_len: u64) -> u64 {
    match mode {
        TransferMode::CopyBuffered => source_len.saturating_mul(COPY_MEM_PEAK_FACTOR),
        TransferMode::Copy | TransferMode::SyncFull | TransferMode::SyncAppend => {
            stream_mem_peak_bytes(source_len)
        }
    }
}

/// 流式路径的内存峰值估算（与文件大小不呈线性）。
fn stream_mem_peak_bytes(source_len: u64) -> u64 {
    (source_len / STREAM_MEM_DIVISOR).max(STREAM_MEM_FLOOR_BYTES)
}

fn estimated_time(source_len: u64) -> String {
    let seconds = source_len as f64 / (ESTIMATED_MIB_PER_SECOND * 1024.0 * 1024.0);
    let seconds = seconds.ceil();
    if seconds < 60.0 {
        format!("约 {seconds:.0} 秒")
    } else {
        format!("约 {:.1} 分钟", seconds / 60.0)
    }
}

fn interrupt_risk(mode: TransferMode) -> String {
    match mode {
        TransferMode::Copy | TransferMode::CopyBuffered => "中断会在目标目录留下未完成的临时文件；下次切号会自动恢复，或可在「设置 → 未完成的写入」里结束".to_string(),
        TransferMode::SyncFull | TransferMode::SyncAppend => "中断会在目标目录留下临时文件；下次切号会自动恢复，已留下的记录可在「设置 → 未完成的写入」里处理".to_string(),
    }
}

fn format_bytes(bytes: u64) -> String {
    format!("{} 字节", bytes)
}

/// 以 GiB 为单位、保留两位小数（差额文案用）。
fn format_gib(bytes: u64) -> String {
    let gib = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    format!("{gib:.2} GiB")
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;
    const MIB: u64 = 1024 * 1024;

    fn ample_system() -> PreflightSystem {
        PreflightSystem {
            available_mem_bytes: 16 * GIB,
            free_disk_bytes: 64 * GIB,
        }
    }

    /// 64 MiB 以下直接放行，不需要确认。
    #[test]
    fn preflight_small_file_is_allowed() {
        let outcome =
            preflight_large_transfer(64 * MIB, 0, TransferMode::Copy, false, &ample_system());
        assert_eq!(outcome, PreflightOutcome::Allowed);
    }

    /// 1.2 GiB：未确认 → 需确认；确认后放行。
    #[test]
    fn preflight_1_2_gib_needs_confirm_then_allowed() {
        let size = (1.2 * GIB as f64) as u64;
        let outcome = preflight_large_transfer(size, 0, TransferMode::Copy, false, &ample_system());
        let PreflightOutcome::NeedsConfirm(confirm) = outcome else {
            panic!("1.2 GiB 未确认应需确认，实际 {outcome:?}");
        };
        assert_eq!(confirm.size_bytes, size);
        assert!(confirm.est_mem_peak_bytes > 0);
        assert!(confirm.disk_needed_bytes > 0);
        assert!(!confirm.interrupt_risk.is_empty());
        assert!(
            confirm.warnings.is_empty(),
            "1.2 GiB 不到 2 GiB，不应有分钟级警示"
        );

        let confirmed =
            preflight_large_transfer(size, 0, TransferMode::Copy, true, &ample_system());
        assert_eq!(confirmed, PreflightOutcome::Allowed);
    }

    /// 2.2 GiB：需确认并带分钟级/临时文件额外警示；确认后放行。
    #[test]
    fn preflight_2_2_gib_allows_with_extra_warning() {
        let size = (2.2 * GIB as f64) as u64;
        let outcome =
            preflight_large_transfer(size, 0, TransferMode::SyncFull, false, &ample_system());
        let PreflightOutcome::NeedsConfirm(confirm) = outcome else {
            panic!("2.2 GiB 未确认应需确认，实际 {outcome:?}");
        };
        assert!(confirm.warnings.iter().any(|w| w.contains("分钟级")));
        assert!(confirm.warnings.iter().any(|w| w.contains("临时文件")));

        let confirmed =
            preflight_large_transfer(size, 0, TransferMode::SyncFull, true, &ample_system());
        assert_eq!(confirmed, PreflightOutcome::Allowed);
    }

    /// 磁盘/内存不足：拒绝文案含「还差」与具体差额。
    #[test]
    fn preflight_rejects_with_shortfall() {
        let size = 2 * GIB;
        // 内存不够：只有**整份读入**的复制才按 3× 源大小算，2GB × 3 = 6GB，只给 1GB。
        let tight_mem = PreflightSystem {
            available_mem_bytes: GIB,
            free_disk_bytes: 64 * GIB,
        };
        let rejected =
            preflight_large_transfer(size, 0, TransferMode::CopyBuffered, false, &tight_mem);
        let PreflightOutcome::Rejected(reason) = rejected else {
            panic!("内存不足应拒绝，实际 {rejected:?}");
        };
        assert!(reason.contains("可用物理内存不足"), "{reason}");
        assert!(reason.contains("还差"), "{reason}");

        // 磁盘不够：只给 1GB 空闲。
        let tight_disk = PreflightSystem {
            available_mem_bytes: 16 * GIB,
            free_disk_bytes: GIB,
        };
        let rejected = preflight_large_transfer(size, 0, TransferMode::Copy, false, &tight_disk);
        let PreflightOutcome::Rejected(reason) = rejected else {
            panic!("磁盘不足应拒绝，实际 {rejected:?}");
        };
        assert!(reason.contains("磁盘空间不足"), "{reason}");
        assert!(reason.contains("还差"), "{reason}");
    }

    /// 回归（ISS-04 × ISS-01）：流式复制的内存口径不得再按 3× 源大小，
    /// 否则 3 GiB 复制在 8 GiB 空闲内存的机器上会被误拒，用户连确认框都看不到。
    #[test]
    fn streaming_copy_is_not_rejected_by_linear_memory_estimate() {
        let size = 3 * GIB;
        let eight_gib = PreflightSystem {
            available_mem_bytes: 8 * GIB,
            free_disk_bytes: 64 * GIB,
        };
        let outcome = preflight_large_transfer(size, 0, TransferMode::Copy, false, &eight_gib);
        assert!(
            matches!(outcome, PreflightOutcome::NeedsConfirm(_)),
            "3 GiB 流式复制在 8 GiB 空闲内存下应进入确认而不是拒绝，实际 {outcome:?}"
        );

        // 同尺寸走整份读入路径时才允许按 3× 拒绝，证明两条口径确实是分开的。
        let buffered =
            preflight_large_transfer(size, 0, TransferMode::CopyBuffered, false, &eight_gib);
        assert!(
            matches!(buffered, PreflightOutcome::Rejected(_)),
            "整份读入路径 3 GiB 需要 9 GiB，应拒绝，实际 {buffered:?}"
        );
    }

    /// 同步路径内存估算走 O(一行) 口径：2GB 也只占固定估算内存。
    #[test]
    fn preflight_sync_memory_estimate_is_bounded() {
        let size = 2 * GIB;
        let outcome =
            preflight_large_transfer(size, size, TransferMode::SyncAppend, false, &ample_system());
        let PreflightOutcome::NeedsConfirm(confirm) = outcome else {
            panic!("应需确认，实际 {outcome:?}");
        };
        assert_eq!(confirm.est_mem_peak_bytes, stream_mem_peak_bytes(size));
        assert!(
            confirm.est_mem_peak_bytes < size / 8,
            "流式内存估算必须远小于文件大小，实际 {}",
            confirm.est_mem_peak_bytes
        );
    }
}

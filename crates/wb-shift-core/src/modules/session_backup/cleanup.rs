//! 清理：清理决策与执行、失败记录、成功收尾与未写回回收。

#[allow(unused_imports)]
use super::backup::*;
#[allow(unused_imports)]
use super::lifecycle::*;
use super::*;

// ---------------------------------------------------------------------------
// 回收
// ---------------------------------------------------------------------------

/// 孤儿流式临时文件的最小年龄：小于它的文件可能属于正在进行的复制，不得删除。
const ORPHAN_STREAM_TMP_MIN_AGE: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// `projects/` 的扫描深度上限（`projects/<项目>/<…>/<正文>`）。
const ORPHAN_STREAM_TMP_MAX_DEPTH: usize = 4;

/// 清理流式复制中断后留下的孤儿临时文件（`<sessionId>.tmp-<32 位十六进制>`）。
///
/// 只删除同时满足以下条件的普通文件，其余一律不碰：
/// - 文件名以 `.tmp-` 结尾且后缀恰好是 32 位十六进制（`uuid::Uuid::simple` 的形状）；
/// - 修改时间早于 [`ORPHAN_STREAM_TMP_MIN_AGE`]（避免误删正在写入的临时文件）；
/// - 不是符号链接、不是目录。
///
/// 进程被强杀时没有任何错误返回可以收尾，这是唯一的兜底入口；正常失败路径由
/// `session::copy::stream` 与 `plan_execute` 当场删除，不依赖本函数。
fn sweep_orphan_stream_temps(projects_root: &std::path::Path) -> usize {
    // 空路径（VS Code 命名空间不使用 `data_root`）绝不能拼成相对路径去扫当前工作目录。
    if projects_root.as_os_str().is_empty() {
        return 0;
    }
    let mut removed = 0usize;
    let mut stack = vec![(projects_root.to_path_buf(), 0usize)];
    let now = std::time::SystemTime::now();
    while let Some((dir, depth)) = stack.pop() {
        if depth > ORPHAN_STREAM_TMP_MAX_DEPTH {
            continue;
        }
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                stack.push((entry.path(), depth + 1));
                continue;
            }
            if !file_type.is_file() || !is_orphan_stream_tmp_name(&entry.file_name()) {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let old_enough = meta
                .modified()
                .ok()
                .and_then(|modified| now.duration_since(modified).ok())
                .is_some_and(|age| age >= ORPHAN_STREAM_TMP_MIN_AGE);
            if !old_enough {
                continue;
            }
            if std::fs::remove_file(entry.path()).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

/// 文件名是否为流式复制的临时文件形状：`<任意>.tmp-<32 位十六进制>`。
fn is_orphan_stream_tmp_name(name: &std::ffi::OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    let Some((stem, suffix)) = name.rsplit_once(".tmp-") else {
        return false;
    };
    !stem.is_empty() && suffix.len() == 32 && suffix.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// 回收一次操作的临时目录与维护记录（幂等；调用方必须已持有档位操作锁）。
///
/// 顺序：目录 → 业务日志（backup=null / cleaned）→ 维护记录；任一步失败都保留
/// 可重试依据。目录已经不存在时视为已删，不要求备份清单仍然完整。
pub fn cleanup_operation(
    paths: &SessionPaths,
    variant: WbVariant,
    record: &BackupLifecycle,
) -> CleanupOutcome {
    let dir = match transaction_dir(paths, variant, &record.operation_id) {
        Ok(dir) => dir,
        Err(reason) => return CleanupOutcome::Protected { reason },
    };
    let root = transactions_root(paths, variant);
    // 可信根是工具存储根：从 store_root 往下的每一级（含 backups/ 祖先）都不能是符号链接。
    if let Err(reason) = ensure_no_symlink_components(&paths.store_root, &dir) {
        return CleanupOutcome::Protected { reason };
    }
    match std::fs::symlink_metadata(&dir) {
        Ok(meta) if meta.is_dir() => {
            if let Err(error) = std::fs::remove_dir_all(&dir) {
                return CleanupOutcome::Pending {
                    reason: format!("临时目录删除失败：{error}"),
                };
            }
            if let Err(error) = sync_dir(&root) {
                return CleanupOutcome::Pending {
                    reason: format!("目录项持久化失败：{error}"),
                };
            }
        }
        Ok(meta) if meta.file_type().is_symlink() => {
            return CleanupOutcome::Protected {
                reason: "临时目录被替换为符号链接，已保留现场".to_string(),
            };
        }
        Ok(_) => {
            return CleanupOutcome::Protected {
                reason: "临时目录位置存在同名非目录文件，已保留现场".to_string(),
            };
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => {
            return CleanupOutcome::Pending {
                reason: format!("临时目录状态无法确认：{error}"),
            };
        }
    }

    if let Err(reason) = mark_operation_cleaned(paths, variant, record) {
        return CleanupOutcome::Pending { reason };
    }
    let file = match lifecycle_file(paths, variant, &record.operation_id) {
        Ok(file) => file,
        Err(reason) => return CleanupOutcome::Protected { reason },
    };
    match std::fs::remove_file(&file) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => {
            return CleanupOutcome::Pending {
                reason: format!("维护记录删除失败：{error}"),
            };
        }
    }
    if let Err(error) = sync_parent_of(&file) {
        return CleanupOutcome::Pending {
            reason: format!("维护记录目录项持久化失败：{error}"),
        };
    }
    CleanupOutcome::Cleaned
}

/// 业务日志标注备份已清理（`backup=null` + `cleanupState=cleaned`）。
///
/// 日志缺失不算失败（例如准备阶段失败的残留）；日志仍在且仍未完成时拒绝清理，
/// 避免把未完成业务的日志改成「已清理」。
pub(super) fn mark_operation_cleaned(
    paths: &SessionPaths,
    variant: WbVariant,
    record: &BackupLifecycle,
) -> Result<(), String> {
    let scan = session_link::scan_operations(paths);
    if !scan.complete {
        return Err("操作记录扫描不完整，本轮不更新业务日志".to_string());
    }
    let Some(mut operation) = scan.operations.into_iter().find(|operation| {
        operation.operation_id == record.operation_id && operation.variant == variant
    }) else {
        return Ok(());
    };
    if operation.phase.is_unfinished() {
        return Err("业务尚未完成，拒绝把操作日志标记为已清理".to_string());
    }
    operation.backup = None;
    operation.cleanup_state = Some(CLEANUP_STATE_CLEANED.to_string());
    operation.updated_at = now_ms();
    session_link::save_operation(paths, &operation)
}

// ---------------------------------------------------------------------------
// 维护入口：补清理与保护上报
// ---------------------------------------------------------------------------

/// 单条维护记录的处理判定。
pub(super) enum Decision {
    Clean,
    Protect(String),
}

/// 按操作日志阶段判断能否回收（只有可靠终态才授权删除）。
pub(super) fn decide_by_operation(operation: Option<&Operation>) -> Decision {
    let Some(operation) = operation else {
        return Decision::Protect("缺少操作日志，无法证明业务已完成，已保留材料".to_string());
    };
    if operation.lifecycle_version != Some(OPERATION_LIFECYCLE_VERSION) {
        return Decision::Protect(
            "操作日志缺少本版生命周期标记，无法作为删除授权，已保留材料".to_string(),
        );
    }
    if operation.phase == OpPhase::Completed {
        return Decision::Clean;
    }
    if operation.phase == OpPhase::Abandoned {
        if operation.cleanup_state.as_deref() == Some(CLEANUP_STATE_SAFE_TERMINATED) {
            return Decision::Clean;
        }
        return Decision::Protect(
            "操作已放弃但缺少「已验证安全终止」标记，已保留材料待人工确认".to_string(),
        );
    }
    Decision::Protect(
        operation
            .last_error
            .clone()
            .unwrap_or_else(|| "业务尚未完成，待恢复后清理".to_string()),
    )
}

/// 维护一个档位的临时备份：回收可安全回收的残留，保护其余并返回上报项。
///
/// 调用方必须已持有档位操作锁。扫描不完整（目录不可读/枚举失败/记录损坏）时
/// 本轮不做任何删除——无法限定影响范围时宁可保留。
pub fn maintain(paths: &SessionPaths, variant: WbVariant) -> Vec<TemporaryFileIssue> {
    let mut issues: Vec<TemporaryFileIssue> = Vec::new();
    // 进程被强杀时流式复制没有机会收尾：这里按「严格文件名 + 24 小时」兜底清理。
    // 失败只影响本次清理，不改变维护结论。
    let _ = sweep_orphan_stream_temps(&paths.data_root.join("projects"));
    let operation_scan = session_link::scan_operations(paths);
    let lifecycle_scan = scan_lifecycle(paths);

    for problem in &operation_scan.problems {
        issues.push(TemporaryFileIssue::needs_recovery(
            String::new(),
            None,
            None,
            format!("{OP_SCAN_PROBLEM_PREFIX}{problem}"),
        ));
    }
    for problem in &lifecycle_scan.problems {
        issues.push(TemporaryFileIssue::needs_recovery(
            String::new(),
            None,
            None,
            problem.clone(),
        ));
    }
    // 任何一处读不到/解析不了（操作日志或维护记录）都无法限定影响范围：本轮不删除。
    let deletions_allowed = operation_scan.complete
        && operation_scan.problems.is_empty()
        && lifecycle_scan.problems.is_empty();

    for mut record in lifecycle_scan
        .records
        .into_iter()
        .filter(|record| record.variant == variant)
    {
        let operation = operation_scan.operations.iter().find(|operation| {
            operation.operation_id == record.operation_id && operation.variant == variant
        });
        let decision = match record.state {
            BackupState::CleanupPending => Decision::Clean,
            BackupState::Allocating => match operation {
                // 本版契约：protected 之前禁止业务写入；扫描完整且无操作日志 ⇒ 尚未写业务。
                None if deletions_allowed => Decision::Clean,
                None => Decision::Protect(
                    "无法确认是否已写业务（扫描不完整），已保留准备残留".to_string(),
                ),
                Some(operation) => decide_by_operation(Some(operation)),
            },
            BackupState::Protected => decide_by_operation(operation),
        };
        match decision {
            Decision::Clean => {
                if !deletions_allowed {
                    issues.push(TemporaryFileIssue::needs_recovery(
                        record.operation_id.clone(),
                        record.session_id.clone(),
                        record.title.clone(),
                        "本轮扫描不完整，已跳过清理".to_string(),
                    ));
                    continue;
                }
                // 补转 cleanupPending 失败也继续尝试清理：目录归属由记录推导，
                // 不需要状态推进成功；失败时记录仍在，下次继续。
                let _ = mark_cleanup_pending(paths, &mut record, None);
                match cleanup_operation(paths, variant, &record) {
                    CleanupOutcome::Cleaned => {}
                    CleanupOutcome::Pending { reason } => {
                        issues.push(TemporaryFileIssue::cleanup_pending(
                            record.operation_id.clone(),
                            record.session_id.clone(),
                            record.title.clone(),
                            reason,
                        ));
                    }
                    CleanupOutcome::Protected { reason } => {
                        issues.push(TemporaryFileIssue::needs_recovery(
                            record.operation_id.clone(),
                            record.session_id.clone(),
                            record.title.clone(),
                            reason,
                        ));
                    }
                }
            }
            Decision::Protect(reason) => {
                issues.push(TemporaryFileIssue::needs_recovery(
                    record.operation_id.clone(),
                    record.session_id.clone(),
                    record.title.clone(),
                    reason,
                ));
            }
        }
    }
    issues
}

/// 清理失败后的即时落盘：把失败原因写回维护记录，作为下次补清理的依据。
pub fn record_cleanup_failure(
    paths: &SessionPaths,
    record: &BackupLifecycle,
    reason: &str,
) -> Result<(), String> {
    let mut candidate = record.clone();
    candidate.state = BackupState::CleanupPending;
    candidate.updated_at = now_ms();
    candidate.last_error = Some(reason.to_string());
    save_lifecycle(paths, &candidate)
}

/// 回收一个操作并处理失败：失败原因写回维护记录，业务结果不受影响。
pub fn cleanup_after_success(
    paths: &SessionPaths,
    variant: WbVariant,
    record: &BackupLifecycle,
) -> CleanupOutcome {
    let outcome = cleanup_operation(paths, variant, record);
    if let CleanupOutcome::Pending { reason } = &outcome {
        let _ = record_cleanup_failure(paths, record, reason);
    }
    outcome
}

/// 受控失败分支：尚未写业务（contract：protected 之前禁止业务写入）时回收自己的残留。
///
/// 先把「已验证安全终止」可靠写回维护记录再回收；写不进去就保留 allocating 记录，
/// 由下次维护入口按「无操作日志」判定回收。
pub fn reclaim_unwritten(
    paths: &SessionPaths,
    variant: WbVariant,
    record: &mut BackupLifecycle,
    reason: &str,
) -> CleanupOutcome {
    let mut candidate = record.clone();
    candidate.state = BackupState::CleanupPending;
    candidate.updated_at = now_ms();
    candidate.last_error = Some(reason.to_string());
    match save_lifecycle(paths, &candidate) {
        Ok(()) => {
            *record = candidate;
            cleanup_operation(paths, variant, record)
        }
        Err(error) => CleanupOutcome::Pending {
            reason: format!("安全终止标记写入失败（{error}），已保留准备残留待下次维护"),
        },
    }
}

#[cfg(test)]
mod orphan_tmp_tests {
    use super::*;

    fn sandbox(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("wb-shift-orphan-tmp-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("建临时目录");
        dir
    }

    fn write_file(path: &std::path::Path, age_hours: u64) {
        std::fs::write(path, b"x").expect("写文件");
        let modified =
            std::time::SystemTime::now() - std::time::Duration::from_secs(age_hours * 3600);
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .expect("打开文件");
        file.set_times(std::fs::FileTimes::new().set_modified(modified))
            .expect("设置 mtime");
    }

    /// 只认 `<stem>.tmp-<32 位十六进制>`，其它名字一律不算。
    #[test]
    fn name_matching_is_strict() {
        let hex = "0123456789abcdef0123456789abcdef";
        assert!(is_orphan_stream_tmp_name(std::ffi::OsStr::new(&format!(
            "sess-1.tmp-{hex}"
        ))));
        assert!(!is_orphan_stream_tmp_name(std::ffi::OsStr::new(&format!(
            "sess-1.tmp-{hex}0"
        ))));
        assert!(!is_orphan_stream_tmp_name(std::ffi::OsStr::new(
            "sess-1.tmp-zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"
        )));
        assert!(!is_orphan_stream_tmp_name(std::ffi::OsStr::new(
            "sess-1.jsonl"
        )));
        assert!(!is_orphan_stream_tmp_name(std::ffi::OsStr::new(
            ".tmp-0123456789abcdef0123456789abcdef"
        )));
    }

    /// 只删「严格名字 + 超过 24 小时」的普通文件；新文件、异名文件、深层目录都要正确处理。
    #[test]
    fn sweep_removes_only_old_matching_files() {
        // 空路径（VS Code 命名空间）不得拼成相对路径去扫当前工作目录。
        assert_eq!(
            sweep_orphan_stream_temps(std::path::Path::new("")),
            0,
            "空 projects 根必须直接返回"
        );
        let root = sandbox("sweep");
        let nested = root.join("proj").join("workspace");
        std::fs::create_dir_all(&nested).expect("建嵌套目录");
        let hex = "0123456789abcdef0123456789abcdef";

        let old_orphan = nested.join(format!("sess-old.tmp-{hex}"));
        write_file(&old_orphan, 25);
        let fresh_orphan = nested.join(format!("sess-new.tmp-{hex}"));
        write_file(&fresh_orphan, 1);
        let wrong_name = nested.join("sess-other.tmp-not-a-uuid");
        write_file(&wrong_name, 25);
        let deep = nested.join("deeper");
        std::fs::create_dir_all(&deep).expect("建更深目录");
        let deep_orphan = deep.join(format!("sess-deep.tmp-{hex}"));
        write_file(&deep_orphan, 30);

        let removed = sweep_orphan_stream_temps(&root);
        assert_eq!(removed, 2, "应删除两处过期孤儿临时文件");
        assert!(!old_orphan.exists());
        assert!(!deep_orphan.exists());
        assert!(
            fresh_orphan.exists(),
            "24 小时内可能是正在进行的复制，不得删除"
        );
        assert!(wrong_name.exists(), "名字不匹配的文件一律不碰");

        let _ = std::fs::remove_dir_all(&root);
    }
}

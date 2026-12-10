//! 复制前的准备与校验：目标解析、成员有效性、关联存储就绪，以及备份清理报告。
use super::plan::CopyContext;
use super::*;
/// 目标解析：组内目标账号是否已有可复用的有效副本。
pub(in crate::modules::session) struct TargetResolution {
    pub(in crate::modules::session) group_id: Option<String>,
    pub(in crate::modules::session) existing_link: Option<String>,
}

/// 目标账号在关联组内的 active 成员是否真实有效：正文可验证 + 会话行归属正确。
pub(in crate::modules::session) fn member_is_valid(
    paths: &SessionPaths,
    member: &LinkMember,
) -> bool {
    let Some(body) = find_project_jsonl(paths, &member.session_id) else {
        return false;
    };
    // 只判定「正文可验证」，不取正文：走摘要入口，大文件不读正文。
    match session_link::read_content_digests(&body, &member.session_id) {
        ContentState::Ready(_) => {}
        ContentState::Missing | ContentState::Unavailable(_) => return false,
    }
    session_row_owner(paths, &member.session_id).is_some_and(|owner| owner == member.uid)
}

/// 解析（variant, 来源会话）所属组，以及目标账号是否已有有效副本。
pub(in crate::modules::session) fn resolve_target(
    context: &CopyContext,
    cid: &str,
) -> Result<TargetResolution, String> {
    let store = match session_link::load_store(context.paths) {
        StoreState::Missing => {
            return Ok(TargetResolution {
                group_id: None,
                existing_link: None,
            })
        }
        StoreState::Ready(store) => store,
        StoreState::Unavailable(reason) => {
            return Err(format!("{reason}；已阻止复制"));
        }
    };
    // 身份查找按**源档**（跨档组的源成员记源档位，组级 variant 不参与判定）。
    let Some(group) = session_link::find_group_for_identity(
        &store,
        context.source_variant,
        context.source_uid,
        cid,
    ) else {
        return Ok(TargetResolution {
            group_id: None,
            existing_link: None,
        });
    };
    let group_id = Some(group.id.clone());
    let Some(member) = session_link::active_member_for(group, context.target_uid) else {
        return Ok(TargetResolution {
            group_id,
            existing_link: None,
        });
    };
    if member_is_valid(context.paths, member) {
        return Ok(TargetResolution {
            group_id,
            existing_link: Some(member.session_id.clone()),
        });
    }
    // 失效成员保留记录、不自动复活；本次会重建一个新成员。
    Ok(TargetResolution {
        group_id,
        existing_link: None,
    })
}

/// 首次使用时先落地空的关联存储。
///
/// 保证「操作日志出现」一定晚于「主文件存在」，否则刚预分配的操作日志会被
/// `load_store` 的残留痕迹规则误判成「主文件缺失但残留未完成操作」而自锁。
/// 存储损坏/未知版本/权限失败时同样在这里拒绝，绝不降级成空表。
pub(in crate::modules::session) fn ensure_link_store_ready(
    paths: &SessionPaths,
) -> Result<(), String> {
    match session_link::load_store(paths) {
        StoreState::Missing => {
            session_link::with_link_store_write(paths, |_| Ok(()))?;
            Ok(())
        }
        StoreState::Ready(_) => Ok(()),
        StoreState::Unavailable(reason) => Err(format!("{reason}；已阻止复制")),
    }
}

/// 业务完成后的收尾：可靠转 cleanupPending 再回收；失败只报告，不改业务结果。
pub(in crate::modules::session) fn finish_backup_cleanup(
    paths: &SessionPaths,
    variant: WbVariant,
    lifecycle: &mut BackupLifecycle,
) -> CleanupOutcome {
    if let Err(error) = session_backup::mark_cleanup_pending(paths, lifecycle, None) {
        // 业务已完成、维护记录仍是 protected：下次维护按 Completed 补转后清理。
        return CleanupOutcome::Pending {
            reason: format!("清理状态推进失败（{error}）"),
        };
    }
    session_backup::cleanup_after_success(paths, variant, lifecycle)
}

/// 复制预检：源正文大小口径（磁盘 = 源 × 1.2，内存峰值按**实际要走的写入路径**估算）。
///
/// `confirmed` 来自请求参数（缺省 `false` 保持旧行为），core 不读环境变量决定用户行为：
/// 物理约束不足 → `Rejected(差额)`；≥1GB 未确认 → `NeedsConfirm(五要素)`；容量探测结果
/// 由调用方通过 [`PreflightSystem`] 注入。
///
/// 流式开关关闭时复制会退回整份读入内存，此时必须按 3× 源大小估算——两条路径的峰值差
/// 一个数量级，共用一个估算会把大文件复制误拒（ISS-04 与 ISS-01 的口径必须同源）。
pub(in crate::modules::session) fn preflight_copy_source(
    source_path: &Path,
    confirmed: bool,
    system: &PreflightSystem,
) -> Result<PreflightOutcome, String> {
    let source_len = std::fs::metadata(source_path)
        .map_err(|error| format!("内容信息读取失败：{error}"))?
        .len();
    let mode = if session_link::stream_verify_enabled() {
        TransferMode::Copy
    } else {
        TransferMode::CopyBuffered
    };
    Ok(preflight_large_transfer(
        source_len, 0, mode, confirmed, system,
    ))
}

/// 维护入口补清成功后，把仍写着 pending 路径的成功项改成 cleaned / null。
///
/// `symlink_metadata` 把符号链接也视为「还在」，避免把拒绝删除的链接目标标成已清理。
pub(in crate::modules::session) fn reconcile_reported_cleanup(items: &mut [Value]) {
    for item in items {
        if item.get("cleanupState").and_then(Value::as_str) != Some("pending") {
            continue;
        }
        let still_there = item
            .get("backup")
            .and_then(Value::as_str)
            .is_some_and(|path| std::fs::symlink_metadata(path).is_ok());
        if still_there {
            continue;
        }
        item["backup"] = json!(null);
        if item.get("backupManifest").is_some() {
            item["backupManifest"] = json!(null);
        }
        item["cleanupState"] = json!("cleaned");
        if let Some(object) = item.as_object_mut() {
            object.remove("cleanupError");
        }
    }
}

/// 清理结果到报告字段的投影：已清理不展示路径；待清理保留位置与原因。
pub(in crate::modules::session) fn report_cleanup(
    cleanup: &CleanupOutcome,
    dir: &Path,
) -> (Option<String>, &'static str, Option<String>) {
    match cleanup {
        CleanupOutcome::Cleaned => (None, "cleaned", None),
        CleanupOutcome::Pending { reason } => (
            Some(dir.to_string_lossy().to_string()),
            "pending",
            Some(reason.clone()),
        ),
        CleanupOutcome::Protected { reason } => (
            Some(dir.to_string_lossy().to_string()),
            "pending",
            Some(reason.clone()),
        ),
    }
}

/// 复制预检接线用例：磁盘 = 源 × 1.2；内存峰值按写入路径分档（流式脱钩 / 整份读入 3×），不足给差额。
#[cfg(test)]
mod preflight_copy_tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;
    const MIB: u64 = 1024 * 1024;

    fn ample_system() -> PreflightSystem {
        PreflightSystem {
            available_mem_bytes: 16 * GIB,
            free_disk_bytes: 64 * GIB,
        }
    }

    /// <64 MiB 走 helper 直接放行（helper 读真实元数据）。
    #[test]
    fn copy_small_file_is_allowed_via_helper() {
        let root = std::env::temp_dir().join(format!("wb-copy-preflight-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("src.jsonl");
        std::fs::write(&source, vec![b'x'; 100 * 1024]).unwrap();

        let outcome = preflight_copy_source(&source, false, &ample_system());
        assert!(
            matches!(outcome, Ok(PreflightOutcome::Allowed)),
            "小文件应放行，实际 {outcome:?}"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// 源不存在：helper 返回读取失败错误，不进入预检判定。
    #[test]
    fn copy_missing_source_errors_before_preflight() {
        let outcome = preflight_copy_source(
            Path::new("does-not-exist-copy-source.jsonl"),
            false,
            &ample_system(),
        );
        assert!(outcome.is_err());
    }

    /// 复制磁盘口径 = 源 × 1.2；内存峰值随写入路径分档：流式不按线性估算，整份读入才是 3×。
    #[test]
    fn copy_disk_is_1_2_times_source_and_mem_follows_write_path() {
        let source = 1_200 * MIB;
        let outcome =
            preflight_large_transfer(source, 0, TransferMode::Copy, false, &ample_system());
        let PreflightOutcome::NeedsConfirm(confirm) = outcome else {
            panic!("应需确认，实际 {outcome:?}");
        };
        assert_eq!(confirm.disk_needed_bytes, source * 12 / 10);
        assert!(
            confirm.est_mem_peak_bytes < source / 8,
            "流式复制的内存估算必须与文件大小脱钩，实际 {}",
            confirm.est_mem_peak_bytes
        );

        let buffered = preflight_large_transfer(
            source,
            0,
            TransferMode::CopyBuffered,
            false,
            &ample_system(),
        );
        let PreflightOutcome::NeedsConfirm(buffered) = buffered else {
            panic!("应需确认，实际 {buffered:?}");
        };
        assert_eq!(buffered.est_mem_peak_bytes, source * 3);
    }

    /// 1.2 GiB 未确认 → 需确认；确认后放行。
    #[test]
    fn copy_1_2_gib_needs_confirm_then_allowed() {
        let source = (1.2 * GIB as f64) as u64;
        let outcome =
            preflight_large_transfer(source, 0, TransferMode::Copy, false, &ample_system());
        assert!(matches!(outcome, PreflightOutcome::NeedsConfirm(..)));
        let confirmed =
            preflight_large_transfer(source, 0, TransferMode::Copy, true, &ample_system());
        assert_eq!(confirmed, PreflightOutcome::Allowed);
    }

    /// 内存 / 磁盘不足：拒绝文案带「还差」差额。
    ///
    /// 内存拒绝只对**整份读入**路径成立；流式复制在同样条件下必须能进入确认框。
    #[test]
    fn copy_shortfall_rejects_with_delta() {
        let source = 2 * GIB;
        let tight_mem = PreflightSystem {
            available_mem_bytes: GIB,
            free_disk_bytes: 64 * GIB,
        };
        let rejected =
            preflight_large_transfer(source, 0, TransferMode::CopyBuffered, false, &tight_mem);
        let PreflightOutcome::Rejected(reason) = rejected else {
            panic!("内存不足应拒绝，实际 {rejected:?}");
        };
        assert!(reason.contains("可用物理内存不足"), "{reason}");
        assert!(reason.contains("还差"), "{reason}");

        let streaming = preflight_large_transfer(source, 0, TransferMode::Copy, false, &tight_mem);
        assert!(
            matches!(streaming, PreflightOutcome::NeedsConfirm(_)),
            "同样内存下流式复制不应被拒绝，实际 {streaming:?}"
        );

        let tight_disk = PreflightSystem {
            available_mem_bytes: 16 * GIB,
            free_disk_bytes: GIB,
        };
        let rejected = preflight_large_transfer(source, 0, TransferMode::Copy, false, &tight_disk);
        let PreflightOutcome::Rejected(reason) = rejected else {
            panic!("磁盘不足应拒绝，实际 {rejected:?}");
        };
        assert!(reason.contains("磁盘空间不足"), "{reason}");
        assert!(reason.contains("还差"), "{reason}");
    }
}

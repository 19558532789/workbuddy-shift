//! 同步写入应用的原子操作：正文替换 / 还原、数据库行与基线提交、归档状态动作。
use super::*;
/// 目标正文相对本次操作的状态。
pub(in crate::modules::session) enum SyncBodyState {
    /// 已经是本次写入的内容。
    Ours,
    /// 仍是覆盖前的内容（尚未写入，或已被还原）。
    PreSync,
    /// 追加写只写了尾段的一部分：长度在覆盖前与写入后之间，且前缀与尾段均已核验。
    /// 恢复必须先截断到覆盖前长度再重放，不能直接当未知内容拒绝。
    PartialAppend,
    /// 正文不存在。
    Gone,
    /// 两者都不是：可能被其它程序改动，停止恢复，不覆盖未知内容。
    Unknown(String),
}

pub(in crate::modules::session) fn classify_sync_body(
    target_body_path: &Path,
    backup_dir: &Path,
    manifest: &SyncBackupManifest,
    expected_digest: &str,
) -> SyncBodyState {
    // Q1：新清单不再整篇 parse 2 GB 正文来判「是不是我们写的」。
    // - append：按长度区分（写入后长度 / 覆盖前长度 / 半截尾段）；
    // - 整写新清单：先按长度筛，再流式 hash 与清单原始摘要对比（旧清单仍走原口径）。
    if let Some(original_len) = manifest.original_len {
        return match std::fs::metadata(target_body_path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => SyncBodyState::Gone,
            Err(error) => {
                SyncBodyState::Unknown(format!("目标内容无法验证（{error}），已停止保存"))
            }
            Ok(meta) => {
                let len = meta.len();
                if manifest.expected_len == Some(len) {
                    SyncBodyState::Ours
                } else if len == original_len {
                    SyncBodyState::PreSync
                } else if len > original_len
                    && manifest.expected_len.is_some_and(|expected| len < expected)
                {
                    // 半截尾段：只在前缀摘要与「尾段前缀」都核验通过后才认成自己写的。
                    let Some(original_raw) = manifest.original_raw_digest.as_deref() else {
                        return SyncBodyState::Unknown(
                            "追加清单缺少覆盖前摘要，无法验证半截尾段".to_string(),
                        );
                    };
                    match session_link::hash_file_prefix(target_body_path, original_len) {
                        Ok(prefix) if prefix == original_raw => {}
                        Ok(_) => {
                            return SyncBodyState::Unknown(
                                "目标内容前缀已被改动，已停止保存，不覆盖未知内容".to_string(),
                            );
                        }
                        Err(reason) => {
                            return SyncBodyState::Unknown(format!(
                                "目标内容无法验证（{reason}），已停止保存"
                            ));
                        }
                    }
                    let tail = backup_dir.join(&manifest.incoming.body_file);
                    match tail_prefix_matches(target_body_path, original_len, len, &tail) {
                        Ok(true) => SyncBodyState::PartialAppend,
                        Ok(false) => SyncBodyState::Unknown(
                            "目标内容尾部与本次保存版本不一致（可能被其它程序改动），已停止保存，不覆盖未知内容"
                                .to_string(),
                        ),
                        Err(reason) => SyncBodyState::Unknown(reason),
                    }
                } else {
                    SyncBodyState::Unknown(
                        "目标内容与本次保存及覆盖前版本都不一致（可能被其它程序改动），已停止保存，不覆盖未知内容"
                            .to_string(),
                    )
                }
            }
        };
    }
    if let Some(expected_len) = manifest.expected_len {
        // 不能只看长度：覆盖写的来源与目标如果行数/行宽凑巧相同（例如两边各追加两条
        // 同长度记录），覆盖前正文的长度恰好等于写入后长度。长度相等时必须再比摘要，
        // 否则会把「还没写」误判成「已被别人改动」，整次同步直接拒绝。
        return match std::fs::metadata(target_body_path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => SyncBodyState::Gone,
            Err(error) => SyncBodyState::Unknown(format!(
                "目标内容无法验证（{error}），已停止保存"
            )),
            Ok(meta) if meta.len() == expected_len || manifest.pre_sync_len == Some(meta.len()) => {
                let digest = match session_link::hash_file_stream(target_body_path) {
                    Ok(digest) => digest,
                    Err(reason) => {
                        return SyncBodyState::Unknown(format!(
                            "目标内容无法验证（{reason}），已停止保存"
                        ));
                    }
                };
                if digest == manifest.incoming.body_raw_digest {
                    SyncBodyState::Ours
                } else if digest == manifest.target.body_raw_digest {
                    SyncBodyState::PreSync
                } else {
                    SyncBodyState::Unknown(
                        "目标内容与本次保存及覆盖前版本都不一致（可能被其它程序改动），已停止保存，不覆盖未知内容"
                            .to_string(),
                    )
                }
            }
            Ok(_) => SyncBodyState::Unknown(
                "目标内容与本次保存及覆盖前版本都不一致（可能被其它程序改动），已停止保存，不覆盖未知内容"
                    .to_string(),
            ),
        };
    }
    // 旧清单（没有 originalLen / expectedLen）：版本判定仍是「整份/流式摘要」口径。
    let pre_sync_raw_digest = manifest.target.body_raw_digest.as_str();
    match session_link::read_content_digests(target_body_path, &manifest.target.session_id) {
        ContentState::Ready(content) if content.normalized.total_digest == expected_digest => {
            SyncBodyState::Ours
        }
        ContentState::Ready(content) if content.full_digest == pre_sync_raw_digest => {
            SyncBodyState::PreSync
        }
        ContentState::Ready(_) => SyncBodyState::Unknown(
            "目标内容与本次保存及覆盖前版本都不一致（可能被其它程序改动），已停止保存，不覆盖未知内容"
                .to_string(),
        ),
        ContentState::Missing => SyncBodyState::Gone,
        ContentState::Unavailable(reason) => SyncBodyState::Unknown(format!(
            "目标内容无法验证（{reason}），已停止保存"
        )),
    }
}

/// 半截尾段核验：目标在 `original_len` 之后追加的字节，必须恰好是待写入尾段的前缀。
///
/// 只读比较，不把 2 GB 读进内存；尾段文件本身已在 `verify_sync_backup` 核过摘要。
fn tail_prefix_matches(
    target_body_path: &Path,
    original_len: u64,
    received_len: u64,
    tail_path: &Path,
) -> Result<bool, String> {
    use std::io::{BufReader, Read, Seek, SeekFrom};

    if received_len <= original_len {
        return Ok(false);
    }
    let appended = received_len - original_len;
    let mut target = std::fs::File::open(target_body_path)
        .map_err(|error| format!("目标内容无法验证（{error}），已停止保存"))?;
    target
        .seek(SeekFrom::Start(original_len))
        .map_err(|error| format!("目标内容无法验证（{error}），已停止保存"))?;
    let tail = std::fs::File::open(tail_path)
        .map_err(|error| format!("待保存尾段无法读取（{error}），已停止保存"))?;
    let tail_len = tail
        .metadata()
        .map_err(|error| format!("待保存尾段无法读取（{error}），已停止保存"))?
        .len();
    if appended > tail_len {
        return Ok(false);
    }
    let mut target_reader = BufReader::with_capacity(1024 * 1024, target);
    let mut tail_reader = BufReader::with_capacity(1024 * 1024, tail);
    let mut left = appended;
    let mut target_buf = vec![0u8; 1024 * 1024];
    let mut tail_buf = vec![0u8; 1024 * 1024];
    while left > 0 {
        let chunk = left.min(target_buf.len() as u64) as usize;
        target_reader
            .read_exact(&mut target_buf[..chunk])
            .map_err(|error| format!("目标内容无法验证（{error}），已停止保存"))?;
        tail_reader
            .read_exact(&mut tail_buf[..chunk])
            .map_err(|error| format!("待保存尾段无法读取（{error}），已停止保存"))?;
        if target_buf[..chunk] != tail_buf[..chunk] {
            return Ok(false);
        }
        left -= chunk as u64;
    }
    Ok(true)
}

/// 从备份目录取待写入正文并原子替换目标正文：写入的字节等于备份的字节。
///
/// Q1：整写走「流式复制到同目录临时文件 + rename」，append 走「截断点 seek + 只写尾段」；
/// 两者都不再把 GB 级正文读进内存，也不再在写后整篇 parse 252k 行。
pub(in crate::modules::session) fn apply_sync_body(
    paths: &SessionPaths,
    backup_dir: &Path,
    manifest: &SyncBackupManifest,
    expected_digest: &str,
) -> Result<NormalizedContent, String> {
    let target_body_path = validated_target_body_path(paths, manifest)?;
    if let Some(original_len) = manifest.original_len {
        append_sync_tail(&target_body_path, backup_dir, manifest, original_len)?;
        if let Some(normalized) = load_expected_normalized(backup_dir) {
            if normalized.total_digest != expected_digest {
                return Err("期望内容身份与本次写入摘要不一致，未按成功处理".to_string());
            }
            return Ok(normalized);
        }
        // 只有 append 清单才会走到这里；没有期望身份就只能整篇回读（旧数据的兜底）。
        return read_back_normalized(
            &target_body_path,
            &manifest.target.session_id,
            expected_digest,
        );
    }

    let incoming = backup_dir.join(&manifest.incoming.body_file);
    durable_copy_from_backup(&incoming, &target_body_path)?;
    let written = session_link::hash_file_stream(&target_body_path)
        .map_err(|error| format!("同步内容保存后无法确认：{error}"))?;
    if written != manifest.incoming.body_raw_digest {
        return Err("同步内容保存后校验不一致，未按成功处理".to_string());
    }
    if let Some(normalized) = load_expected_normalized(backup_dir) {
        if normalized.total_digest != expected_digest {
            return Err("期望内容身份与本次写入摘要不一致，未按成功处理".to_string());
        }
        return Ok(normalized);
    }
    // 旧清单：没有 expected-normalized.json，按原有口径逐行读回。
    read_back_normalized(
        &target_body_path,
        &manifest.target.session_id,
        expected_digest,
    )
}

/// 写后兜底：整篇/流式回读并核对归一化总摘要（只服务旧清单）。
fn read_back_normalized(
    target_body_path: &Path,
    target_session_id: &str,
    expected_digest: &str,
) -> Result<NormalizedContent, String> {
    match session_link::read_content_digests(target_body_path, target_session_id) {
        ContentState::Ready(read_back) if read_back.normalized.total_digest == expected_digest => {
            Ok(read_back.normalized)
        }
        ContentState::Ready(_) => Err("同步内容保存后校验不一致，未按成功处理".to_string()),
        ContentState::Missing => Err("同步内容保存后不存在，未按成功处理".to_string()),
        ContentState::Unavailable(reason) => Err(format!("同步内容保存后无法确认：{reason}")),
    }
}

/// 测试专用的崩溃注入点：命中环境变量时打印标记并挂起，由父测试进程 kill。
/// 仅 `#[cfg(test)]` 生效，生产构建里是空函数。
#[cfg(test)]
fn q1_crash_pause(stage: &str) {
    use std::io::Write;
    if std::env::var("WB_SHIFT_Q1_CRASH_STAGE").ok().as_deref() == Some(stage) {
        println!("Q1_CRASH_READY {stage}");
        let _ = std::io::stdout().flush();
        std::thread::sleep(std::time::Duration::from_secs(120));
    }
}

#[cfg(not(test))]
fn q1_crash_pause(_stage: &str) {}

/// 追加写：先核验目标长度仍等于覆盖前长度，再从该偏移写入尾段并 `sync_all`。
///
/// 用 `seek` + `write` 而不是 `append(true)`：后者会忽略 seek、始终写在文件末尾，
/// 一旦目标被外部追加过就会把尾段写到未知内容之后。
fn append_sync_tail(
    target_body_path: &Path,
    backup_dir: &Path,
    manifest: &SyncBackupManifest,
    original_len: u64,
) -> Result<(), String> {
    use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};

    let current = std::fs::metadata(target_body_path)
        .map_err(|error| format!("目标内容信息读取失败：{error}"))?
        .len();
    if current != original_len {
        return Err(
            "目标内容长度与备份记录的覆盖前长度不一致，未追加（不截断未知内容）".to_string(),
        );
    }
    let tail_path = backup_dir.join(&manifest.incoming.body_file);
    let input = std::fs::File::open(&tail_path)
        .map_err(|error| format!("待保存内容备份读取失败：{error}"))?;
    let mut reader = BufReader::with_capacity(1024 * 1024, input);
    let output = std::fs::OpenOptions::new()
        .write(true)
        .open(target_body_path)
        .map_err(|error| format!("同步内容保存失败：{error}"))?;
    let mut writer = BufWriter::with_capacity(1024 * 1024, output);
    q1_crash_pause("before-seek");
    writer
        .get_mut()
        .seek(SeekFrom::Start(original_len))
        .map_err(|error| format!("同步内容保存失败：{error}"))?;
    let mut buffer = vec![0u8; 1024 * 1024];
    let mut chunks = 0usize;
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|error| format!("待保存内容备份读取失败：{error}"))?;
        if read == 0 {
            break;
        }
        writer
            .write_all(&buffer[..read])
            .map_err(|error| format!("同步内容保存失败：{error}"))?;
        chunks += 1;
        if chunks == 1 {
            q1_crash_pause("mid-tail");
        }
    }
    writer
        .flush()
        .map_err(|error| format!("同步内容保存失败：{error}"))?;
    drop(writer);
    session_backup::sync_file(target_body_path)
        .map_err(|error| format!("同步内容保存失败：{error}"))?;
    q1_crash_pause("after-sync-all");
    let written = std::fs::metadata(target_body_path)
        .map_err(|error| format!("目标内容信息读取失败：{error}"))?
        .len();
    if manifest.expected_len != Some(written) {
        return Err("追加后目标内容长度与计划不一致，未按成功处理".to_string());
    }
    Ok(())
}

/// 整写：把备份正文流式复制到目标同目录临时文件，`sync_all` 后原子替换并持久化父目录。
fn durable_copy_from_backup(source: &Path, dest: &Path) -> Result<(), String> {
    use std::io::{BufWriter, Read, Write};

    let name = dest
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_default();
    let tmp = dest.with_file_name(format!("{name}.tmp-{}", uuid::Uuid::new_v4().simple()));
    let result = (|| -> Result<(), String> {
        let mut reader = std::fs::File::open(source)
            .map_err(|error| format!("待保存内容备份读取失败：{error}"))?;
        let output = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|error| format!("同步内容保存失败：{error}"))?;
        let mut writer = BufWriter::with_capacity(1024 * 1024, output);
        let mut buffer = vec![0u8; 1024 * 1024];
        loop {
            let read = reader
                .read(&mut buffer)
                .map_err(|error| format!("待保存内容备份读取失败：{error}"))?;
            if read == 0 {
                break;
            }
            writer
                .write_all(&buffer[..read])
                .map_err(|error| format!("同步内容保存失败：{error}"))?;
        }
        writer
            .flush()
            .map_err(|error| format!("同步内容保存失败：{error}"))?;
        writer
            .get_ref()
            .sync_all()
            .map_err(|error| format!("同步内容保存失败：{error}"))?;
        drop(writer);
        std::fs::rename(&tmp, dest).map_err(|error| format!("同步内容保存失败：{error}"))?;
        session_backup::sync_parent_of(dest)
            .map_err(|error| format!("同步内容保存失败：{error}"))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// 事务内更新目标行 updated_at：命中归属（owner = 目标 uid）且未删除。
///
/// 目标行状态的条件写入要求：事务内按前置状态等值匹配，避免覆盖并发改动。
pub(in crate::modules::session) struct StatusChange<'a> {
    /// 覆盖前的 `status`（事务内 WHERE 条件）。
    pub(in crate::modules::session) before: String,
    /// 本次要写入的状态。
    pub(in crate::modules::session) after: &'a str,
}

/// 更新目标会话行：`updated_at` 恒写，状态只在本次获得授权时按前置值条件写入。
///
/// 只改 updated_at（与本次状态）；sessionId、标题与 custom_title 必须与覆盖前一致（R4）。
///
/// `incoming_activity_at` 是**本次待写入正文**里最新一条记录的时间戳（由调用方从清单
/// 里那份已核验摘要的字节算出，见 `SyncBackupPayload::latest_activity_at`）。目标表有
/// `last_activity_at` 列时用它维护侧栏「活跃时间」：取值 max(目标行当前值, 该时间戳)，
/// **只前进不回退**（目标侧可能已经比来源更新）。`None` 表示本次不写这一列——只同步
/// 归档（正文零写入）与「旧清单没有该字段」都走这一支：保持现值，不报错，也不回读目标
/// 正文（那会引入 TOCTOU）。
///
/// **候选值先夹到本次写入时间戳**（`new_updated_at` 就是本次 `updated_at` 的取值，语义
/// 上等于「现在」），夹完再取 max，见 [`clamp_incoming_activity`]：来源机时钟超前、或
/// 正文里混进一条未来时间戳时，写进目标行的活跃时间不能跑到未来——`max()` 语义会让这个
/// 未来值**永久粘住**，之后每次同步都比不过它，列表里这条会话会一直顶在最前面。
pub(in crate::modules::session) fn update_target_session_row(
    paths: &SessionPaths,
    target: &OperationMember,
    new_updated_at: i64,
    before: Option<&SyncBackupRow>,
    status_change: Option<&StatusChange<'_>>,
    incoming_activity_at: Option<i64>,
) -> Result<(), String> {
    let mut conn = open_db(&paths.workbuddy_db(), false)
        .ok_or_else(|| "会话数据无法打开，未同步".to_string())?;
    if !table_exists(&conn, "sessions") {
        return Err("会话数据缺少数据表，未同步".to_string());
    }
    // 写事务的提交必须可靠持久：在本次实际写连接上确认 synchronous ≥ FULL。
    session_backup::ensure_full_synchronous(&conn)?;
    let tx = conn
        .transaction()
        .map_err(|error| format!("会话数据事务开启失败：{error}"))?;
    // 老库没有 `last_activity_at`（整列都不碰）与「本次没有可写的时间」都走同一条
    // 短路：其余列照常写，SQL 里不出现该列，也就不会把现值改成 NULL。
    let write_activity =
        incoming_activity_at.is_some() && column_exists(&tx, "sessions", "last_activity_at");
    // 写入前先读出当前值：只前进不回退，所以期望值要在这里算出来，不能交给 SQL 里的
    // MAX()——回读校验需要一个确定的期望值，而不是「比一下大小」。
    let before_activity = if write_activity {
        read_activity_at(&tx, &target.session_id)?
    } else {
        None
    };
    let expected_activity = advance_activity_at(
        before_activity,
        clamp_incoming_activity(incoming_activity_at, new_updated_at),
    );

    // 状态写入用条件 UPDATE：目标在事务内被改为活跃态/被取消归档时 affected 为 0，
    // 事务外的一次读取不能替代事务内的条件。
    // SET 子句按列存在性拼接（老库可能没有 status / last_activity_at 之一或都没有），
    // 占位符按拼接顺序绑定；WHERE 条件最后追加，参数顺序与字符串顺序必须一致。
    let mut sets: Vec<&str> = vec!["updated_at = ?"];
    let mut params: Vec<rusqlite::types::Value> =
        vec![rusqlite::types::Value::Integer(new_updated_at)];
    if write_activity {
        sets.push("last_activity_at = ?");
        params.push(match expected_activity {
            Some(timestamp) => rusqlite::types::Value::Integer(timestamp),
            None => rusqlite::types::Value::Null,
        });
    }
    if let Some(change) = status_change {
        sets.push("status = ?");
        params.push(rusqlite::types::Value::Text(change.after.to_string()));
    }
    let mut sql = format!(
        "UPDATE sessions SET {} WHERE id = ? AND user_id = ? AND deleted_at IS NULL",
        sets.join(", ")
    );
    params.push(rusqlite::types::Value::Text(target.session_id.clone()));
    params.push(rusqlite::types::Value::Text(target.uid.clone()));
    if let Some(change) = status_change {
        // `status = after` 这一支是幂等重放：数据库已提交但阶段标记未推进时，恢复会
        // 再跑一次本函数。前置值不匹配就不写——现场漂移出来的活跃态、未知值都不会
        // 命中这两个条件（`active` 作为**记录在案**的前置值可以写，那是可归档的
        // 历史残留态，见 `ARCHIVE_TARGET_TERMINAL_STATUSES`）。
        sql.push_str(" AND (status = ? OR status = ?)");
        params.push(rusqlite::types::Value::Text(change.before.clone()));
        params.push(rusqlite::types::Value::Text(change.after.to_string()));
    }
    let affected = tx
        .execute(&sql, rusqlite::params_from_iter(params.iter()))
        .map_err(|error| format!("目标会话记录更新失败：{error}"))?;
    if affected != 1 {
        return Err(
            "目标会话记录归属校验失败：会话不存在、不属于目标账号或已被删除，未按成功处理"
                .to_string(),
        );
    }
    // 活跃时间在事务内回读校验：写入后的值必须等于期望值，且不小于写入前（只前进不回退）。
    // 事务外的读取证明不了本次 UPDATE 的产物。
    if write_activity {
        let after_activity = read_activity_at(&tx, &target.session_id)?;
        if after_activity != expected_activity {
            return Err("目标会话记录的活跃时间未按本次保存生效，已回滚本次更新".to_string());
        }
        if after_activity
            .zip(before_activity)
            .is_some_and(|(after, before)| after < before)
        {
            return Err("目标会话记录的活跃时间被改小，已回滚本次更新".to_string());
        }
    }
    match (read_session_row(&tx, &target.session_id)?, before) {
        (None, _) => return Err("目标会话记录保存后不可见，未按成功处理".to_string()),
        (Some(after), Some(before)) => {
            if after.session_id != before.session_id
                || after.user_id != before.user_id
                || after.title != before.title
                || after.custom_title != before.custom_title
            {
                return Err(
                    "目标会话记录的归属或标题在保存期间发生变化，已回滚本次更新".to_string()
                );
            }
            if after.updated_at != Some(new_updated_at) {
                return Err("目标会话记录更新时间未按本次保存生效，未按成功处理".to_string());
            }
            // 只在本次确实写状态时才校验状态。不写状态的正文同步里，目标被第三方
            // 从 completed 改成 active 属于与本次无关的変化，保留当前状态继续补完
            // 正文，不能把一次正常的正文恢复升级成人工处理。
            // （旧清单同样记不到 status：此处若拿 None 去比对，真实库上恒不相等。）
            if let Some(change) = status_change {
                if after.status.as_deref() != Some(change.after) {
                    return Err("目标会话记录的状态在保存期间发生变化，已回滚本次更新".to_string());
                }
            }
        }
        (Some(_), None) => {}
    }
    tx.commit()
        .map_err(|error| format!("会话数据提交失败：{error}"))?;
    Ok(())
}

/// 把「本次待写入正文的最新时间戳」夹到本次写入时间戳以内（含 0/负值的废弃候选）。
///
/// 返回 `None` 表示候选不参与本次比较——调用方据此保持目标行现值，与「本次不写这一列」
/// （`None` 入参）走同一条 `advance_activity_at` 分支。
///
/// **只夹候选，不夹目标侧现值**：`max(现值, 候选)` 的「只前进不回退」是既有语义，目标行
/// 若已经比本次写入时间还大（第三方写入 / 上一轮同步夹出来的未来值 / 用户机器时钟回拨），
/// 把现值也一起夹小就是**回退**——用户会看到「最近的对话没发生过」。夹候选只保证「本次
/// 不新增一个未来值」，已有的未来值留给客户端自己用真实活动覆盖，本工具既不制造它、也不
/// 单方面抹掉它。
///
/// 0 与负值不参与比较：毫秒时间戳为 0 是 1970，不是「刚活跃过」，写进去会让侧栏显示成
/// 1970 年；`None` 的语义（本次不写该列）不受影响。
fn clamp_incoming_activity(candidate: Option<i64>, new_updated_at: i64) -> Option<i64> {
    candidate
        .filter(|timestamp| *timestamp > 0)
        .map(|timestamp| timestamp.min(new_updated_at))
}

/// 读取目标行的 `last_activity_at`；NULL（客户端从未写过）与「行不存在」都返回 None。
///
/// 只服务 [`update_target_session_row`] 的「只前进不回退」与回读校验；调用方必须先用
/// `column_exists` 确认列存在，否则这里会把缺列报成读取失败。行不存在的情况交给
/// UPDATE 的 `affected != 1` 统一报错，这里不另造文案。
fn read_activity_at(conn: &Connection, cid: &str) -> Result<Option<i64>, String> {
    conn.query_row(
        "SELECT last_activity_at FROM sessions WHERE id = ?1",
        [cid],
        |row| row.get::<_, Option<i64>>(0),
    )
    .optional()
    .map_err(|error| format!("目标会话记录读取失败：{error}"))
    .map(Option::flatten)
}

/// 提交 A/B 新基线与目标成员 lastSyncedAt（定向更新，不触碰其它配对）。
///
/// 新基线用新的 ref，避免覆盖被其它成员对继承的历史基线（A/B 同步不代表 C 也同步）。
/// 组查找只按 id（跨档组的组级 variant 是创建档位，不作过滤）；成员身份由下面的
/// member_id 校验兜底。
pub(in crate::modules::session) fn commit_sync_baseline(
    paths: &SessionPaths,
    manifest: &SyncBackupManifest,
    normalized: &NormalizedContent,
) -> Result<(), String> {
    // 仅同步归档不产生新基线：缺引用即拒绝提交，不能用空引用或假引用蒙混。
    let Some(new_baseline_ref) = manifest.new_baseline_ref.as_deref() else {
        return Err("同步备份清单缺少新基线引用，未提交同步结果".to_string());
    };
    let source_member_id = manifest.source.member_id.as_str();
    let target_member_id = manifest.target.member_id.as_str();
    session_link::with_link_store_write(paths, |store| {
        let Some(group) = store
            .groups
            .iter_mut()
            .find(|group| group.id == manifest.group_id)
        else {
            return Err("会话的关联关系已不存在，未提交同步结果".to_string());
        };
        if !group
            .members
            .iter()
            .any(|member| member.member_id == source_member_id)
        {
            return Err("当前账号的会话已不存在，未提交同步结果".to_string());
        }
        {
            let Some(target) = group
                .members
                .iter_mut()
                .find(|member| member.member_id == target_member_id)
            else {
                return Err("目标账号的会话已不存在，未提交同步结果".to_string());
            };
            target.last_synced_at = Some(manifest.last_synced_at);
        }
        session_link::save_baseline(paths, new_baseline_ref, normalized)?;
        session_link::set_pair_base(
            group,
            source_member_id,
            target_member_id,
            new_baseline_ref,
            NORMALIZATION_VERSION,
        );
        Ok(())
    })
}

/// 核验 A/B 配对基线已提交为本次的新引用（已越过该阶段时不重放，只核验）。
pub(in crate::modules::session) fn verify_sync_baseline_committed(
    paths: &SessionPaths,
    manifest: &SyncBackupManifest,
) -> Result<(), String> {
    // 仅同步归档没有新基线：这类操作不会走到本函数，缺引用即为清单异常。
    let Some(new_baseline_ref) = manifest.new_baseline_ref.as_deref() else {
        return Err("同步备份清单缺少新基线引用，已停止恢复".to_string());
    };
    match session_link::load_store(paths) {
        StoreState::Ready(store) => {
            let Some(group) = store
                .groups
                .iter()
                .find(|group| group.id == manifest.group_id)
            else {
                return Err("会话的关联关系缺失，已停止恢复".to_string());
            };
            let Some(pair) = session_link::find_pair_base(
                group,
                &manifest.source.member_id,
                &manifest.target.member_id,
            ) else {
                return Err("同步记录缺失，已停止恢复".to_string());
            };
            if Some(pair.baseline_ref.as_str()) != manifest.new_baseline_ref.as_deref() {
                return Err("同步记录与本次保存不一致，已停止恢复".to_string());
            }
            if session_link::load_baseline(paths, new_baseline_ref).is_none() {
                return Err("同步记录缺失或内容不一致，已停止恢复".to_string());
            }
            Ok(())
        }
        StoreState::Missing => Err("同步记录主文件缺失，已停止恢复".to_string()),
        StoreState::Unavailable(reason) => Err(reason),
    }
}

/// 用备份里的覆盖前正文回滚目标正文（只在当前内容确为本次写入时调用）。
pub(in crate::modules::session) fn restore_sync_backup_body(
    paths: &SessionPaths,
    dir: &Path,
    manifest: &SyncBackupManifest,
) -> Result<(), String> {
    let target_body_path = validated_target_body_path(paths, manifest)?;
    // Q1 append：不复制完整目标备份，回滚 = 截断到覆盖前长度 + 前缀摘要核验。
    if let Some(original_len) = manifest.original_len {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(&target_body_path)
            .map_err(|error| format!("目标内容回滚失败：{error}"))?;
        file.set_len(original_len)
            .map_err(|error| format!("目标内容回滚失败：{error}"))?;
        file.sync_all()
            .map_err(|error| format!("目标内容回滚失败：{error}"))?;
        let Some(original_raw) = manifest.original_raw_digest.as_deref() else {
            return Err("备份清单缺少覆盖前摘要，已停止回滚".to_string());
        };
        let prefix = session_link::hash_file_prefix(&target_body_path, original_len)?;
        if prefix != original_raw {
            return Err("回滚后前缀摘要不一致，未按回滚成功处理".to_string());
        }
        return Ok(());
    }
    let Some(relative) = manifest.target.body_file.as_deref() else {
        return Err("备份清单缺少目标内容备份位置".to_string());
    };
    let source = dir.join(relative);
    let current = session_link::hash_file_stream(&source)
        .map_err(|error| format!("备份内容读取失败：{error}"))?;
    if current != manifest.target.body_raw_digest {
        return Err("备份内容摘要不一致，已停止回滚".to_string());
    }
    durable_copy_from_backup(&source, &target_body_path)
}

/// 清单里的状态写入要求（新状态 + 覆盖前状态）；缺覆盖前状态即不可核验。
pub(in crate::modules::session) fn status_change_of(
    manifest: &SyncBackupManifest,
) -> Result<Option<StatusChange<'_>>, String> {
    let Some(after) = manifest.db.new_status.as_deref() else {
        return Ok(None);
    };
    let Some(before) = manifest
        .db
        .target_row
        .as_ref()
        .and_then(|row| row.status.clone())
    else {
        return Err("备份清单缺少目标会话的覆盖前状态，已停止保存".to_string());
    };
    Ok(Some(StatusChange { before, after }))
}

/// 正文模式下本次实际执行的状态写入。
///
/// 正文模式的归档是副作用：目标已不在可归档的状态（例如被打开后变成 active）时，
/// 不能为了归档把正文恢复卡成人工处理——跳过状态写入，正文照常补完。
/// 仅同步归档里状态就是全部动作，必须保留要求，由事务内条件 UPDATE 兜底。
pub(in crate::modules::session) fn planned_status_change<'a>(
    paths: &SessionPaths,
    operation: &Operation,
    manifest: &'a SyncBackupManifest,
) -> Result<Option<StatusChange<'a>>, String> {
    let Some(change) = status_change_of(manifest)? else {
        return Ok(None);
    };
    if manifest.mode == SyncMode::StatusOnly {
        return Ok(Some(change));
    }
    let current =
        session_row_snapshot(paths, &operation.target.session_id)?.and_then(|row| row.status);
    let still_archivable = current.as_deref() == Some(change.after)
        || current.as_deref() == Some(change.before.as_str());
    Ok(still_archivable.then_some(change))
}

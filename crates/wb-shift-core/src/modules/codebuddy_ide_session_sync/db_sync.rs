//! 新版会话库：增量同步（快进追加 / 覆盖替换）与写后自检。

use super::db_common::*;
use super::db_preview::content_of_masked;
use crate::modules::codebuddy_ide_session;
use crate::modules::config::now_ms;
use crate::modules::rewrite::{rewrite_ids_in_line, rewrite_ids_in_text};
use crate::modules::session::{SessionPaths, SyncSelection, REASON_PREVIEW_STALE};
use crate::modules::session_link::{
    self, ContentState, LinkMember, StoreState, SyncMode, SyncVerdict,
};
use serde_json::{json, Value};

pub(crate) fn sync_selected_db(
    paths: &SessionPaths,
    source_uid: &str,
    target_acc: &Value,
    selections: &[SyncSelection],
) -> Result<Value, String> {
    let target_uid = target_uid_of(target_acc)?;
    if source_uid == target_uid {
        return Err("当前账号与目标账号相同，无需同步会话".to_string());
    }
    let store = match session_link::load_store(paths) {
        StoreState::Ready(store) => store,
        StoreState::Missing => return Err("同步记录不存在或不可用，无法同步会话".to_string()),
        StoreState::Unavailable(reason) => return Err(reason),
    };
    let mut synced = Vec::new();
    let mut skipped = Vec::new();
    let mut errors = Vec::new();
    for selection in selections {
        match plan_one(paths, &store, source_uid, &target_uid, selection) {
            Ok(plan) => match execute(paths, &plan, source_uid) {
                Ok(item) => synced.push(item),
                Err(error) => errors.push(json!({ "groupId": selection.group_id, "error": error })),
            },
            Err(SyncFailure::Skipped { message, verdict }) => skipped.push(json!({
                "groupId": selection.group_id,
                "status": "skipped",
                "reasonCode": REASON_PREVIEW_STALE,
                "message": message,
                "verdict": verdict.map(SyncVerdict::as_str),
            })),
            Err(SyncFailure::Rejected { message }) => {
                errors.push(json!({ "groupId": selection.group_id, "error": message }))
            }
        }
    }
    Ok(json!({ "synced": synced, "skipped": skipped, "errors": errors }))
}

/// 校验失败的两种处置：跳过（版本变了）或拒绝（入参非法）。
enum SyncFailure {
    Skipped {
        message: String,
        verdict: Option<SyncVerdict>,
    },
    Rejected {
        message: String,
    },
}

/// 一条已核对的写入计划（执行阶段不再回读来源，避免校验与写入之间的 TOCTOU）。
struct WritePlan {
    group_id: String,
    mode: SyncMode,
    verdict: SyncVerdict,
    /// 来源侧成员（写归属边界时取它的会话 id：段要从**来源会话**继承过来）。
    source_member: LinkMember,
    target_member: LinkMember,
    /// 待写入目标的新正文（覆盖模式用）。
    incoming_text: String,
    /// 需要追加到目标末尾的记录（快进模式用，已换成目标 id）。
    appended: Vec<String>,
    reason: String,
}

fn plan_one(
    paths: &SessionPaths,
    store: &session_link::LinkStore,
    source_uid: &str,
    target_uid: &str,
    selection: &SyncSelection,
) -> Result<WritePlan, SyncFailure> {
    let Some(token) = session_link::load_preview_token(paths, &selection.preview_token) else {
        return Err(SyncFailure::Rejected {
            message: "检查结果不存在或已失效，请重新检查后再操作".to_string(),
        });
    };
    let binding = &token.binding;
    if binding.group_id != selection.group_id {
        return Err(SyncFailure::Rejected {
            message: "检查结果与所选会话不匹配，已拒绝".to_string(),
        });
    }
    let skip = |message: String| SyncFailure::Skipped {
        message,
        verdict: Some(binding.verdict),
    };
    if binding.source.uid != source_uid || binding.target.uid != target_uid {
        return Err(skip("账号已变化，检查结果已失效".to_string()));
    }
    let Some(group) = store
        .groups
        .iter()
        .find(|group| group.id == selection.group_id)
    else {
        return Err(skip("会话的关联关系已不存在，检查结果已失效".to_string()));
    };
    let (Some(source_member), Some(target_member)) = (
        session_link::active_member_for(group, source_uid),
        session_link::active_member_for(group, target_uid),
    ) else {
        return Err(skip("对应的会话已失效，检查结果已失效".to_string()));
    };
    // 比较口径必须与预览一致（同组 id 全遮蔽，#46 / #49）：只用单侧口径时，副本
    // `$._meta.baggage` 里残留的源 id 会让这里的复核重新判成分歧，用户看到的是
    // 「预览说可同步、点下去被跳过」。`content_of` 本身保持单侧口径——`db_register`
    // 登记新关联用的就是它，改了会把两条本来不同的会话登记成「一致」。
    let mask = session_link::GroupMask::of(group);
    let source_content = content_of_masked(&source_member.session_id, &mask);
    let target_content = content_of_masked(&target_member.session_id, &mask);
    let baseline = session_link::load_pair_baseline(
        paths,
        group,
        &source_member.member_id,
        &target_member.member_id,
    );
    let decision = session_link::decide_sync(&source_content, &target_content, &baseline);
    // 与预览凭据逐项核对：任何一项变化都跳过（含显式覆盖）。
    let live = live_binding(
        group,
        source_member,
        target_member,
        &source_content,
        &target_content,
        &baseline,
        decision.verdict,
    );
    let stale = session_link::verify_preview(&token, &live);
    if !stale.is_empty() {
        return Err(skip(format!("检查结果已失效：{}", stale.join("；"))));
    }
    if !mode_allowed(decision.verdict, selection.mode) {
        return Err(SyncFailure::Rejected {
            message: "当前同步结果不支持所选模式，已拒绝".to_string(),
        });
    }
    let (source_snapshot, target_snapshot) = match (&source_content, &target_content) {
        (ContentState::Ready(source), ContentState::Ready(target)) => (source, target),
        _ => return Err(skip("双方内容无法确认，检查结果已失效".to_string())),
    };
    let (incoming_text, appended) = match selection.mode {
        SyncMode::FastForward => {
            // 快进：目标内容是来源的严格有序前缀，只追加基线之后的行。
            let appended = tail_after_prefix(
                source_snapshot,
                target_snapshot,
                source_member,
                target_member,
            );
            let Some(appended) = appended else {
                return Err(skip("目标内容与来源内容不匹配，检查结果已失效".to_string()));
            };
            (String::new(), appended)
        }
        SyncMode::Overwrite | SyncMode::UnifyOverwrite => {
            let text = overwrite_body_text(
                &source_snapshot.text,
                &source_member.session_id,
                &target_member.session_id,
            );
            (text, Vec::new())
        }
        // 新版会话库没有归档列：与插件侧同一句拒绝。
        SyncMode::StatusOnly => {
            return Err(SyncFailure::Rejected {
                message: "当前客户端不支持仅同步归档，已拒绝".to_string(),
            })
        }
    };
    Ok(WritePlan {
        group_id: selection.group_id.clone(),
        mode: selection.mode,
        verdict: decision.verdict,
        source_member: source_member.clone(),
        target_member: target_member.clone(),
        incoming_text,
        appended,
        reason: decision.reason,
    })
}

/// 覆盖同步要写入的正文：把来源正文里的会话 id 精确改写成目标 id。
///
/// 与真复制、快进追加同一条改写路径（[`rewrite_ids_in_text`]）：
/// **逐行精确等值替换**，不是整串 `.replace()`——否则用户消息里「包含该 id」的文本会被
/// 静默改写。
///
/// 抽成独立函数只为一件事：`plan_one` 要读真实的 `~/.codebuddy` 根（没有注入面），单测碰不到；
/// 而这段「来源正文 → 目标正文」的算法本身是纯的，抽出来就能直接喂输入。
pub(super) fn overwrite_body_text(source_text: &str, source_id: &str, target_id: &str) -> String {
    rewrite_ids_in_text(source_text, source_id, target_id).into_owned()
}

/// 快进要追加的记录：来源里「目标已有序前缀」之后的行，`sessionId` 换成目标 id。
///
/// 用逐行摘要而不是字节前缀比较：两侧 `sessionId` 不同，字节必然不同，而摘要已把会话 id
/// 归一成占位符（`normalize_jsonl` 的口径），因此同一条记录在两份正文里摘要相同。
///
/// 改写走 [`rewrite_ids_in_line`]：只换「值恰好等于来源 id」的字段，
/// 用户消息里包含该 id 的文本原样保留（与真复制 / 覆盖同步同一条路径）。
pub(super) fn tail_after_prefix(
    source: &session_link::ContentSnapshot,
    target: &session_link::ContentSnapshot,
    source_member: &LinkMember,
    target_member: &LinkMember,
) -> Option<Vec<String>> {
    let target_count = target.normalized.record_count;
    let source_lines = lines_of(&source.text);
    if source_lines.len() != source.normalized.record_count {
        return None;
    }
    if target_count > source_lines.len() {
        // 目标比来源还长：不是快进（判定层已经拦住，这里再兜一次）。
        return None;
    }
    let appended = source_lines
        .into_iter()
        .skip(target_count)
        .map(|line| rewrite_ids_in_line(line, &source_member.session_id, &target_member.session_id))
        .collect::<Vec<_>>();
    Some(appended)
}

/// 正文按行拆分（去掉末尾空行）；与 `normalize_jsonl` 的记录口径一致。
fn lines_of(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    lines
        .into_iter()
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect()
}

/// 执行写入：快进走追加，覆盖走整体替换；两者都在写后自检。
///
/// 覆盖是破坏性写入：`replace_body` 会先把**目标现有正文**备份到
/// `paths.backup_root()/codebuddy-ide-body/<唯一时间戳>/<目标 id>.jsonl`。备份失败即
/// 中止且目标一个字节不改——这条错误会原样进 `errors[]`，用户能看到备份为什么没做成。
///
/// 写入成功后补一条归属边界（R10-02b）：覆盖把来源的整份历史搬进目标正文、快进把来源
/// 基线之后的新增追加上去，两者都让目标正文里出现「来源账号产生的行」。没有这条边界，
/// 那些行会按目标文件 uid 记账，历史直接改判给目标账号。
fn execute(paths: &SessionPaths, plan: &WritePlan, source_uid: &str) -> Result<Value, String> {
    // 归属边界的时刻：取在**写盘之前**（这就是「操作开始时刻」）。用写入完成后的时间会让
    // 本次写入的每一行都落在边界之后，等于没写边界。
    let boundary_ms = crate::modules::config::now_ms();
    let target_id = &plan.target_member.session_id;
    let written = match plan.mode {
        SyncMode::FastForward => codebuddy_ide_session::append_body(target_id, &plan.appended)?,
        SyncMode::Overwrite | SyncMode::UnifyOverwrite => {
            codebuddy_ide_session::replace_body(paths, target_id, &plan.incoming_text)?
        }
        SyncMode::StatusOnly => return Err("当前客户端不支持仅同步归档，已拒绝".to_string()),
    };
    // 正文变了，客户端列表按行的 `last_message_at` 排序：不同步会把副本沉到列表底部。
    let updated_at = now_ms();
    let _ = codebuddy_ide_session::touch_conversation(target_id, updated_at);
    // 正文写成功、自检也过了，这时才写归属边界。写不进去只影响归属（退回「文件自身 uid」），
    // **不得**把一次成功的同步报成失败——`record_sync_quiet` 没有 `Result`。
    // 索引落在工具存储根下：由备份根（`<store>/backups`）反推，与其它三个写入点同一份实现。
    if let Some(store_root) =
        crate::modules::usage_origin::store_root_from_backup_root(&paths.backup_root())
    {
        crate::modules::usage_origin::record_sync_quiet(
            &store_root,
            crate::modules::usage_origin::NS_CODEBUDDY_LIB,
            target_id,
            crate::modules::usage_origin::NS_CODEBUDDY_LIB,
            &plan.source_member.session_id,
            boundary_ms,
            source_uid,
        );
    }
    Ok(json!({
        "groupId": plan.group_id,
        "status": "synced",
        "mode": plan.mode.as_str(),
        "verdict": plan.verdict.as_str(),
        "written": written,
        "reason": plan.reason,
    }))
}

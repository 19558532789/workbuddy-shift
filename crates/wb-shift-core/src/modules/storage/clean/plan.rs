//! 计划的数据结构与执行阶段：进回收站、整库备份、删行、失败收集。
//!
//! 单独成文件有两个原因：`mod.rs` 只保留「目标 → 计划」的分发，越过 500 行会被
//! `scripts/check-structure.mjs` 拦下；执行口径（**失败继续**、备份去重、先落盘清单再删行）
//! 集中在这里，改执行行为时不必在分发逻辑里翻找。

use super::super::sessions::Bundle;
use super::super::trash::{self, RowSnapshot, TrashEntry};
use super::super::{invalidate_scan_cache, roots::Usage};
use super::{backup_db, delete_rows, remove_group_members, CleanContext};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::path::PathBuf;

/// 计划里的一项（文件或目录）。
#[derive(Clone, Debug)]
pub(super) struct Work {
    pub(super) root_id: &'static str,
    pub(super) root: PathBuf,
    pub(super) path: PathBuf,
    pub(super) usage: Usage,
    pub(super) category: String,
    pub(super) session_id: Option<String>,
}

/// 要删的 DB 行：旧扫描包，或新「按路径指纹」目标。
#[derive(Clone, Debug)]
enum RowSource {
    Bundle(Bundle),
    Paths {
        id: String,
        variant: String,
        row: Option<Map<String, Value>>,
        deletable: bool,
    },
}

/// 要删的 DB 行。
#[derive(Clone, Debug)]
pub(super) struct RowWork {
    source: RowSource,
}

impl RowWork {
    pub(super) fn bundle(bundle: Bundle) -> Self {
        Self {
            source: RowSource::Bundle(bundle),
        }
    }

    pub(super) fn paths(
        id: &str,
        variant: &str,
        row: Option<Map<String, Value>>,
        deletable: bool,
    ) -> Self {
        Self {
            source: RowSource::Paths {
                id: id.to_string(),
                variant: variant.to_string(),
                row,
                deletable,
            },
        }
    }

    pub(super) fn id(&self) -> &str {
        match &self.source {
            RowSource::Bundle(bundle) => &bundle.id,
            RowSource::Paths { id, .. } => id,
        }
    }

    pub(super) fn variant(&self) -> &str {
        match &self.source {
            RowSource::Bundle(bundle) => &bundle.variant,
            RowSource::Paths { variant, .. } => variant,
        }
    }

    pub(super) fn snapshot(&self) -> Option<&Map<String, Value>> {
        match &self.source {
            RowSource::Bundle(bundle) => bundle.row.as_ref(),
            RowSource::Paths { row, .. } => row.as_ref(),
        }
    }

    /// 行是否允许删除（guard 一致 / 无 guard 且行存在）。
    fn deletable(&self) -> bool {
        match &self.source {
            RowSource::Bundle(_) => true,
            RowSource::Paths { deletable, .. } => *deletable,
        }
    }
}

#[derive(Default)]
pub(super) struct Plan {
    pub(super) works: Vec<Work>,
    pub(super) rows: Vec<RowWork>,
    /// 校验未过、未进入删除流程的项（路径指纹 / 行指纹不一致等）。
    pub(super) skipped: Vec<Value>,
    pub(super) warnings: Vec<String>,
    pub(super) labels: Vec<String>,
    /// 计划阶段的说明（「将删除 N 条…」）：一键清理冗余副本用它讲清保留规则。
    pub(super) note: Option<String>,
    /// 执行阶段的同一条说明（「已删除 N 条…」）：只改时态，数字与计划一致。
    pub(super) note_done: Option<String>,
}

impl Plan {
    pub(super) fn totals(&self) -> Usage {
        self.works.iter().fold(Usage::default(), |mut acc, work| {
            acc.add(work.usage);
            acc
        })
    }
}

/// 执行计划：逐项进回收站，再删行。
///
/// `break` 已彻底移除：单项失败只进 `failures`，其余项照做；`failures` 非空时**仍然删行**
/// （行有自己的 `deletable` 判定，与文件成败无关），最后一次性汇总。
pub(super) fn execute(ctx: &CleanContext, mut plan: Plan) -> Result<Value, String> {
    let stamp = trash::new_entry_id(&ctx.roots);
    // 只有确实要删的行才需要整库备份；全部被 guard 跳过时不产生备份。
    let has_deletable_row = plan.rows.iter().any(RowWork::deletable);
    let backup = if has_deletable_row {
        Some(backup_db(ctx, &stamp)?)
    } else {
        None
    };
    let reused_backup = backup
        .as_ref()
        .and_then(|outcome| outcome.reused_from.clone());

    let mut entry = TrashEntry {
        id: stamp.clone(),
        created_at: trash::now_ms(),
        items: Vec::new(),
        rows: plan
            .rows
            .iter()
            .filter_map(|row| {
                row.snapshot().map(|snapshot| RowSnapshot {
                    variant: row.variant().to_string(),
                    table: "sessions".to_string(),
                    db_path: ctx
                        .data_root
                        .join("workbuddy.db")
                        .to_string_lossy()
                        .to_string(),
                    row: snapshot.clone(),
                })
            })
            .collect(),
        db_backups: backup.iter().map(|outcome| outcome.path.clone()).collect(),
    };

    let mut failures: Vec<Value> = Vec::new();
    let mut moved_session_ids: Vec<String> = Vec::new();
    let mut moved_set: HashSet<String> = HashSet::new();
    // 计划阶段被判 skipped 的项，加上「计划后、执行前被外部删掉」的项：后者既没移动也
    // 没失败，如果静默丢掉，调用方会看到「dry-run 说有 5 项 / 实际只动了 4 项」却查不到
    // 原因（客户端在跑时日志轮转就会这样）。
    let mut skipped = plan.skipped;
    for work in &plan.works {
        if !work.path.exists() {
            skipped.push(json!({
                "path": work.path.to_string_lossy(),
                "reason": "missing",
            }));
            continue;
        }
        let outcome = trash::move_unit(
            &ctx.roots,
            &stamp,
            work.root_id,
            &work.root,
            &work.path,
            &work.category,
            work.session_id.as_deref(),
        );
        match outcome {
            Ok(item) => {
                if let Some(session_id) = &work.session_id {
                    if moved_set.insert(session_id.clone()) {
                        moved_session_ids.push(session_id.clone());
                    }
                }
                entry.items.push(item);
            }
            Err(error) => {
                // 收集失败继续：单项失败不挡其它项，行删除也在后面对照处理。
                failures.push(json!({
                    "path": work.path.to_string_lossy(),
                    "error": error,
                }));
            }
        }
    }

    // 文件已移动的项先落盘清单，保证中断也能恢复。
    trash::write_manifest(&ctx.roots, &entry)?;

    let mut deleted_rows = 0_usize;
    let mut deleted_ids: Vec<String> = Vec::new();
    // 一个事务删完整批（逐行自动提交会把一次清理变成 N 次 fsync）；结果仍按行对账。
    let deletable_ids: Vec<String> = plan
        .rows
        .iter()
        .filter(|row| row.deletable())
        .map(|row| row.id().to_string())
        .collect();
    if !deletable_ids.is_empty() {
        let outcomes = delete_rows(&ctx.data_root, &deletable_ids);
        for (id, outcome) in deletable_ids.iter().zip(outcomes) {
            match outcome {
                Ok(()) => {
                    deleted_rows += 1;
                    deleted_ids.push(id.clone());
                }
                Err(error) => failures.push(json!({ "sessionId": id, "error": error })),
            }
        }
    }
    if !deleted_ids.is_empty() {
        // 会话行已删、不可回滚：同步失败只能告警 + 记日志，不得让整次清理返回失败
        // （旧实现用 `let _ =` 丢弃错误，界面照样显示清理成功）。
        if let Err(error) = remove_group_members(ctx.store(), ctx.variant, &deleted_ids) {
            plan.warnings.push(format!("会话关联记录同步失败：{error}"));
            crate::modules::error_log::record("session_links", "清理后同步关联记录失败", &error);
        }
    }
    if !plan.rows.is_empty() {
        trash::write_manifest(&ctx.roots, &entry)?;
    }

    let moved = entry.items.iter().fold(Usage::default(), |mut acc, item| {
        acc.add(item.usage);
        acc
    });
    invalidate_scan_cache();

    Ok(json!({
        "dryRun": false,
        "trashId": stamp,
        "sessionIds": deleted_ids,
        "movedSessionIds": moved_session_ids,
        "skipped": skipped,
        "reusedBackup": reused_backup.map(Value::String).unwrap_or(Value::Null),
        "moved": entry.items.len(),
        "deletedRows": deleted_rows,
        "bytes": moved.bytes,
        "files": moved.files,
        "failures": failures,
        "warnings": plan.warnings,
        "labels": plan.labels,
        "note": plan.note_done.or(plan.note),
        "manifest": trash::entry_dir(&ctx.roots, &stamp)?.join(trash::MANIFEST_NAME).to_string_lossy(),
    }))
}

// ---------------------------------------------------------------------------
// 清理后的关联表同步：`db::remove_group_members` 的行为
// ---------------------------------------------------------------------------
// 为什么这套断言放在 plan.rs 而不是 db.rs：`scripts/check-structure.mjs` 要求手写源码 ≤500
// 行，`db.rs` 加上夹具就会越线（登记豁免要改 ARCHITECTURE.md）。被测函数仍由 `db` 提供。
#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::session::{LinkNamespace, SessionPaths};
    use crate::modules::session_link::{
        load_store, validate_store, StoreState, LINK_STORE_VERSION,
    };
    use crate::modules::variant::WbVariant;

    /// 夹具：独立临时目录，`Drop` 时整棵删除。
    struct Fx(PathBuf);

    impl Fx {
        fn new(tag: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("wb_clean_db_{}_{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("创建临时目录");
            Self(dir)
        }

        fn links(&self) -> PathBuf {
            self.0.join("session_links.json")
        }

        fn paths(&self) -> SessionPaths {
            SessionPaths {
                store_root: self.0.clone(),
                data_root: PathBuf::new(),
                auth_file: PathBuf::new(),
                link_namespace: LinkNamespace::WorkBuddy,
            }
        }

        fn put(&self, text: &str) {
            std::fs::write(self.links(), text).expect("写入主表");
        }

        fn read(&self) -> Value {
            serde_json::from_str(&std::fs::read_to_string(self.links()).expect("读主表"))
                .expect("主表 JSON")
        }

        /// 同目录下的 `.bak-*` 备份路径（写盘前备份的断言用）。
        fn backups(&self) -> Vec<PathBuf> {
            std::fs::read_dir(&self.0)
                .expect("读临时目录")
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.to_string_lossy().contains(".bak-"))
                .collect()
        }
    }

    impl Drop for Fx {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// 一份合法主表：`members` 为 `(memberId, sessionId)`，`pairs` 为成员对，组档位固定 `cn`。
    fn store_text(revision: u64, members: &[(&str, &str)], pairs: &[[&str; 2]]) -> String {
        let members: Vec<Value> = members
            .iter()
            .map(|(id, session)| {
                json!({
                    "memberId": id, "accountId": "acct", "uid": format!("uid-{id}"),
                    "sessionId": session, "variant": "cn", "state": "active", "linkedAt": 1,
                })
            })
            .collect();
        let pairs: Vec<Value> = pairs
            .iter()
            .map(|[a, b]| {
                json!({
                    "memberIds": [a, b], "baselineRef": format!("ref-{a}-{b}"),
                    "normalizationVersion": 1,
                })
            })
            .collect();
        let store = json!({
            "version": LINK_STORE_VERSION, "revision": revision,
            "groups": [{
                "id": "g-1", "variant": "cn", "createdAt": 1,
                "members": members, "pairBases": pairs,
            }],
        });
        serde_json::to_string_pretty(&store).expect("序列化主表")
    }

    /// 删掉组里一个成员：只摘引用它的配对，其余配对与成员一律不动。
    #[test]
    fn removing_member_drops_only_dangling_pairs() {
        let fx = Fx::new("drop-pair");
        let original = store_text(
            3,
            &[("m-1", "sess-1"), ("m-2", "sess-2"), ("m-3", "sess-3")],
            &[["m-1", "m-2"], ["m-2", "m-3"]],
        );
        fx.put(&original);
        remove_group_members(&fx.0, WbVariant::Cn, &["sess-1".to_string()]).expect("同步关联表");
        let store = fx.read();
        let group = &store["groups"][0];
        let ids: Vec<&str> = group["members"]
            .as_array()
            .expect("成员数组")
            .iter()
            .map(|member| member["memberId"].as_str().expect("memberId"))
            .collect();
        assert_eq!(ids, vec!["m-2", "m-3"], "只摘命中的成员");
        let pairs = group["pairBases"].as_array().expect("配对数组");
        assert_eq!(pairs.len(), 1, "引用已删成员的配对必须摘除，其余保留");
        assert_eq!(pairs[0]["memberIds"], json!(["m-2", "m-3"]));
        assert_eq!(store["revision"], 4, "改写后 revision +1");
        match load_store(&fx.paths()) {
            StoreState::Ready(store) => {
                validate_store(&store).expect("摘掉失效配对后整库必须通过校验")
            }
            other => panic!("期望 Ready，实际 {other:?}"),
        }
        let backups = fx.backups();
        assert_eq!(backups.len(), 1, "写盘前必须留下同目录 .bak 备份");
        assert_eq!(
            std::fs::read_to_string(&backups[0]).expect("读备份"),
            original,
            "备份必须是写盘前的内容"
        );
    }

    /// 主表不可用（坏 JSON）→ 返回 Err，主表逐字节保留、不产生备份。
    #[test]
    fn unavailable_store_errors_and_keeps_bytes() {
        let fx = Fx::new("unavailable");
        let broken = "{\"version\":1,\"revision\":0,\"groups\":[";
        fx.put(broken);
        let error = remove_group_members(&fx.0, WbVariant::Cn, &["sess-1".to_string()])
            .expect_err("主表不可用时必须报错，不得静默");
        assert!(
            error.contains("同步记录已损坏"),
            "必须透传不可用原因：{error}"
        );
        assert_eq!(
            std::fs::read_to_string(fx.links()).expect("读主表"),
            broken,
            "主表必须原样保留"
        );
        assert!(fx.backups().is_empty(), "不可用时不得产生备份");
    }

    /// 锁建不起来（`locks` 位置被占成普通文件）→ 返回 Err、不 panic、不改主表。
    #[test]
    fn lock_unavailable_errors_without_panic() {
        let fx = Fx::new("lock-file");
        let original = store_text(3, &[("m-1", "sess-1")], &[]);
        fx.put(&original);
        std::fs::write(fx.0.join("locks"), b"occupied").expect("占用 locks 位置");
        let error = remove_group_members(&fx.0, WbVariant::Cn, &["sess-1".to_string()])
            .expect_err("锁不可用时必须报错");
        assert!(
            error.contains("同步记录暂时不可用"),
            "必须报锁不可用：{error}"
        );
        assert_eq!(
            std::fs::read_to_string(fx.links()).expect("读主表"),
            original,
            "未取到锁时不得改主表"
        );
    }

    /// 没有成员命中：文件缺失时不创建，文件存在时内容与 mtime 都不变。
    #[test]
    fn no_matching_member_leaves_store_untouched() {
        let missing = Fx::new("no-match-missing");
        remove_group_members(&missing.0, WbVariant::Cn, &["sess-x".to_string()])
            .expect("首次使用无副作用");
        assert!(!missing.links().exists(), "首次使用不得凭空创建主表");

        let fx = Fx::new("no-match");
        let original = store_text(3, &[("m-1", "sess-1")], &[]);
        fx.put(&original);
        let mtime = std::fs::metadata(fx.links())
            .expect("读主表元信息")
            .modified()
            .expect("mtime");
        remove_group_members(&fx.0, WbVariant::Cn, &["sess-x".to_string()])
            .expect("无命中时无副作用");
        assert_eq!(
            std::fs::read_to_string(fx.links()).expect("读主表"),
            original,
            "内容不得改写"
        );
        assert_eq!(
            std::fs::metadata(fx.links())
                .expect("读主表元信息")
                .modified()
                .expect("mtime"),
            mtime,
            "mtime 不得变化（不得空转写盘）"
        );
    }

    /// 跨档组夹具：组级 `variant` 是目标档 `ai`，成员 `m-cn` 属 `cn`、`m-ai` 属 `ai`。
    fn cross_store_text() -> String {
        let members = [("m-cn", "sess-cn"), ("m-ai", "sess-ai")];
        let text = store_text(3, &members, &[["m-ai", "m-cn"]]);
        let mut store: Value = serde_json::from_str(&text).expect("主表 JSON");
        store["groups"][0]["variant"] = json!("ai");
        store["groups"][0]["members"][1]["variant"] = json!("ai");
        serde_json::to_string_pretty(&store).expect("序列化主表")
    }
    /// 跨档组成员按自身档位判定：清理 cn 档必须摘掉组内 cn 成员与失效配对。
    #[test]
    fn cross_variant_group_member_is_removed_by_its_own_variant() {
        let fx = Fx::new("cross-variant");
        fx.put(&cross_store_text());
        remove_group_members(&fx.0, WbVariant::Cn, &["sess-cn".to_string()]).expect("同步关联表");
        let store = fx.read();
        let members = store["groups"][0]["members"].as_array().expect("成员数组");
        assert_eq!(members.len(), 1, "cn 成员须摘除");
        assert_eq!(members[0]["memberId"], json!("m-ai"));
        assert_eq!(store["groups"][0]["pairBases"], json!([]), "配对须摘除");
    }
    /// 负向：命中 `session_id` 但属 ai 档的成员不得被 cn 档摘除（判据不是「命中就摘」）。
    #[test]
    fn cross_variant_group_keeps_member_of_other_variant() {
        let fx = Fx::new("cross-other");
        let before: Value = serde_json::from_str(&cross_store_text()).expect("主表 JSON");
        fx.put(&cross_store_text());
        remove_group_members(&fx.0, WbVariant::Cn, &["sess-ai".to_string()]).expect("无命中");
        assert_eq!(fx.read(), before, "互不相同的档位下整份主表须原样保留");
    }
}

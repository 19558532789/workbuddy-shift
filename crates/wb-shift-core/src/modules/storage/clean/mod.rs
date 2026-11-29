//! 清理：先把目标解析成「计划」，dry-run 只返回计划，执行时逐项进回收站。
//!
//! 三条铁律（AUDIT §3 T3）：
//! 1. 任何目标校验失败都在**写入之前**返回错误（失败零写入）；
//! 2. 会话类操作（含单文件勾选）要求客户端退出，运行中直接拒绝并给原因；
//! 3. 删 DB 行前整库备份 + 整行快照，结果提示「云端可能重新拉回」。
//!
//! 分工：本文件只做「目标 → 计划」的分发；`paths` 是唯一「按路径删」的入口（R7-06 的
//! 形状 + 指纹校验），`plan` 是计划数据结构与执行阶段，`db` 是数据库写入面，
//! `redundant` 是冗余副本的取舍规则。

use super::catalog::{self, Category};
use super::roots::{ensure_within, StorageRoots};
use super::sessions::{scan_sessions, Bundle};
use crate::modules::variant::WbVariant;
use serde_json::{json, Value};
mod db;
mod paths;
mod plan;
mod redundant;

pub(crate) use db::{backup_db, delete_rows, fetch_row, remove_group_members};
use paths::plan_session_paths;
use plan::{execute, Plan, RowWork, Work};

use std::path::{Path, PathBuf};

/// 一次清理的上下文：根、档位、数据根与客户端是否在运行。
///
/// `client_running` / `data_root` 显式传入而不是在 core 内部读取：宿主负责进程探测，
/// 单测与沙箱夹具因此不需要真实客户端，也不会误读真实数据根。
#[derive(Clone, Debug)]
pub struct CleanContext {
    pub roots: StorageRoots,
    pub variant: WbVariant,
    pub data_root: PathBuf,
    pub client_running: bool,
}

/// 沙箱验证开关：声明「客户端已退出」，用于 `WB_SHIFT_HOME` 沙箱里的端到端验证。
///
/// 只读环境变量，不写任何东西；**必须**同时设置 `WB_SHIFT_HOME` 才生效——此时所有
/// 数据根都在沙箱内，不可能碰到真实会话。真实用户环境不设这两个变量。
pub const SANDBOX_CLIENT_EXITED_ENV: &str = "WB_SHIFT_STORAGE_ASSUME_CLIENT_EXITED";

/// 客户端是否在运行（扫描 / 页面状态与清理判定共用同一口径）。
pub fn client_running(variant: WbVariant) -> bool {
    !sandbox_client_exited() && crate::modules::process::is_workbuddy_running(variant)
}

fn sandbox_client_exited() -> bool {
    std::env::var_os(crate::modules::config::HOME_ENV_VAR).is_some()
        && std::env::var(SANDBOX_CLIENT_EXITED_ENV).ok().as_deref() == Some("1")
}

impl CleanContext {
    /// 生产入口：数据根取档位，客户端运行状态由进程探测给出。
    pub fn for_variant(roots: StorageRoots, variant: WbVariant) -> Self {
        Self {
            roots,
            variant,
            data_root: variant.data_root(),
            client_running: client_running(variant),
        }
    }

    fn store(&self) -> &Path {
        &self.roots.store
    }
}

/// 主入口：`dry_run=true` 只算计划；`false` 执行（宿主默认传 true）。
pub fn clean(ctx: &CleanContext, dry_run: bool, targets: &Value) -> Result<Value, String> {
    let list = targets
        .as_array()
        .ok_or_else(|| "targets 必须是数组".to_string())?;
    if list.is_empty() {
        return Err("没有选择要清理的内容".to_string());
    }

    let mut plan = Plan::default();
    let mut categories: Option<Vec<Category>> = None;
    let mut bundles: Option<Vec<Bundle>> = None;

    for target in list {
        let kind = target
            .get("kind")
            .and_then(Value::as_str)
            .ok_or_else(|| "target 缺少 kind".to_string())?;
        match kind {
            "category" => {
                let id = target
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "category 缺少 id".to_string())?;
                let all = categories.get_or_insert_with(|| {
                    let links = super::sessions::read_session_links(&ctx.roots.store);
                    catalog::catalog(&ctx.roots, ctx.variant, &links).categories
                });
                let category = catalog::find(all, id).ok_or_else(|| format!("未知分类：{id}"))?;
                if !category.deletable {
                    return Err(category
                        .protected
                        .clone()
                        .unwrap_or_else(|| "该分类不允许直接删除".to_string()));
                }
                if category.group == "client" && ctx.client_running {
                    return Err("请先退出 WorkBuddy 客户端，再清理客户端缓存".to_string());
                }
                if category.units.is_empty() {
                    return Err(format!("{}：没有可清理的内容", category.label));
                }
                let root_id = root_id_of(&ctx.roots, &category.path)
                    .ok_or_else(|| "分类路径不在白名单根内".to_string())?;
                for unit in &category.units {
                    plan.works.push(Work {
                        root_id,
                        root: ctx.roots.by_id(root_id).unwrap_or_default(),
                        path: unit.path.clone(),
                        usage: unit.usage,
                        category: category.id.clone(),
                        session_id: None,
                    });
                }
                plan.labels.push(category.label.clone());
            }
            "session" => {
                // 旧分支完全保留：老前端只传 id / entries，这里仍走全量扫描（兼容口径）。
                let id = target
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "session 缺少 id".to_string())?;
                let all = bundles
                    .get_or_insert_with(|| scan_sessions(ctx.store(), &ctx.data_root, ctx.variant));
                let bundle = all
                    .iter()
                    .find(|bundle| bundle.id == id)
                    .ok_or_else(|| format!("会话不存在：{id}"))?;
                if ctx.client_running {
                    return Err("请先退出 WorkBuddy 客户端，再删除会话".to_string());
                }
                let delete_row = target
                    .get("deleteRow")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let requested: Vec<String> = target
                    .get("entries")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();

                let selected: Vec<&super::sessions::Entry> = if delete_row {
                    bundle.entries.iter().filter(|entry| entry.exists).collect()
                } else {
                    if requested.is_empty() {
                        return Err("请选择要删除的子项，或勾选「删除整条会话」".to_string());
                    }
                    let mut picked = Vec::new();
                    for kind in &requested {
                        let entry = bundle
                            .entries
                            .iter()
                            .find(|entry| entry.kind == kind)
                            .ok_or_else(|| format!("未知子项：{kind}"))?;
                        if entry.exists {
                            picked.push(entry);
                        }
                    }
                    picked
                };
                if selected.is_empty() && !delete_row {
                    return Err("所选子项在磁盘上都不存在，无需删除".to_string());
                }
                let root_id = variant_root_id(ctx.variant);
                for entry in selected {
                    plan.works.push(Work {
                        root_id,
                        root: ctx.data_root.clone(),
                        path: entry.path.clone(),
                        usage: entry.usage,
                        category: format!("session.{}", entry.kind),
                        session_id: Some(bundle.id.clone()),
                    });
                }
                if delete_row {
                    plan.rows.push(RowWork::bundle(bundle.clone()));
                    plan.warnings.push(format!(
                        "「{}」已从本机删除；云端同步可能重新拉回该会话",
                        bundle.title
                    ));
                }
                plan.labels.push(format!(
                    "会话「{}」{}",
                    bundle.title,
                    if delete_row {
                        "（含数据库行）"
                    } else {
                        ""
                    }
                ));
            }
            "sessionPaths" => plan_session_paths(ctx, target, &mut plan)?,
            "redundant" => {
                let group_id = target
                    .get("groupId")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "redundant 缺少 groupId".to_string())?;
                let keep = target.get("keepSessionId").and_then(Value::as_str);
                let all = bundles
                    .get_or_insert_with(|| scan_sessions(ctx.store(), &ctx.data_root, ctx.variant));
                if ctx.client_running {
                    return Err("请先退出 WorkBuddy 客户端，再清理冗余副本".to_string());
                }
                // 按 (组, 账号) 分桶：跨账号的合法副本不在同一桶里，因此不会被删；
                // `keepSessionId` 为空时保留最新一条，绝不整桶删光（见 `redundant` 模块）。
                redundant::plan_group(&mut plan, ctx, all, group_id, keep)?;
            }
            "redundantAll" => {
                let all = bundles
                    .get_or_insert_with(|| scan_sessions(ctx.store(), &ctx.data_root, ctx.variant));
                if ctx.client_running {
                    return Err("请先退出 WorkBuddy 客户端，再清理冗余副本".to_string());
                }
                // 批量：扫出所有「同组同账号多份」的桶，每组每账号保留最新一条。
                redundant::plan_all(&mut plan, ctx, all)?;
            }
            other => return Err(format!("未知的 target 类型：{other}")),
        }
    }

    // 写前最后一道校验：每个路径都必须在白名单根内。
    for work in &plan.works {
        ensure_within(&work.root, &work.path)?;
    }

    if dry_run {
        return Ok(json!({
            "dryRun": true,
            "items": plan.works.iter().map(|work| json!({
                "path": work.path.to_string_lossy(),
                "category": work.category,
                "sessionId": work.session_id,
                "bytes": work.usage.bytes,
                "files": work.usage.files,
                "exists": work.path.exists(),
            })).collect::<Vec<_>>(),
            "rows": plan.rows.iter().map(|row| json!({
                "sessionId": row.id(),
                "title": row.snapshot().and_then(|s| s.get("title")).and_then(Value::as_str).unwrap_or_default(),
                "variant": row.variant(),
                "rowStatus": row.snapshot().map(|_| "present").unwrap_or_default(),
            })).collect::<Vec<_>>(),
            "labels": plan.labels,
            "bytes": plan.totals().bytes,
            "files": plan.totals().files,
            "warnings": plan.warnings,
            "note": plan.note,
            "sessionIds": json!([]),
            "movedSessionIds": json!([]),
            "skipped": plan.skipped,
            "reusedBackup": Value::Null,
        }));
    }

    execute(ctx, plan)
}

pub(super) fn variant_root_id(variant: WbVariant) -> &'static str {
    if variant.as_str() == "ai" {
        "ai"
    } else {
        "cn"
    }
}

pub(super) fn root_for_variant(ctx: &CleanContext, variant: WbVariant) -> (&'static str, PathBuf) {
    match variant {
        WbVariant::Ai => ("ai", ctx.roots.client_ai.clone()),
        _ => ("cn", ctx.roots.client_cn.clone()),
    }
}

fn root_id_of(roots: &StorageRoots, path: &Path) -> Option<&'static str> {
    for (id, root) in [
        ("store", &roots.store),
        ("cn", &roots.client_cn),
        ("ai", &roots.client_ai),
    ] {
        if path.starts_with(root) {
            return Some(id);
        }
    }
    None
}

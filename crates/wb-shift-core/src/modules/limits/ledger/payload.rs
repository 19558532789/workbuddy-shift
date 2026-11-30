//! 账号归因与 payload 组装：会话→账号、UID→账号、活跃账号与 Resolved 产出。

use super::*;

// ---------------------------------------------------------------------------
// 汇总
// ---------------------------------------------------------------------------

/// sessionId → 账号 id。
///
/// 归因失败（`sessions` 表缺失、会话不在库、uid 未收录）时返回空映射，调用方据此丢弃
/// 该事件——宁可少显示，不可显示错账号。hook 通路（`rate_limit_events.rs`）的
/// WorkBuddy 兜底归因复用本函数。
pub(crate) fn account_by_session(
    variant: WbVariant,
    session_ids: &BTreeSet<String>,
) -> HashMap<String, String> {
    let mut mapping = HashMap::new();
    if session_ids.is_empty() {
        return mapping;
    }
    let uid_to_account: HashMap<String, String> = account::load_accounts()
        .iter()
        .filter(|acc| account::variant_of(acc) == variant)
        .filter_map(|acc| Some((account::get_str(acc, "uid")?, account::get_str(acc, "id")?)))
        .collect();
    if uid_to_account.is_empty() {
        return mapping;
    }
    let db = workbuddy_db_path(variant);
    if !db.is_file() {
        return mapping;
    }
    let Some(conn) = open_db(&db, true) else {
        return mapping;
    };
    if !table_exists(&conn, "sessions") {
        return mapping;
    }
    // 批量查询：逐条查库在事件多时会成为主要开销。
    let placeholders = vec!["?"; session_ids.len()].join(",");
    let sql = format!("SELECT id, user_id FROM sessions WHERE id IN ({placeholders})");
    let Ok(mut statement) = conn.prepare(&sql) else {
        return mapping;
    };
    let Ok(rows) = statement.query_map(rusqlite::params_from_iter(session_ids.iter()), |row| {
        Ok((
            row.get::<_, Option<String>>(0)?,
            row.get::<_, Option<String>>(1)?,
        ))
    }) else {
        return mapping;
    };
    for (session_id, user_id) in rows.flatten() {
        let (Some(session_id), Some(user_id)) = (session_id, user_id) else {
            continue;
        };
        if let Some(account_id) = uid_to_account.get(&user_id) {
            mapping.insert(session_id, account_id.clone());
        }
    }
    mapping
}

/// 账号归因：归因不到账号的事件直接丢弃（不错归给任何账号）。
pub(crate) fn resolve(variant: WbVariant, events: &[Event], source: &str) -> Vec<Resolved> {
    let session_ids: BTreeSet<String> = events
        .iter()
        .filter_map(|event| event.session_id.clone())
        .collect();
    let mapping = account_by_session(variant, &session_ids);
    events
        .iter()
        .filter_map(|event| {
            let account_id = event
                .session_id
                .as_deref()
                .and_then(|session| mapping.get(session))?;
            Some(Resolved {
                account_id: account_id.clone(),
                model: event.model.clone(),
                reset_at: event.reset_at,
                first_seen_at: event.first_seen_at,
                hit_count: event.hit_count,
                source: source.to_string(),
            })
        })
        .collect()
}

/// 状态文件里 `updatedAt`（本工具写入状态的时刻，毫秒）的**唯一**解析点。
///
/// 三个状态文件（CLI 轮换 / IDE / 插件宿主）都由本工具自己写、格式一致。日志扫描侧
/// （[`ActiveAccount::load`]）与 hook 实时侧（`rate_limit_events::parse`）必须用这同一份，
/// 否则同一份 `state.json` 会被两侧判成不同结论（2026-11 实证：hook 侧当时只看文件 mtime，
/// 缺 `updatedAt` 的文件它照样归因，扫描侧却丢弃）。
///
/// 缺字段 / 类型不是整数 → `None`：调用方一律按「无从证实该事件时刻生效的是谁」处理。
pub(crate) fn state_updated_at(state: &Value) -> Option<i64> {
    state.get("updatedAt").and_then(Value::as_i64)
}

/// 来源状态文件里的「当前生效账号」。
///
/// `activeAccountId` 是**账号库的 `id`，不是 uid**（三个状态文件均如此）。
pub(crate) struct ActiveAccount {
    pub(crate) account_id: Option<String>,
    pub(crate) updated_at: Option<i64>,
    /// 这份状态是从哪个文件读出来的（会话归属兜底的启用判定要用它）。
    ///
    /// `None` = 调用方**没有提供状态文件信息**（只出现在单测里）。方向是保守的：
    /// 没有信息就不启用兜底，绝不让单测因为兜底去读真实 `~/.codebuddy/codebuddy.db`。
    /// 生产永远经 [`Self::load`] 得到 `Some`。
    pub(crate) state_file: Option<PathBuf>,
}

impl ActiveAccount {
    /// 读该来源的状态文件；文件缺失/损坏时回落不可用（返回空，不是错误）。
    pub(crate) fn load(path: &Path) -> Self {
        let state = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .unwrap_or_else(|| json!({}));
        Self {
            account_id: state
                .get("activeAccountId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_string),
            updated_at: state_updated_at(&state),
            state_file: Some(path.to_path_buf()),
        }
    }

    /// 会话归属兜底是否启用（口径见
    /// [`crate::modules::limits::session_owner::fallback_enabled`]）。
    ///
    /// 没有状态文件信息时一律返回 `false`（见 [`Self::state_file`] 的说明）。
    pub(crate) fn session_fallback_enabled(&self) -> bool {
        self.state_file
            .as_deref()
            .is_some_and(crate::modules::limits::session_owner::fallback_enabled)
    }

    /// 该状态文件能否作为这一事件的归因依据。
    ///
    /// 必须 `updatedAt ≤ 事件时刻`：IDE 的 `detect_current_account()` 匹配成功时也会回写状态
    /// 文件（`codebuddy_ide.rs` / `codebuddy_cn_ide.rs`），使 `updatedAt` 晚于事件却并非账号
    /// 切换。缺 `updatedAt` 时无从证实「当时生效的是谁」，同样不用。
    pub(crate) fn account_for(&self, first_seen_at: i64) -> Option<&str> {
        let account_id = self.account_id.as_deref()?;
        (self.updated_at? <= first_seen_at).then_some(account_id)
    }
}

/// 账号库 `uid → 账号 id` 映射（CLI 与两个 IDE 的日志内鉴权 uid 归因用）。
///
/// 不按档位过滤：CLI 跨两档位共用同一套账号库，IDE 侧写入的账号也未必与日志来源档位一致；
/// uid 在账号库内唯一（导入即按 uid 去重），过滤只会漏、不会错。
pub(crate) fn account_id_by_uid() -> HashMap<String, String> {
    account::load_accounts()
        .iter()
        .filter_map(|acc| Some((account::get_str(acc, "uid")?, account::get_str(acc, "id")?)))
        .collect()
}

/// 新来源（CLI / 两个 IDE / 插件宿主）的账号归因。
///
/// ① 事件 uid → 账号库 `uid → id`（日志内鉴权行，时态正确）；② 回落该来源状态文件的
/// `activeAccountId`（带 `updatedAt ≤ 事件时刻` 门控）；③ 前两条都取不到、且该来源
/// **状态文件不存在**时，用客户端自己记的会话归属兜底（[`session_owner_account`]）；
/// ④ 其余情况（含「状态文件存在却没覆盖该事件时刻」）→ 丢弃该事件，不错归给任何账号。
///
/// 第 ③ 条不可省：CLI 的鉴权行只写在 `AuthDoInitProbe` 命中的日志里，而轮换状态文件
/// （`~/.codebuddy-rotate/state.json`）只在**用户用本工具切过 CLI 账号**后才存在。日常
/// 「一直用同一个账号」的机器上两条链同时为空，429 会被整条丢掉 —— 账号卡片不出限额标记，
/// 用户只看到模型报限额（2026-11-28 本机实证）。
///
/// 第 ③ 条只在「没有更权威来源」时启用：会话归属读的是 `conversations.user_id` 的**当前值**，
/// 归属迁移会改这一列，极端时序下会把 429 记到别的账号头上。**宁可少标一次限额，
/// 也不要把 429 记到别的账号上**——口径统一在
/// [`crate::modules::limits::session_owner::fallback_enabled`]。
pub(crate) fn resolve_by_uid(
    events: &[Event],
    uid_to_account: &HashMap<String, String>,
    fallback: &ActiveAccount,
    source: &str,
) -> Vec<Resolved> {
    resolve_by_uid_with(events, uid_to_account, fallback, source, |session_ids| {
        crate::modules::codebuddy_ide_session::conversation_account_uids(session_ids)
    })
}

/// [`resolve_by_uid`] 的可注入版本：会话库查询由调用方提供（单测传临时库桩，
/// 绝不读真实 `~/.codebuddy/codebuddy.db`）。
pub(crate) fn resolve_by_uid_with(
    events: &[Event],
    uid_to_account: &HashMap<String, String>,
    fallback: &ActiveAccount,
    source: &str,
    session_uids: impl FnOnce(&[String]) -> HashMap<String, String>,
) -> Vec<Resolved> {
    // 只对「前两条链都取不到」的事件查会话库：一次批量查询，不逐条开库。
    let unresolved: Vec<String> = events
        .iter()
        .filter(|event| {
            event
                .uid
                .as_deref()
                .and_then(|uid| uid_to_account.get(uid))
                .is_none()
                && fallback.account_for(event.first_seen_at).is_none()
        })
        .filter_map(|event| event.session_id.clone())
        .collect();
    let owners = if fallback.session_fallback_enabled() {
        session_owner_account(
            fallback.state_file.as_deref(),
            &unresolved,
            uid_to_account,
            session_uids,
        )
    } else {
        // 有更权威来源（状态文件存在）却没覆盖该事件时刻 → 不兜底、不猜。
        HashMap::new()
    };
    events
        .iter()
        .filter_map(|event| {
            let account_id = event
                .uid
                .as_deref()
                .and_then(|uid| uid_to_account.get(uid))
                .map(String::as_str)
                .or_else(|| fallback.account_for(event.first_seen_at))
                .or_else(|| {
                    event
                        .session_id
                        .as_deref()
                        .and_then(|id| owners.get(id))
                        .map(String::as_str)
                })?;
            Some(Resolved {
                account_id: account_id.to_string(),
                model: event.model.clone(),
                reset_at: event.reset_at,
                first_seen_at: event.first_seen_at,
                hit_count: event.hit_count,
                source: source.to_string(),
            })
        })
        .collect()
}

/// 会话 id → 账号库 id（会话库归属 + `uid → id` 映射）。
///
/// 归属由 CLI / IDE 自己写在 `~/.codebuddy/codebuddy.db` 的 `conversations.user_id`，与
/// 「谁在持 key」是同一事实；这里只做**一次**批量读（门控见
/// [`crate::modules::limits::session_owner::fallback_session_uids`]：状态文件存在时一次都不读）。
fn session_owner_account(
    state_file: Option<&Path>,
    session_ids: &[String],
    uid_to_account: &HashMap<String, String>,
    session_uids: impl FnOnce(&[String]) -> HashMap<String, String>,
) -> HashMap<String, String> {
    let Some(state_file) = state_file else {
        return HashMap::new();
    };
    let owners = crate::modules::limits::session_owner::fallback_session_uids(
        state_file,
        session_ids,
        session_uids,
    );
    owners
        .into_iter()
        .filter_map(|(session, uid)| Some((session, uid_to_account.get(&uid)?.clone())))
        .collect()
}

//! 会话查询与数据库辅助：会话列表、正文定位、账号身份读取与 SQLite 打开 / 表列探测。
//!
//! 本模块只读客户端数据（`workbuddy.db` 与 `projects/` 正文），不做任何写入；
//! 写侧在 `copy` / `exec`。身份判定以 uid 为准（accountId 仅作展示）。

use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::modules::account;
use crate::modules::auth_file;
use crate::modules::locks;
use crate::modules::variant::WbVariant;

use super::paths::SessionPaths;

/// 打开数据库并设置 busy_timeout（对照 Python `sqlite3.connect(timeout=5)`）。
pub(crate) fn open_db(path: &Path, read_only: bool) -> Option<Connection> {
    let conn = if read_only {
        Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?
    } else {
        Connection::open(path).ok()?
    };
    let _ = conn.busy_timeout(Duration::from_secs(5));
    Some(conn)
}

// ---------------------------------------------------------------------------
// 只读连接复用（A9）
// ---------------------------------------------------------------------------

/// 连接复用开关：`WB_SHIFT_DB_CONN_REUSE=0` 回到「每次查询重开连接」（0.9.0 行为）。
fn db_conn_reuse_enabled() -> bool {
    !matches!(
        std::env::var("WB_SHIFT_DB_CONN_REUSE").as_deref(),
        Ok("0") | Ok("false") | Ok("FALSE")
    )
}

/// 连接空闲多久后主动关闭：读连接会阻止客户端在「最后一个连接关闭」时删 WAL，
/// 长时间挂着会把 `workbuddy.db-wal` 留在盘上（A16 的提示场景）。30 秒没有查询就释放，
/// 下一次查询重开一条（成本毫秒级），既不长期钉住 WAL，也能吃到连续查询的页缓存。
const READ_CONN_IDLE: Duration = Duration::from_secs(30);

/// 只读连接缓存：数据库文件 → 单条连接（每库一条，互不竞争）。
///
/// 为什么用全局静态：`list_sessions_for_user_at` 等入口是纯函数签名，没有可传的会话上下文；
/// 连接本身不持有业务数据，只缓存 SQLite 页缓存，属于「可重建缓存」，锁中毒按
/// [`locks::recover`] 取回（见 AGENTS.md 第 4 节）。
/// 一个库的连接槽；`None` = 空闲超时被释放，下次查询重开。
type ReadConnSlot = Arc<Mutex<Option<CachedReadConn>>>;
/// 只读连接缓存：数据库文件 → 单条连接。
type ReadConnCache = Mutex<HashMap<PathBuf, ReadConnSlot>>;

fn read_conn_cache() -> &'static ReadConnCache {
    static CACHE: OnceLock<ReadConnCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

struct CachedReadConn {
    conn: Connection,
    stamp: DbStamp,
    last_used: Instant,
}

/// 数据库身份：主库与 `-wal` 的 (len, mtime_ns)。任一变化都重建连接。
///
/// WAL 必须进指纹：客户端切号 / 写入时会先改 WAL，主库 mtime 可能还没动；只认主库会
/// 让复用连接读到旧快照（SQLite 连接自己的快照在每次查询开始时刷新，但页缓存与 schema
/// 仍可能滞后）。宁可多重开一次，也不读到旧数据。
#[derive(Debug, Clone, PartialEq, Eq)]
struct DbStamp {
    main: Option<(u64, i128)>,
    wal: Option<(u64, i128)>,
}

fn file_stamp(path: &Path) -> Option<(u64, i128)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime_ns = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos() as i128;
    Some((meta.len(), mtime_ns))
}

fn db_stamp(path: &Path) -> DbStamp {
    DbStamp {
        main: file_stamp(path),
        wal: file_stamp(&wal_path(path)),
    }
}

fn wal_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push("-wal");
    PathBuf::from(name)
}

impl CachedReadConn {
    fn open(path: &Path, stamp: DbStamp) -> Option<Self> {
        #[cfg(test)]
        note_db_open();
        let conn = open_db(path, true)?;
        let _ = conn.execute_batch(
            "PRAGMA query_only=ON; PRAGMA cache_size=-65536; PRAGMA temp_store=MEMORY;",
        );
        Some(Self {
            conn,
            stamp,
            last_used: Instant::now(),
        })
    }
}

/// 借一条只读连接执行查询；`None` = 库打不开（与 [`open_db`] 同语义）。
///
/// 复用开启时按 `variant + 库路径 + 主库/-wal 指纹` 命中同一条连接；关闭时每次重开，
/// 行为与 0.9.0 逐字一致。
pub(crate) fn with_read_db<T>(path: &Path, f: impl FnOnce(&Connection) -> T) -> Option<T> {
    with_read_db_mode(path, db_conn_reuse_enabled(), f)
}

/// 释放某个库的复用只读连接。
///
/// Windows 上 SQLite 打开的库文件会持有句柄，**重命名 / 删除库文件前必须先释放**，
/// 否则会得到「另一个程序正在使用此文件」。测试里替换库文件、以及任何需要挪动库文件的
/// 维护路径都要先调用它。
#[cfg(test)]
pub(crate) fn close_read_conn(path: &Path) {
    let mut cache = locks::recover(read_conn_cache());
    cache.remove(path);
}

fn with_read_db_mode<T>(path: &Path, reuse: bool, f: impl FnOnce(&Connection) -> T) -> Option<T> {
    if !reuse {
        #[cfg(test)]
        note_db_open();
        let conn = open_db(path, true)?;
        return Some(f(&conn));
    }
    let cell = {
        let mut cache = locks::recover(read_conn_cache());
        // 顺手释放已过空闲期的连接：连接不释放会一直占着库文件句柄（Windows 上会挡住
        // 重命名/删除），测试每个用例一个临时库时尤其明显。
        cache.retain(|_, cell| {
            let guard = locks::recover(cell.as_ref());
            guard
                .as_ref()
                .is_some_and(|cached| cached.last_used.elapsed() < READ_CONN_IDLE)
        });
        Arc::clone(
            cache
                .entry(path.to_path_buf())
                .or_insert_with(|| Arc::new(Mutex::new(None))),
        )
    };
    let mut entry = locks::recover(&cell);
    let stamp = db_stamp(path);
    let stale = entry
        .as_ref()
        .is_none_or(|cached| cached.stamp != stamp || cached.last_used.elapsed() >= READ_CONN_IDLE);
    if stale {
        *entry = Some(CachedReadConn::open(path, stamp)?);
    }
    let cached = entry.as_mut()?;
    cached.last_used = Instant::now();
    Some(f(&cached.conn))
}

pub(crate) fn table_exists(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [name],
        |r| r.get::<_, i64>(0),
    )
    .unwrap_or(0)
        == 1
}

pub(super) fn column_exists(conn: &Connection, table: &str, column: &str) -> bool {
    let Ok(mut stmt) = conn.prepare(&format!("PRAGMA table_info({table})")) else {
        return false;
    };
    let Ok(iter) = stmt.query_map([], |row| row.get::<_, String>(1)) else {
        return false;
    };
    let names: Vec<String> = iter.flatten().collect();
    names.iter().any(|name| name == column)
}

/// 当前认证账号的 uid（该档位认证文件的 account.uid）。
pub fn current_user_uid(variant: WbVariant) -> Option<String> {
    current_user_uid_at(&variant.auth_file_path())
}

/// 从指定登录态文件读取 uid（单测注入临时文件用）。
pub fn current_user_uid_at(auth_file: &Path) -> Option<String> {
    let auth = auth_file::read_auth_file_at(auth_file)?;
    auth.get("account")
        .and_then(|a| a.get("uid"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

/// 列出某账号未删除的会话（workbuddy.db sessions 表，db 为准）。
///
/// `title` 为 WorkBuddy 侧栏同款展示名；`isPlayground` 对应侧栏「任务」，
/// 其余按空间（`spaces.name`，缺失时前端回退 `cwd` 最后一段）归入「空间」。
pub fn list_sessions_for_user(variant: WbVariant, uid: &str) -> Value {
    let paths = SessionPaths::for_variant(variant);
    list_sessions_cached(variant, &paths, uid)
}

// ---------------------------------------------------------------------------
// 会话列表短缓存（A5 / D4）
// ---------------------------------------------------------------------------

/// 列表缓存有效期：5 秒（任务卡给定）。切换/复制/同步之后另有主动失效。
const LIST_CACHE_TTL: Duration = Duration::from_secs(5);

struct ListCacheEntry {
    stamp: DbStamp,
    at: Instant,
    value: Value,
}

/// 键 = `variant|uid`：不同档位/账号的列表互不串。
fn list_cache() -> &'static Mutex<HashMap<String, ListCacheEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<String, ListCacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn list_cache_enabled() -> bool {
    !matches!(
        std::env::var("WB_SHIFT_LIST_CACHE").as_deref(),
        Ok("0") | Ok("false") | Ok("FALSE")
    )
}

/// 主动失效：复制 / 同步 / 切换 / 删除之后调用（写库后 5 秒窗口不再被旧值占住）。
pub fn invalidate_list_cache() {
    locks::recover(list_cache()).clear();
}

/// 作用域失效器：在写操作入口创建，函数**任何**返回路径（含错误）都会清缓存。
pub(crate) struct ListCacheInvalidator;

impl ListCacheInvalidator {
    pub(crate) fn new() -> Self {
        Self
    }
}

impl Drop for ListCacheInvalidator {
    fn drop(&mut self) {
        invalidate_list_cache();
    }
}

fn list_sessions_cached(variant: WbVariant, paths: &SessionPaths, uid: &str) -> Value {
    if !list_cache_enabled() {
        return list_sessions_for_user_at(paths, uid);
    }
    let db = paths.workbuddy_db();
    if !db.is_file() {
        return json!([]);
    }
    let key = format!("{}|{uid}", variant.as_str());
    let stamp = db_stamp(&db);
    {
        let cache = locks::recover(list_cache());
        if let Some(entry) = cache.get(&key) {
            if entry.stamp == stamp && entry.at.elapsed() < LIST_CACHE_TTL {
                return entry.value.clone();
            }
        }
    }
    let value = list_sessions_for_user_at(paths, uid);
    let mut cache = locks::recover(list_cache());
    // 小缓存：只保留最近使用的 16 个账号，避免长期运行后无界增长。
    if cache.len() >= 16 && !cache.contains_key(&key) {
        cache.clear();
    }
    cache.insert(
        key,
        ListCacheEntry {
            stamp,
            at: Instant::now(),
            value: value.clone(),
        },
    );
    value
}

/// 指定账号名下的会话列表（会话管理页的源账号视角）。
///
/// 与 `GET /api/sessions` 的返回同形（`sessions / current / variant`），但来源是
/// 显式账号而非登录态；账号缺 uid 时返回空列表 + `current: null`（与现有容错一致）。
pub fn list_sessions_for_account(account: &Value) -> Value {
    let variant = account::variant_of(account);
    let uid = account_uid(account);
    if uid.is_empty() {
        return json!({ "sessions": [], "current": Value::Null, "variant": variant.as_str() });
    }
    json!({
        "sessions": list_sessions_for_user(variant, &uid),
        "current": uid,
        "variant": variant.as_str(),
    })
}

pub(crate) fn list_sessions_for_user_at(paths: &SessionPaths, uid: &str) -> Value {
    let db = paths.workbuddy_db();
    if !db.is_file() {
        return json!([]);
    }
    // 只读连接复用（A9）：连续打开切号弹窗时命中同一条连接与页缓存。
    with_read_db(&db, |conn| list_sessions_with_conn(conn, paths, uid)).unwrap_or_else(|| json!([]))
}

fn list_sessions_with_conn(conn: &Connection, paths: &SessionPaths, uid: &str) -> Value {
    if !table_exists(conn, "sessions") {
        return json!([]);
    }
    // 列组合按探测结果**拼装**而不是枚举：`custom_title` / `is_playground` 各自缺省为
    // 常量表达式，空间字段（`sessions.space_id` + `spaces` 表）再拼一段可选列 + JOIN。
    // 这样历史库的 4 种列组合行为与改造前逐字一致，而不会与空间可用性相乘成 8 条 SQL。
    let custom_expr = if column_exists(conn, "sessions", "custom_title") {
        "s.custom_title"
    } else {
        "NULL"
    };
    let playground_expr = if column_exists(conn, "sessions", "is_playground") {
        "s.is_playground"
    } else {
        "0"
    };
    let with_space = spaces_join_supported(conn);
    let project_expr = if column_exists(conn, "sessions", "project_id") {
        "s.project_id"
    } else {
        "NULL"
    };
    let transport_expr = if project_expr != "NULL" && column_exists(conn, "sessions", "transport") {
        "s.transport"
    } else {
        "NULL"
    };
    let (space_columns, space_join) = if with_space {
        (
            ", s.space_id, sp.name",
            " LEFT JOIN spaces sp ON sp.id = s.space_id \
             AND sp.user_id = s.user_id AND sp.deleted_at = -1",
        )
    } else {
        (", NULL, NULL", "")
    };
    let sql = format!(
        "SELECT s.id, s.cwd, s.title, {custom_expr}, s.updated_at, {playground_expr}\
         {space_columns}, {project_expr}, {transport_expr} FROM sessions s{space_join} \
         WHERE s.user_id = ?1 AND s.deleted_at IS NULL ORDER BY s.updated_at DESC"
    );
    let mut stmt = match conn.prepare(&sql) {
        Ok(s) => s,
        Err(_) => return json!([]),
    };
    let rows = stmt.query_map([uid], |row| {
        Ok((
            row.get::<_, Option<String>>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, Option<i64>>(4)?,
            row.get::<_, Option<i64>>(5)?,
            row.get::<_, Option<String>>(6)?,
            row.get::<_, Option<String>>(7)?,
            row.get::<_, Option<String>>(8)?,
            row.get::<_, Option<String>>(9)?,
        ))
    });

    let mut sessions: Vec<Value> = Vec::new();
    // 一次扫出 `projects/` 下的正文 id，避免每行都重新遍历同一层目录
    // （189 个会话 × 数十个 workspace 的 stat 会占掉列表页相当一部分时间）。
    let present = project_session_ids(paths);
    if let Ok(iter) = rows {
        for r in iter.flatten() {
            let (
                cid,
                cwd,
                title,
                custom_title,
                updated_at,
                is_playground,
                space_id,
                space_name,
                project_id,
                project_transport,
            ) = r;
            let cid = cid.unwrap_or_default();
            let cwd = cwd.unwrap_or_default();
            if is_claw_workspace(&cwd) {
                continue;
            }
            let mut item = json!({
                "id": cid,
                "title": session_display_title(title, custom_title),
                "cwd": cwd,
                "updatedAt": updated_at.unwrap_or(0),
                "hasHistory": present.contains(&cid),
                "isPlayground": is_playground.unwrap_or(0) != 0,
            });
            if let Some(project_id) = nonempty_text(project_id).filter(|id| id != "-1") {
                item["projectId"] = json!(project_id);
                if let Some(project_transport) = project_transport {
                    item["projectTransport"] = json!(project_transport);
                }
            }
            // 只有真的 JOIN 过 `spaces` 才下发空间字段：老库（无 `spaces` 表 / 无
            // `space_id` 列）保持原返回形状，前端据此回退到按 cwd 分组。
            if with_space {
                let space_id = nonempty_text(space_id);
                let space_name = nonempty_text(space_name);
                if let Some(map) = item.as_object_mut() {
                    map.insert("spaceId".to_string(), json!(space_id));
                    // 空间行缺失 / 已删除（`deleted_at != -1`）时 JOIN 出 NULL，
                    // 由前端回退成 cwd 文件夹名。
                    map.insert("spaceName".to_string(), json!(space_name));
                }
            }
            sessions.push(item);
        }
    }
    json!(sessions)
}

/// `spaces` 表与 `sessions.space_id` 是否可用于关联（WorkBuddy 5.x 的新形状）。
///
/// 四个必需列都要探测：`spaces` 表在更早的库里不存在或列不全，缺任何一列都无法
/// 安全 JOIN（缺 `deleted_at` 会把已删空间当成有效空间），此时整体回退到「不返回
/// 空间字段」，前端按 cwd 分组——与改造前完全一致。
fn spaces_join_supported(conn: &Connection) -> bool {
    table_exists(conn, "spaces")
        && column_exists(conn, "sessions", "space_id")
        && ["id", "user_id", "name", "deleted_at"]
            .iter()
            .all(|column| column_exists(conn, "spaces", column))
}

/// `projects/` 下所有会话正文的 id 集合。
///
/// 覆盖 [`find_project_jsonl`] 的两层布局（`projects/{cid}.jsonl` 与
/// `projects/{workspace}/{cid}.jsonl`），调用方只需判存在性时用它替代逐条调用。
fn project_session_ids(paths: &SessionPaths) -> HashSet<String> {
    let mut ids = HashSet::new();
    let projects = paths.projects_dir();
    let Ok(entries) = std::fs::read_dir(&projects) else {
        return ids;
    };
    let mut collect = |path: &Path| {
        if path.extension().and_then(|ext| ext.to_str()) != Some("jsonl") {
            return;
        }
        if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
            ids.insert(stem.to_string());
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let Ok(files) = std::fs::read_dir(&path) else {
                continue;
            };
            for file in files.flatten() {
                collect(&file.path());
            }
        } else {
            collect(&path);
        }
    }
    ids
}

/// 参与成员会话行的存活索引：按「数据库文件 + 账号」缓存，每个组合只查一次库。
///
/// 为什么批量：预览原来对每个组成员各查一次 `sessions`（本机 162 组 → 数百次开库）。
/// 这里把「该账号在该库里**仍然存活**的会话 id」一次取成集合，判定退化为 O(1) 查找。
/// 缓存键是**数据库文件路径**而不是数据根：`SessionPaths::for_vscode_ext()` 的
/// `data_root` 是空 `PathBuf`，按数据根作键会把所有插件命名空间串成同一格；同时
/// 跨档预览（源读源档、目标读目标档）与单测注入路径都按真实库文件区分才不会串档。
#[derive(Debug, Default)]
pub(crate) struct LiveSessionRows {
    /// `(数据库文件, uid)` → 该账号的存活会话 id 集合；`None` = 该库没有判定依据。
    ///
    /// A17：按 uid 过滤后再查（`WHERE user_id = ?`），不再把整库所有账号的 id 一次性读进
    /// 内存。组内成员通常分属少数账号，按 uid 命中同一格；`组存活判定` 的口径与逐条
    /// `session_row_owner` 完全不变（行存在 + 未删除 + 归属仍是该账号）。
    by_db: HashMap<(PathBuf, String), Option<HashSet<String>>>,
}

impl LiveSessionRows {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// 该账号在该档位数据根下仍然存活的会话 id 集合。
    ///
    /// 存活口径与 `session_row_owner` 逐条判定一致：行存在、`deleted_at IS NULL`（缺列时
    /// 不额外过滤）、`user_id` 仍是该账号。
    ///
    /// `None` = **索引不可用**（库打不开、没有 `sessions` 表、缺 `user_id` 列或查询失败），
    /// 调用方必须据此**不参与过滤**（fail-open）。不能用空集代替：那会让历史/异常库在预览里
    /// 静默清空所有组，而 `storeStatus` 仍是 `ready`，用户得不到任何解释；逐条口径
    /// `session_row_owner` 在同一场景也返回 `None`（列出但标 unknown），两条路径必须同结论。
    pub(crate) fn live_ids(&mut self, paths: &SessionPaths, uid: &str) -> Option<&HashSet<String>> {
        let db = paths.workbuddy_db();
        let cached = self
            .by_db
            .entry((db, uid.to_string()))
            .or_insert_with(|| read_live_session_ids_for(paths, uid));
        cached.as_ref()
    }
}

/// 读取一个库下**指定账号**的未删除会话 id（A17：只读当前组需要的 uid）。
///
/// 返回 `None` 表示**没有判定依据**（库/表/列不可用），与「查到了但一条都没有」（`Some(空集)`）
/// 严格区分，见 [`LiveSessionRows::live_ids`] 的 fail-open 约定。
/// 缺 `deleted_at` 列的历史库没有软删除标记，按「全部存活」读（不额外过滤）。
fn read_live_session_ids_for(paths: &SessionPaths, uid: &str) -> Option<HashSet<String>> {
    // 插件命名空间没有档位数据根（`data_root` 为空）：会话不在 `workbuddy.db` 里，
    // 没有判定依据；这里必须早退，否则会退化成读「当前工作目录下的 workbuddy.db」。
    if paths.data_root.as_os_str().is_empty() {
        return None;
    }
    let db = paths.workbuddy_db();
    with_read_db(&db, |conn| read_live_session_index_for(conn, uid))?
}

fn read_live_session_index_for(conn: &Connection, uid: &str) -> Option<HashSet<String>> {
    if !table_exists(conn, "sessions") || !column_exists(conn, "sessions", "user_id") {
        return None;
    }
    let sql = if column_exists(conn, "sessions", "deleted_at") {
        "SELECT id FROM sessions WHERE user_id = ?1 AND deleted_at IS NULL"
    } else {
        "SELECT id FROM sessions WHERE user_id = ?1"
    };
    let mut stmt = conn.prepare(sql).ok()?;
    let rows = stmt
        .query_map([uid], |row| row.get::<_, Option<String>>(0))
        .ok()?;
    let mut ids: HashSet<String> = HashSet::new();
    for id in rows.flatten().flatten() {
        ids.insert(id);
    }
    Some(ids)
}

/// 在 `{档位数据根}/projects/{workspace}/{cid}.jsonl` 定位会话正文。
pub(crate) fn find_project_jsonl(paths: &SessionPaths, cid: &str) -> Option<PathBuf> {
    let projects = paths.projects_dir();
    if !projects.is_dir() {
        return None;
    }
    let direct = projects.join(format!("{cid}.jsonl"));
    if direct.is_file() {
        return Some(direct);
    }
    for entry in std::fs::read_dir(&projects).ok()?.flatten() {
        if !entry.path().is_dir() {
            continue;
        }
        let p = entry.path().join(format!("{cid}.jsonl"));
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// `projects/` 下的「会话 id → 正文路径」索引：**一次目录遍历**，替代逐成员
/// [`find_project_jsonl`]。
///
/// 为什么需要：关联会话列表要为每个成员定位一次正文，`find_project_jsonl` 每次都要
/// 遍历 `projects/` 并对**每个**工作区子目录各做一次 `is_dir` + 一次 `is_file`
/// （O(成员 × 工作区) 次 stat）。1170 个成员 × 上百个工作区就是十几万次 stat，
/// 用户看到的就是「点开关联会话页要等十几秒」。
///
/// 口径与 [`find_project_jsonl`] 逐字一致（两层布局、根目录优先、子目录按遍历顺序取第一个
/// 命中），差别只有「扫一次」还是「每个成员扫一次」；找不到时同样返回 `None`，
/// 调用方原有的兜底（判 missing）不受影响。
#[derive(Debug, Default)]
pub(crate) struct ProjectIndex {
    /// 会话 id → 正文路径。
    entries: HashMap<String, PathBuf>,
}

impl ProjectIndex {
    /// 扫一遍 `projects/` 建索引；目录不存在或不可读时得到空索引（等价于「一个都没有」）。
    pub(crate) fn scan(paths: &SessionPaths) -> Self {
        let mut entries: HashMap<String, PathBuf> = HashMap::new();
        let projects = paths.projects_dir();
        let Ok(listing) = std::fs::read_dir(&projects) else {
            return Self { entries };
        };
        // 两层布局：先收子目录里的（保持遍历顺序，取第一个命中的工作区），
        // 再让根目录的 `{cid}.jsonl` 覆盖——与 `find_project_jsonl` 的「根目录优先」一致。
        let mut nested: Vec<(String, PathBuf)> = Vec::new();
        for entry in listing.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let Ok(files) = std::fs::read_dir(&path) else {
                    continue;
                };
                for file in files.flatten() {
                    let file = file.path();
                    if let Some(id) = jsonl_session_id(&file) {
                        nested.push((id, file));
                    }
                }
            } else if let Some(id) = jsonl_session_id(&path) {
                entries.insert(id, path);
            }
        }
        for (id, path) in nested {
            entries.entry(id).or_insert(path);
        }
        Self { entries }
    }

    /// 会话正文路径；没索引到（正文不存在 / 只在别的档位）时 `None`。
    pub(crate) fn path_of(&self, cid: &str) -> Option<&Path> {
        self.entries.get(cid).map(PathBuf::as_path)
    }
}

/// `<cid>.jsonl` 的文件名主干（会话 id）；其它扩展名一律忽略。
fn jsonl_session_id(path: &Path) -> Option<String> {
    if path.extension().and_then(|ext| ext.to_str()) != Some("jsonl") {
        return None;
    }
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .map(str::to_string)
}

/// 当前账号库中按 uid 找账号 id（成员 accountId 仅作展示，身份判定仍以 uid 为准）。
pub(super) fn account_id_for_uid(paths: &SessionPaths, uid: &str) -> Option<String> {
    let accounts = account::load_accounts_at(&account::accounts_file_in(&paths.store_root));
    accounts
        .iter()
        .find(|account| account.get("uid").and_then(Value::as_str) == Some(uid))
        .and_then(|account| account.get("id").and_then(Value::as_str))
        .map(String::from)
}

pub(super) fn nonempty_text(value: Option<String>) -> Option<String> {
    value
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// 账号对象里的 uid；前后空白视为缺失。
pub(super) fn account_uid(account: &Value) -> String {
    account
        .get("uid")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// WorkBuddy 侧栏展示名：优先 custom_title（用户改名 / 定时任务名），否则 title。
pub(super) fn session_display_title(title: Option<String>, custom_title: Option<String>) -> String {
    nonempty_text(custom_title)
        .or_else(|| nonempty_text(title))
        .unwrap_or_else(|| "(无标题)".to_string())
}

/// Claw 是账号绑定的 IM 渠道工作区，复制会话行不够，目标账号也用不了。
pub(super) fn is_claw_workspace(cwd: &str) -> bool {
    cwd.trim()
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case("claw"))
}

/// 会话复制能力探测：数据根同时具备 `projects/` 目录与 `workbuddy.db` 的
/// `sessions` 表才算可用（design D6）。
///
/// 为什么必须探测而不是按档位写死：国际版数据根与国内版**不同构**——本机实测
/// 国际版数据根下没有 `projects/`、edge-sync 为 v4。若直接套用国内版假设，
/// 会写出「有 db 记录但没有正文」的半成品会话。
///
/// 纯函数，接受根路径参数以便用临时目录做单元测试。
pub fn session_copy_supported_at(root: &Path) -> bool {
    if !root.join("projects").is_dir() {
        return false;
    }
    let db = root.join("workbuddy.db");
    if !db.is_file() {
        return false;
    }
    with_read_db(&db, |conn| table_exists(conn, "sessions")).unwrap_or(false)
}

// ---------------------------------------------------------------------------
// 单测：只读连接复用（A9）
// ---------------------------------------------------------------------------

#[cfg(test)]
thread_local! {
    static DB_OPENS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn note_db_open() {
    DB_OPENS.with(|count| count.set(count.get() + 1));
}

#[cfg(test)]
fn db_open_count() -> usize {
    DB_OPENS.with(std::cell::Cell::get)
}

#[cfg(test)]
mod conn_reuse_tests {
    use super::*;

    fn temp_db(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "wb_shift_conn_{}_{name}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("临时目录");
        dir.join("workbuddy.db")
    }

    fn create_db(path: &Path) {
        let conn = Connection::open(path).expect("建库");
        conn.execute_batch("CREATE TABLE sessions(id TEXT PRIMARY KEY, user_id TEXT)")
            .expect("建表");
    }

    #[test]
    fn reuse_hits_one_open_for_repeated_queries() {
        let path = temp_db("reuse");
        create_db(&path);
        let before = db_open_count();
        for _ in 0..10 {
            let value = with_read_db_mode(&path, true, |conn| {
                conn.query_row("SELECT COUNT(*) FROM sessions", [], |row| {
                    row.get::<_, i64>(0)
                })
                .expect("查询")
            })
            .expect("连接");
            assert_eq!(value, 0);
        }
        assert_eq!(
            db_open_count() - before,
            1,
            "复用开启时连续 10 次查询只应打开一次连接"
        );
    }

    #[test]
    fn disabled_switch_opens_every_time() {
        let path = temp_db("disabled");
        create_db(&path);
        let before = db_open_count();
        for _ in 0..3 {
            with_read_db_mode(&path, false, |_| ()).expect("连接");
        }
        assert_eq!(
            db_open_count() - before,
            3,
            "开关关闭时必须每次重开（0.9.0 行为）"
        );
    }

    #[test]
    fn db_change_invalidates_cached_connection() {
        let path = temp_db("invalidate");
        create_db(&path);
        let before = db_open_count();
        with_read_db_mode(&path, true, |conn| {
            conn.query_row("SELECT COUNT(*) FROM sessions", [], |row| {
                row.get::<_, i64>(0)
            })
            .expect("查询")
        })
        .expect("连接");
        // 用独立写连接改库 + WAL：主库 / -wal 的 len+mtime 变化必须让缓存失效。
        let writer = Connection::open(&path).expect("写连接");
        writer
            .execute_batch("INSERT INTO sessions(id, user_id) VALUES ('s1','u1')")
            .expect("写入");
        drop(writer);
        let count = with_read_db_mode(&path, true, |conn| {
            conn.query_row("SELECT COUNT(*) FROM sessions", [], |row| {
                row.get::<_, i64>(0)
            })
            .expect("查询")
        })
        .expect("连接");
        assert_eq!(count, 1, "失效后必须读到新数据，不能返回旧快照");
        assert!(
            db_open_count() - before >= 2,
            "库文件变化后必须重建连接（实际打开 {} 次）",
            db_open_count() - before
        );
    }
}

mod codex;
pub mod custom;
mod ide;
pub use ide::{
    codebuddy_edition, codebuddy_settings_files, merge_codebuddy_ide_hooks,
    CODEBUDDY_IDE_HOOK_EVENTS,
};
mod dsh;
mod workbuddy;
use crate::{atomic_json, hub::Hub, now, settings, text};
pub use dsh::{collect_session_logs, is_session_log};
use rusqlite::{types::ValueRef, Connection, OpenFlags};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};
pub use workbuddy::{
    is_workbuddy_hook_command, merge_workbuddy_hooks, workbuddy_edition, workbuddy_settings_files,
    WORKBUDDY_HOOK_EVENTS,
};

/// 旧品牌（`~/.agent-studio`）留下的 hook 入口。
///
/// 不再兼容旧安装：这个函数只用于**清理**——合并配置时把旧入口去掉，避免同一事件
/// 被旧二进制和新入口各触发一次。旧目录与旧二进制不主动删除，用户数据留在原处。
/// 对 companion-runtime 公开，供安装/卸载路径识别并摘除历史重复注册。
pub fn legacy_hook_command(command: &str) -> bool {
    command.contains(".agent-studio/bin/agent-studio-runtime") && command.contains(" hook")
}
pub fn query(db: &Connection, sql: &str) -> Result<Vec<Value>, String> {
    let mut st = db
        .prepare(sql)
        .map_err(|_| "数据库结构不兼容".to_string())?;
    let names: Vec<String> = st.column_names().iter().map(|s| s.to_string()).collect();
    let rows = st
        .query_map([], |row| {
            let mut v = serde_json::Map::new();
            for (i, name) in names.iter().enumerate() {
                let x = match row.get_ref(i)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(n) => json!(n),
                    ValueRef::Real(n) => json!(n),
                    ValueRef::Text(b) | ValueRef::Blob(b) => json!(String::from_utf8_lossy(b)),
                };
                v.insert(name.clone(), x);
            }
            Ok(Value::Object(v))
        })
        .map_err(|_| "无法查询数据库")?;
    rows.map(|r| r.map_err(|_| "无法读取数据库行".into()))
        .collect()
}
pub fn open(paths: &[PathBuf]) -> Result<Connection, String> {
    for p in paths {
        if let Ok(db) = Connection::open_with_flags(
            p,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        ) {
            let _ = db.busy_timeout(std::time::Duration::from_millis(150));
            return Ok(db);
        }
    }
    Err("数据库不可读".into())
}
#[derive(Default)]
pub struct Context {
    pub round: String,
    pub cwd: String,
    pub pending: Vec<Value>,
    pub seen: std::collections::HashSet<String>,
}
pub struct Collector {
    pub hub: Hub,
    pub settings: Value,
    pub home: PathBuf,
    pub live: HashMap<String, Value>,
    pub contexts: HashMap<String, Context>,
    pub tail: crate::tail::Tail,
    pub rows: HashMap<String, Value>,
    pub hook_count: u64,
    pub integrations: Value,
    pub last_hook_at: HashMap<String, i64>,
    pub ide_live: HashMap<String, Value>,
    pub ide_hook_count: u64,
    pub workbuddy_live: HashMap<String, Value>,
    pub workbuddy_hook_count: u64,
    pub workbuddy_log_watch: workbuddy::LogWatch,
    /// WorkBuddy 会话标题的只读缓存（`workbuddy.db` → `sessions.custom_title/title`）。
    /// hook 载荷里没有标题，只能读客户端的库；30 秒 TTL，失败静默回退。
    pub workbuddy_titles: workbuddy::Titles,
    /// DSH 只读会话日志监听（第 4 个来源）。
    pub dsh_log_watch: dsh::LogWatch,
    /// Ignore completion events after a user closes a task, until new activity arrives.
    pub closed_monitor_sessions: HashSet<String>,
    pub workbuddy_presence: crate::host_process::HostPresence,
    pub ide_presence: crate::host_process::HostPresence,
    pub vscode_presence: crate::host_process::HostPresence,
    pub codex_read_state: crate::codex_read_state::ReadStateObserver,
    pub custom_store: crate::custom::Store,
    pub custom_engine: crate::custom::Engine,
    pub custom_diagnostics: std::collections::VecDeque<Value>,
    pub custom_stats: HashMap<String, (Option<i64>, Option<i64>)>,
}
impl Collector {
    pub fn new(home: PathBuf) -> Result<Self, String> {
        let file = home.join(".workbuddy-shift-companion/settings.json");
        let settings = if file.exists() {
            settings::validate(
                &serde_json::from_slice(&std::fs::read(file).map_err(|e| e.to_string())?)
                    .map_err(|_| "配置文件无效")?,
            )?
        } else {
            settings::defaults()
        };
        // 旧配置迁移：`integrations.json` 里可能还留着已下线来源的键（v0.5.x 的
        // `"codeg": true`）。丢弃未知键而不是报错——报错会让 `Collector::new` 失败、
        // runtime 直接起不来。保存路径（`set_integration_automatic`）只写 `SOURCES`
        // 内的键，所以残留键在下一次保存时自然消失。
        let integrations =
            match std::fs::read(home.join(".workbuddy-shift-companion/integrations.json")) {
                Ok(bytes) => {
                    let raw: Value = serde_json::from_slice(&bytes).map_err(|_| "接入策略无效")?;
                    let map = raw.as_object().ok_or("接入策略无效")?;
                    let mut kept = serde_json::Map::new();
                    for (source, enabled) in map {
                        if !settings::SOURCES.contains(&source.as_str()) {
                            continue;
                        }
                        if !enabled.is_boolean() {
                            return Err("接入策略无效".into());
                        }
                        kept.insert(source.clone(), enabled.clone());
                    }
                    Value::Object(kept)
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
                Err(e) => return Err(e.to_string()),
            };
        let mut c = Self {
            integrations,
            last_hook_at: HashMap::new(),
            hub: Hub::new(),
            custom_store: crate::custom::Store::load(&home),
            custom_engine: Default::default(),
            custom_diagnostics: Default::default(),
            custom_stats: HashMap::new(),
            settings,
            home,
            live: HashMap::new(),
            contexts: HashMap::new(),
            tail: Default::default(),
            rows: HashMap::new(),
            hook_count: 0,
            ide_live: HashMap::new(),
            ide_hook_count: 0,
            workbuddy_live: HashMap::new(),
            workbuddy_hook_count: 0,
            workbuddy_log_watch: Default::default(),
            workbuddy_titles: Default::default(),
            dsh_log_watch: Default::default(),
            closed_monitor_sessions: HashSet::new(),
            workbuddy_presence: crate::host_process::HostPresence::for_host("workbuddy"),
            ide_presence: crate::host_process::HostPresence::for_host("codebuddy-ide"),
            vscode_presence: crate::host_process::HostPresence::for_host("vscode"),
            codex_read_state: Default::default(),
        };
        c.restore_codex_recovery();
        Ok(c)
    }
    pub fn poll(&mut self) {
        for id in settings::SOURCES {
            if self.settings["sources"][id]["enabled"] != true {
                self.hub.health(id, "disabled", "已关闭监听");
                continue;
            }
            let result = match id {
                "codex" => self.poll_codex(),
                "workbuddy" => self.poll_workbuddy(),
                "dsh" => self.poll_dsh(),
                _ => self.poll_ide(),
            };
            if let Err(e) = result {
                self.hub.health(id, "error", &e);
            }
        }
        self.hub.ready = true;
        self.poll_custom();
        if self.settings["sources"]["codex"]["enabled"] == true {
            let previous_viewed: HashMap<String, Value> = self
                .hub
                .sessions
                .iter()
                .filter(|(_, s)| s["source"] == "codex")
                .map(|(id, s)| (id.clone(), s["viewedRoundId"].clone()))
                .collect();
            let file = self.paths("codex")[0].join(".codex-global-state.json");
            self.codex_read_state.poll(&file, &mut self.hub, now());
            let changed: Vec<String> = self
                .hub
                .sessions
                .iter()
                .filter(|(id, s)| {
                    s["source"] == "codex"
                        && !s["viewedRoundId"].is_null()
                        && previous_viewed.get(*id) != Some(&s["viewedRoundId"])
                })
                .map(|(_, s)| text(&s["sessionId"]))
                .collect();
            for sid in changed {
                self.save_codex_recovery(&sid);
            }
        } else {
            self.codex_read_state = Default::default();
        }
    }
    pub fn request(&mut self, command: &str, payload: &Value) -> Result<Value, String> {
        match command {
            "session_monitor_close" => {
                let source = payload["source"]
                    .as_str()
                    .filter(|s| {
                        settings::SOURCES.contains(s) || crate::custom::parse_source(s).is_some()
                    })
                    .ok_or("无效 Agent 来源")?;
                let sid = payload["sessionId"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("无效会话 ID")?;
                let round = payload["roundId"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("无效轮次 ID")?;
                let id = format!("{source}:{sid}");
                if self.hub.sessions.get(&id).is_none_or(|session| {
                    session["source"] != source
                        || session["sessionId"] != sid
                        || session["roundId"] != round
                }) {
                    return Ok(json!({"closed":false}));
                }
                if source == "codex" {
                    // Commit removal under the same lock used by offline Hooks before
                    // clearing memory. A failed write must leave the avatar intact.
                    if !crate::codex_recovery::remove_round(
                        &self.home,
                        &self.settings,
                        &self.integrations,
                        sid,
                        round,
                    )? {
                        return Ok(json!({"closed":false}));
                    }
                    self.live.remove(sid);
                } else if source == "codebuddy-ide" {
                    self.ide_live.remove(sid);
                } else if source == "workbuddy" {
                    self.workbuddy_live.remove(sid);
                } else if source == "dsh" {
                    // 记住被关掉的轮次：日志轮询还要用它区分「同一 turn 的后续
                    // 事件」（丢弃）和「下一个 turn」（正常建档）。
                    self.dsh_log_watch.close(sid, round);
                } else if source.starts_with(crate::custom::SOURCE_PREFIX) {
                    self.custom_engine.forget(&id);
                }
                self.hub.sessions.remove(&id);
                self.hub
                    .events
                    .retain(|event| event["sessionId"] != id || event["roundId"] != round);
                if matches!(source, "workbuddy" | "dsh") {
                    if self.closed_monitor_sessions.len() >= 512 {
                        self.closed_monitor_sessions.clear();
                    }
                    self.closed_monitor_sessions.insert(id);
                }
                Ok(json!({"closed":true}))
            }
            "settings_get" => Ok(self.settings.clone()),
            "settings_set" => {
                let next = settings::validate(payload)?;
                atomic_json(
                    &self.home.join(".workbuddy-shift-companion/settings.json"),
                    &next,
                )?;
                for id in settings::SOURCES {
                    if next["sources"][id] != self.settings["sources"][id] {
                        for path in self.paths(id) {
                            self.tail.forget_under(&path);
                        }
                        self.hub.sessions.retain(|_, s| s["source"] != id);
                        self.rows.retain(|k, _| !k.starts_with(&format!("{id}:")));
                        self.contexts
                            .retain(|k, _| !k.starts_with(&format!("{id}:")));
                        if id == "codex" {
                            self.live.clear();
                            self.codex_read_state = Default::default();
                            crate::codex_recovery::clear(&self.home);
                        }
                        if id == "codebuddy-ide" {
                            self.ide_live.clear();
                            self.ide_hook_count = 0;
                        }
                        if id == "workbuddy" {
                            self.workbuddy_live.clear();
                            self.workbuddy_hook_count = 0;
                        }
                        if id == "dsh" {
                            // 路径/开关变了：丢掉偏移量与已建档会话，下一轮重新首扫。
                            self.reset_dsh();
                        }
                    }
                }
                self.settings = next;
                Ok(self.settings.clone())
            }
            "settings_check" => {
                let id = payload["source"]
                    .as_str()
                    .filter(|s| settings::SOURCES.contains(s))
                    .ok_or("未知 Agent 来源")?;
                let mut v = self.settings.clone();
                v["sources"][id]["path"] = payload["path"].clone();
                let v = settings::validate(&v)?;
                let paths: Vec<_> = settings::paths(&self.home, &v, id)
                    .into_iter()
                    .filter(|p| {
                        if matches!(id, "codex" | "workbuddy" | "codebuddy-ide" | "dsh") {
                            std::fs::read_dir(p).is_ok()
                        } else {
                            std::fs::File::open(p).is_ok()
                        }
                    })
                    .collect();
                Ok(
                    json!({"ok":!paths.is_empty(),"paths":paths,"detail":if paths.is_empty(){"未找到可读取的数据路径"}else{"路径可读取；会话状态以监听结果为准"}}),
                )
            }
            "custom_integrations_get" => Ok(self.custom_status()),
            "custom_integrations_set" => self.custom_manage(payload),
            "custom_preview" => Ok(self.custom_preview(payload)),
            "custom_hook" => Ok(self.ingest_custom_hook(payload)),
            _ => Err("不支持的命令".into()),
        }
    }
    pub fn paths(&self, id: &str) -> Vec<PathBuf> {
        settings::paths(&self.home, &self.settings, id)
    }
    pub fn presence_mut(
        &mut self,
        source: &str,
        kind: &str,
    ) -> Option<&mut crate::host_process::HostPresence> {
        match (source, kind) {
            ("workbuddy", _) => Some(&mut self.workbuddy_presence),
            ("codebuddy-ide", "vscode") => Some(&mut self.vscode_presence),
            ("codebuddy-ide", _) => Some(&mut self.ide_presence),
            _ => None,
        }
    }
    pub fn integration_automatic(&self, source: &str) -> bool {
        self.integrations[source] != false
    }
    pub fn set_integration_automatic(&mut self, source: &str, enabled: bool) -> Result<(), String> {
        let mut next = self.integrations.clone();
        next[source] = json!(enabled);
        atomic_json(
            &self
                .home
                .join(".workbuddy-shift-companion/integrations.json"),
            &next,
        )?;
        self.integrations = next;
        if source == "codex" && !enabled {
            crate::codex_recovery::clear(&self.home);
            self.hub.sessions.retain(|_, s| s["source"] != "codex");
            self.live.clear();
        }
        Ok(())
    }
    pub fn ingest_hook(&mut self, p: &Value) -> bool {
        let source = hook_agent(p).to_string();
        if !self.integration_automatic(&source) {
            return false;
        }
        let accepted = match source.as_str() {
            "codebuddy-ide" => self.ingest_ide_hook(p),
            "workbuddy" => self.ingest_workbuddy_hook(p),
            "codex" => self.ingest_codex_hook(p),
            _ => false,
        };
        if accepted {
            self.last_hook_at.insert(source, now());
        }
        accepted
    }
}
fn hook_agent(p: &Value) -> &str {
    // Codex SessionStart already uses `source` for startup/resume/clear.
    // Routing must not treat that as the built-in companion source.
    match p["agent_source"]
        .as_str()
        .or_else(|| p["source"].as_str())
        .unwrap_or("codex")
    {
        "codebuddy-ide" => "codebuddy-ide",
        "workbuddy" => "workbuddy",
        "codex" => "codex",
        _ => "codex",
    }
}

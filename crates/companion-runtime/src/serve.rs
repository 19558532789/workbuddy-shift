//! 常驻运行时：RPC 与通知轮询的 serve 循环。
//!
//! 采集器 worker（分片 poll、命令优先、忙时降级）在 [`worker`] 子模块；这里只负责
//! HTTP 侧的鉴权、命令路由与快照分发。

use super::integrations::install_hooks;
use super::{collector_request_command, ensure_hook_binary, Notifications};
use companion_core::adapters::stage::STEP_BUDGET;
use companion_core::{adapters::Collector, atomic_json, now, text};
use companion_runtime::{endpoint, home, HookSpool, PROTOCOL};
use fs2::FileExt;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Read;
use std::time::{Duration, Instant};

mod worker;

pub(super) fn serve() -> Result<(), String> {
    let home = home();
    let dir = home.join(".workbuddy-shift-companion");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("runtime-v1.lock"))
        .map_err(|e| e.to_string())?;
    if lock.try_lock_exclusive().is_err() {
        return Ok(());
    }
    // Built-in hook install only copies this binary when that agent's config
    // directory already exists. Custom commands point at the same path, so
    // publish it on every start or a custom-only setup has nothing to run.
    let _ = ensure_hook_binary(&home);
    let collector = Collector::new(home.clone())?;
    let warning = install_hooks(&collector).err();
    let server = tiny_http::Server::http("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = server.server_addr().to_ip().ok_or("无效监听地址")?.port();
    let token = uuid::Uuid::new_v4().to_string();
    let (jobs, receiver) = std::sync::mpsc::channel::<worker::Job>();
    let (updates, changes) = std::sync::mpsc::channel::<Value>();
    // 接入状态的最新一份留在主循环里，供「采集器忙」时降级使用（`worker::dispatch`）。
    // 走 channel 而不是锁：worker 是唯一写者，HTTP 线程只在自己这一侧读局部变量，
    // 不需要共享可变状态。
    let (integrations_out, integrations_changes) = std::sync::mpsc::channel::<Value>();
    let initial_settings = collector.settings.clone();
    // 阶段进度只有一个原子量：worker 写、HTTP 线程读（见 `adapters::stage`）。
    let stage = collector.stage.clone();
    // WorkBuddy / CodeBuddy IDE hooks write to this spool instead of blocking on
    // RPC. The worker drains it every iteration (~100ms), including events that
    // accumulated while the daemon was not running.
    let hook_spool = HookSpool::new(&home);
    let worker_thread = std::thread::spawn(move || {
        worker::run(
            collector,
            hook_spool,
            receiver,
            updates,
            integrations_out,
            STEP_BUDGET,
        )
    });
    atomic_json(
        &endpoint(&home),
        &json!({"protocol":PROTOCOL,"port":port,"token":token,"pid":std::process::id()}),
    )?;
    let mut clients: HashMap<String, Instant> = HashMap::new();
    let mut owner = String::new();
    let mut idle = Instant::now();
    let saved: Value = std::fs::read(dir.join("desktop-notifications.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null);
    let mut notify = Notifications {
        seen: saved["seen"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        initialized: false,
    };
    let mut alerts = Vec::new();
    let mut snapshot =
        json!({"version":1,"ready":false,"sessions":[],"events":[],"sources":{},"ts":now()});
    let mut settings = initial_settings;
    let mut last_seen = String::new();
    let mut last_integrations: Option<Value> = None;
    loop {
        while let Ok(next) = changes.try_recv() {
            snapshot = next;
            alerts.extend(notify.ingest(&snapshot));
            if alerts.len() > 60 {
                alerts.drain(..alerts.len() - 60);
            }
            let seen = json!(notify.seen).to_string();
            if seen != last_seen
                && atomic_json(
                    &dir.join("desktop-notifications.json"),
                    &json!({"seen":notify.seen,"alerts":[]}),
                )
                .is_ok()
            {
                last_seen = seen;
            }
        }
        while let Ok(next) = integrations_changes.try_recv() {
            last_integrations = Some(next);
        }
        clients.retain(|_, t| t.elapsed() < Duration::from_secs(15));
        if !clients.contains_key(&owner) {
            owner = clients.keys().min().cloned().unwrap_or_default();
        }
        if !clients.is_empty() {
            idle = Instant::now();
        }
        if idle.elapsed() > Duration::from_secs(20) {
            break;
        }
        let Some(mut request) = server
            .recv_timeout(Duration::from_millis(100))
            .map_err(|e| e.to_string())?
        else {
            continue;
        };
        // The loopback port is not a capability: every request must carry the
        // per-runtime bearer token and must not come from a browser Origin.
        let authenticated = request.headers().iter().any(|h| {
            h.field.equiv("Authorization") && h.value.as_str() == format!("Bearer {token}")
        });
        if request.url() != "/rpc"
            || request.method() != &tiny_http::Method::Post
            || !authenticated
            || request.headers().iter().any(|h| h.field.equiv("Origin"))
        {
            let _ = request.respond(tiny_http::Response::empty(403));
            continue;
        }
        let mut bytes = Vec::new();
        let _ = request
            .as_reader()
            .take(1024 * 1024 + 1)
            .read_to_end(&mut bytes);
        if bytes.len() > 1024 * 1024 {
            let _ = request.respond(tiny_http::Response::empty(413));
            continue;
        }
        let result = (|| -> Result<Value, String> {
            let req: Value = serde_json::from_slice(&bytes).map_err(|_| "请求格式无效")?;
            let p = &req["payload"];
            match req["command"].as_str().unwrap_or("") {
                "hello" => {
                    let id = p["client"]
                        .as_str()
                        .filter(|s| !s.is_empty() && s.len() < 100)
                        .ok_or("客户端无效")?;
                    clients.insert(id.into(), Instant::now());
                    if owner.is_empty() {
                        owner = id.into();
                    }
                    Ok(json!({"protocol":PROTOCOL}))
                }
                "poll" => {
                    let id = p["client"].as_str().ok_or("客户端无效")?;
                    let entry = clients.get_mut(id).ok_or("客户端租约失效")?;
                    *entry = Instant::now();
                    let native = if owner == id {
                        std::mem::take(&mut alerts)
                            .into_iter()
                            .filter(|a| {
                                settings["notifications"]["desktop"] == true
                                    && settings["notifications"][text(&a["kind"])] != false
                            })
                            .map(|mut a| {
                                a["sound"] = settings["notifications"]["sound"].clone();
                                a
                            })
                            .collect::<Vec<_>>()
                    } else {
                        vec![]
                    };
                    Ok(
                        json!({"snapshot":snapshot,"settings":settings,"notifications":native,"owner":owner==id,"warning":warning}),
                    )
                }
                "leave" => {
                    clients.remove(&text(&p["client"]));
                    Ok(json!(true))
                }
                "hook" => {
                    let terminal = p["agent_source"] == "codex";
                    if terminal {
                        let (send, receive) = std::sync::mpsc::channel();
                        jobs.send(("hook".into(), p.clone(), Some(send)))
                            .map_err(|_| "采集器已退出")?;
                        receive
                            .recv_timeout(Duration::from_secs(2))
                            .map_err(|_| "结束事件未被采集器确认")?
                    } else {
                        jobs.send(("hook".into(), p.clone(), None))
                            .map_err(|_| "采集器已退出")?;
                        Ok(json!(true))
                    }
                }
                "settings_get" => Ok(settings.clone()),
                command if collector_request_command(command) => {
                    // 只读命令在 worker 忙时降级成「上次已知状态 + 稍后重试」，
                    // 写下盘的命令仍然等满预算、超时给带阶段名与耗时的文案。
                    let fallback = worker::fallback_for(command, last_integrations.as_ref());
                    let value = worker::dispatch(
                        &jobs,
                        command,
                        p,
                        worker::budget_for(fallback.as_ref()),
                        fallback.as_ref(),
                        &stage,
                    )?;
                    if command == "settings_set" {
                        settings = value.clone();
                    }
                    Ok(value)
                }
                _ => Err("不支持的命令".into()),
            }
        })();
        let body = match result {
            Ok(v) => json!({"value":v}),
            Err(e) => json!({"error":e}),
        };
        let _ = request.respond(
            tiny_http::Response::from_string(body.to_string()).with_header(
                tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap(),
            ),
        );
    }
    let _ = jobs.send(("shutdown".into(), Value::Null, None));
    drop(jobs);
    let _ = worker_thread.join();
    let _ = std::fs::remove_file(endpoint(&home));
    drop(lock);
    Ok(())
}

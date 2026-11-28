//! WorkBuddy hook 事件解析与 ingest。

use super::*;

/// 文案取自 `message` / `title`；都没有时用调用方给的兜底文案
/// （授权请求与提问的兜底措辞不同，不能共用一句「需要你确认」）。
pub(crate) fn wait_text(p: &Value, fallback: &str) -> String {
    let message = content(&p["message"]);
    if !message.trim().is_empty() {
        return message;
    }
    let title = p["title"].as_str().map(str::trim).unwrap_or("");
    if !title.is_empty() {
        return title.to_owned();
    }
    fallback.to_owned()
}

/// WorkBuddy 的会话 id 恒为标准 UUID（8-4-4-4-12）。本机 2026-11-28 只读核对：743/743
/// 个真实会话都是 UUID，`workbuddy:s1` 这类短 id 从来不是真实会话。
///
/// 旧 spool 里 2026-11-26 写入的测试事件（`session_id="s1"`、无 cwd、无时间戳）在 checkpoint
/// 失效后被重放，就造出了一张点不开的幽灵卡片。门禁放在适配器层：不合规的 id 直接忽略，
/// 不建会话；将来客户端真引入了非 UUID 会话，要在这里放宽，而不是在 UI 兜。
pub(crate) fn session_id_is_uuid(sid: &str) -> bool {
    const SHAPE: [usize; 5] = [8, 4, 4, 4, 12];
    let parts: [&str; 5] = match sid.split('-').collect::<Vec<_>>().try_into() {
        Ok(parts) => parts,
        Err(_) => return false,
    };
    parts
        .iter()
        .zip(SHAPE)
        .all(|(part, len)| part.len() == len && part.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub(crate) fn confirmation_notification(p: &Value) -> bool {
    let kind = p["notification_type"]
        .as_str()
        .or(p["notificationType"].as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if kind == "auth_success" {
        return false;
    }
    if kind == "idle_prompt"
        || kind.contains("permission")
        || kind.contains("confirm")
        || kind.contains("approval")
        || kind.contains("credential")
    {
        return true;
    }
    let text = format!(
        "{} {}",
        content(&p["message"]),
        p["title"].as_str().unwrap_or("")
    );
    text.contains('?')
        || text.contains('？')
        || text.contains("确认")
        || text.contains("Allow ")
        || text.contains("Deny ")
        || text.contains("允许")
        || text.contains("拒绝")
        || text.to_ascii_lowercase().contains("credential")
        || text.contains("凭证")
}

impl Collector {
    pub fn ingest_workbuddy_hook(&mut self, p: &Value) -> bool {
        if self.settings["sources"]["workbuddy"]["enabled"] != true {
            return false;
        }
        let get = |a: &str, b: &str| p[a].as_str().or(p[b].as_str()).unwrap_or("").to_owned();
        let sid = get("session_id", "sessionId");
        let event = get("hook_event_name", "hookEventName");
        // `FinalStop` 是客户端在会话真正结束时的收尾事件（`Stop` 之后还会再来一次）；
        // 只在这里接收，不写进 `WORKBUDDY_HOOK_EVENTS` 注册表——把未知事件名写进客户端
        // 的 `settings.json` 有让整份 hook 配置失效的风险。
        if !session_id_is_uuid(&sid)
            || !matches!(
                event.as_str(),
                "SessionStart"
                    | "SessionEnd"
                    | "UserPromptSubmit"
                    | "PreToolUse"
                    | "PostToolUse"
                    | "PostToolUseFailure"
                    | "PermissionRequest"
                    | "Stop"
                    | "FinalStop"
                    | "Notification"
                    | "PreCompact"
                    | "Interrupt"
            )
        {
            return false;
        }
        let key = format!("workbuddy:{sid}");
        if self.closed_monitor_sessions.contains(&key) {
            if matches!(
                event.as_str(),
                "Stop" | "FinalStop" | "SessionEnd" | "Interrupt"
            ) {
                return false;
            }
            if matches!(
                event.as_str(),
                "SessionStart" | "UserPromptSubmit" | "PreToolUse" | "PermissionRequest"
            ) {
                self.closed_monitor_sessions.remove(&key);
            }
        }
        // 载荷里没有 `timestamp` 是常态（`UserPromptSubmit` 只带 5 个字段）。此时用事件
        // 落地时间 `_observedAt`（runtime 在 spool / inbox 解码时注入）兜底，再退到 now()：
        // 否则两天前的积压会在重放时被记成"刚刚发生"。
        let ts = p["timestamp"]
            .as_i64()
            .filter(|n| *n > 0)
            .or_else(|| p["_observedAt"].as_i64().filter(|n| *n > 0))
            .unwrap_or_else(now);
        let previous = self.workbuddy_live.get(&sid).cloned();
        let mut state = previous
            .clone()
            .unwrap_or(json!({"roundId":"","cwd":"","calls":{}}));
        let turn = get("turn_id", "turnId");
        let begins = matches!(event.as_str(), "SessionStart" | "UserPromptSubmit");
        let round = if !turn.is_empty() {
            turn
        } else if begins {
            format!("turn:{ts}")
        } else {
            state["roundId"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or(format!("turn:{ts}"))
        };
        if previous.is_some() && state["roundId"] != round && !begins {
            return false;
        }
        if previous.is_none() || state["roundId"] != round {
            state["calls"] = json!({});
        }
        state["roundId"] = json!(round);
        if let Some(cwd) = p["cwd"].as_str().filter(|s| !s.is_empty()) {
            state["cwd"] = json!(cwd);
        }
        let edition = get("agent_edition", "agentEdition");
        let agent_type = if matches!(edition.as_str(), "international" | "workbuddy-ai") {
            "workbuddy-ai".to_owned()
        } else if matches!(edition.as_str(), "domestic" | "workbuddy") {
            "workbuddy".to_owned()
        } else {
            state["agentType"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("workbuddy")
                .to_owned()
        };
        state["agentType"] = json!(agent_type);
        // A. 会话标题：载荷里没有标题字段，真实标题在客户端自己的 `workbuddy.db`。
        // 只有 `UserPromptSubmit`（首帧拿到标题）与 `Stop`/`FinalStop`（客户端可能在这之后
        // 才生成摘要）各刷一次库；其余帧不打库，沿用载荷里的 `session_title`。
        // 查询失败 / 库不可用时 `queried == false`，此时既不回标题也不判死链。
        let refresh_title = matches!(event.as_str(), "UserPromptSubmit" | "Stop" | "FinalStop");
        let looked_up = if refresh_title {
            self.workbuddy_titles
                .lookup(&self.home, &agent_type, &sid, ts)
        } else {
            TitleLookup::default()
        };
        let payload_title = p["session_title"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        // 优先级：库（custom_title → title）→ 载荷 session_title → prompt（各分支自行兜底）。
        let title = looked_up
            .title
            .clone()
            .or(payload_title)
            .unwrap_or_default();
        let base = json!({
            "source":"workbuddy",
            "sessionId":sid,
            "cwd":state["cwd"],
            "agentType":agent_type,
            "roundId":round,
            "ts":ts
        });
        let mut emit = |ev| self.hub.ingest(merge(base.clone(), ev));
        if previous.is_none() || begins {
            emit(json!({"type":"start"}));
        }
        // 查询成功才写 `openable`：库里有这一行 ⇒ 点得开；成功查询却查不到行（或只有
        // `deleted_at` 非空的删除行）⇒ 客户端只会显示"暂无对话记录"，不给入口。
        // 查询失败时保持乐观（不写），避免把刚建好、库里还没落行的会话误判成死链。
        if refresh_title && looked_up.queried {
            emit(json!({"type":"meta","openable":looked_up.present}));
        }
        let tool = get("tool_name", "toolName");
        let id = get("tool_use_id", "toolUseId");
        let input = p
            .get("tool_input")
            .or(p.get("toolInput"))
            .cloned()
            .unwrap_or(Value::Null);
        match event.as_str() {
            "UserPromptSubmit" => {
                for (call, c) in state["calls"].as_object().unwrap() {
                    if c["async"] == true || c["permission"] == true {
                        emit(json!({"type":"resolve","callId":call}));
                    }
                }
                let prompt = content(&p["prompt"]);
                // 库里有标题就用库里的；没有再退回首条用户消息（与修复前一致，但现在
                // 只是一个过渡值：`Stop` 之后会再刷一次库）。客户端重命名会话后，
                // 下一条 prompt 就会把新名字带进来。
                let label = if !title.is_empty() { title } else { prompt };
                if !label.trim().is_empty() {
                    emit(json!({"type":"meta","title":label}));
                }
            }
            "PreToolUse" => {
                // 「授权已决策」不变式：同一会话里只要有新的工具开始执行，之前那次授权
                // 询问就必然已经有结果了 —— 用户允许了才会往下跑；拒绝了不会有这次调用。
                //
                // 但 `PermissionRequest` 与确认类 `Notification` 建立的等待**没有结束
                // 事件**：过去只能等 `UserPromptSubmit` 或 `Stop` 才消解，于是用户在
                // 客户端点了「允许」之后，悬浮窗卡片还会一直显示「需要授权」，直到下一轮
                // 对话。工具开始执行是「授权已决策」最早、也是最可靠的信号，就在这里清。
                //
                // 事件顺序假设：`PermissionRequest` 先于 `PreToolUse`（客户端在真正执行
                // 前才请求授权）。如果哪天客户端把 `PreToolUse` 提前到授权询问之前，这里
                // 会误清掉真实等待——那时必须退回按 `tool_use_id` 精确匹配。
                //
                // `async` 的 call 不参与清理：`request_user_input_async` 是「异步提问」，
                // 工具开始执行不代表用户已经作答，它的 question 等待要留到用户真的回答。
                let pending_permissions: Vec<String> = state["calls"]
                    .as_object()
                    .map(|calls| {
                        calls
                            .iter()
                            .filter(|(_, c)| {
                                c["permission"] == true
                                    && c["resolved"] != true
                                    && c["async"] != true
                            })
                            .map(|(call, _)| call.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                // 被清掉的若正好是当前这个 `tool_use_id`（`PermissionRequest` 带了 id 且
                // 随后执行的就是它），这次 PreToolUse 仍然要把它登记成正在执行的工具，
                // 否则这张卡会停在「已决策」而不是「执行中」，也就不会再有 step。
                let mut cleared_current = false;
                for call in pending_permissions {
                    if let Some(entry) = state["calls"][&call].as_object_mut() {
                        entry.insert("resolved".into(), json!(true));
                    }
                    cleared_current |= call == id;
                    emit(json!({"type":"resolve","callId":call}));
                }
                let open = state["calls"][&id]["resolved"] != true || cleared_current;
                if !id.is_empty() && open {
                    state["calls"][&id] = json!({
                        "tool":tool,
                        "resolved":false,
                        "async":tool.ends_with("request_user_input_async"),
                        "ts":ts
                    });
                    if question_tool(&tool) {
                        emit(json!({
                            "type":"wait",
                            "callId":id,
                            "kind":"question",
                            "tool":tool,
                            "text":question(&input),
                            "questions":questions(&input)
                        }));
                    } else {
                        emit(json!({"type":"step","eventId":id,"label":tool}));
                    }
                }
            }
            "PostToolUse" | "PostToolUseFailure" => {
                if !id.is_empty() {
                    let is_async = state["calls"][&id]["async"] == true
                        || tool.ends_with("request_user_input_async");
                    state["calls"][&id] = json!({
                        "tool":tool,
                        "resolved":true,
                        "async":is_async,
                        "ts":ts
                    });
                    if !is_async {
                        emit(json!({"type":"resolve","callId":id}));
                    }
                }
                // 权限确认通过后客户端会继续执行同一个工具：`PermissionRequest`
                // 没带 `tool_use_id` 时用的是 `perm:<ts>` 占位，按 id 对不上，
                // 这里按工具名兜底清掉，避免卡片一直挂着。
                //
                // 确认类 `Notification` 的 call 记的是 `tool="notification"`，永远不会
                // 等于真实工具名，所以在按工具名匹配之外再把它整体纳入兜底：这条兜底覆盖
                // 没有后续 `PreToolUse` 的执行路径（工具复用、客户端内部重试等）。
                let stale: Vec<String> = state["calls"]
                    .as_object()
                    .map(|calls| {
                        calls
                            .iter()
                            .filter(|(call, c)| {
                                c["permission"] == true
                                    && c["resolved"] != true
                                    && *call != &id
                                    && (c["tool"] == json!("notification")
                                        || (!tool.is_empty() && c["tool"] == json!(tool)))
                            })
                            .map(|(call, _)| call.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                for call in stale {
                    if let Some(c) = state["calls"][&call].as_object_mut() {
                        c.insert("resolved".into(), json!(true));
                    }
                    emit(json!({"type":"resolve","callId":call}));
                }
            }
            "PermissionRequest" => {
                let call = if id.is_empty() {
                    format!("perm:{ts}")
                } else {
                    id.clone()
                };
                if state["calls"][&call]["resolved"] != true {
                    state["calls"][&call] = json!({
                        "tool":if tool.is_empty() {"permission"} else {&tool},
                        "resolved":false,
                        "permission":true,
                        "ts":ts
                    });
                    // 只做检测，不替用户做「允许/拒绝」决策；`graceMs` 让 hub 在
                    // 2.5 秒内保持沉默，覆盖客户端的自动批准。
                    emit(json!({
                        "type":"wait",
                        "callId":call,
                        "kind":"permission",
                        "graceMs":crate::hub::PERMISSION_GRACE_MS,
                        "tool":if tool.is_empty() {"permission"} else {&tool},
                        "text":wait_text(p, "需要你授权")
                    }));
                }
            }
            "Stop" | "FinalStop" | "SessionEnd" | "Interrupt" => {
                // 客户端往往在 `Stop` 之后才把摘要写进 `sessions.title`，所以结束帧要
                // 再刷一次标题：这是把「整段首条消息」换成真实会话名的最后机会。
                if refresh_title && !title.is_empty() {
                    emit(json!({"type":"meta","title":title}));
                }
                emit(json!({
                    "type":"end",
                    "status":if event=="Interrupt" {"aborted"} else {"done"}
                }));
            }
            "Notification" => {
                if !title.is_empty() {
                    emit(json!({"type":"meta","title":title}));
                }
                if confirmation_notification(p) {
                    // 去重：客户端一次授权会连发多帧确认类通知（首次询问、超时提醒、
                    // 重复提醒），每帧的 `ts` 都不同 ⇒ `notify:<ts>` 也不同 ⇒ 过去会在
                    // 悬浮窗里堆出好几张一模一样的「需要授权」卡片，托盘通知也会重复响。
                    // 同一会话已经有一张未决的确认类卡片时只刷新它的 `ts`，不新建 call，
                    // 也不再 emit 第二个 wait。
                    let open_notification = state["calls"].as_object().and_then(|calls| {
                        calls
                            .iter()
                            .find(|(_, c)| {
                                c["tool"] == json!("notification")
                                    && c["permission"] == true
                                    && c["resolved"] != true
                            })
                            .map(|(call, _)| call.clone())
                    });
                    if let Some(call) = open_notification {
                        if let Some(entry) = state["calls"][&call].as_object_mut() {
                            entry.insert("ts".into(), json!(ts));
                        }
                    } else {
                        let call = if id.is_empty() {
                            format!("notify:{ts}")
                        } else {
                            id.clone()
                        };
                        if state["calls"][&call]["resolved"] != true {
                            state["calls"][&call] = json!({
                                "tool":"notification",
                                "resolved":false,
                                "permission":true,
                                "ts":ts
                            });
                            emit(json!({
                                "type":"wait",
                                "callId":call,
                                "kind":"permission",
                                "graceMs":crate::hub::PERMISSION_GRACE_MS,
                                "tool":"notification",
                                "text":wait_text(p, "需要你授权")
                            }));
                        }
                    }
                } else {
                    emit(json!({"type":"activity"}));
                }
            }
            _ => {
                if !title.is_empty() {
                    emit(json!({"type":"meta","title":title}));
                }
            }
        }
        while state["calls"].as_object().unwrap().len() > 256 {
            let oldest = state["calls"]
                .as_object()
                .unwrap()
                .iter()
                .filter(|(_, v)| v["resolved"] == true)
                .min_by_key(|(_, v)| v["ts"].as_i64().unwrap_or(0))
                .map(|(k, _)| k.clone());
            if let Some(key) = oldest {
                state["calls"].as_object_mut().unwrap().remove(&key);
            } else {
                break;
            }
        }
        self.workbuddy_live.insert(sid, state);
        self.workbuddy_hook_count += 1;
        self.workbuddy_presence.note_hook();
        self.poll_workbuddy().ok();
        true
    }
}

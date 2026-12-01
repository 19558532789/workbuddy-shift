//! 分片 poll：把一轮采集切成「来源粒度」的步，让命令队列能插进来（R10-03）。
//!
//! # 为什么不是「把 poll 挪到独立线程」
//!
//! `Collector` 是 `&mut` 单所有者。挪线程就必须 `Mutex<Collector>`，命令仍然要等
//! poll 放开锁——锁竞争换个位置，问题一点没解，还多出一处可以死锁的地方。
//!
//! 这里改成**可步进序列**：一轮 = 4 个来源 + 自定义接入 + Codex 已读状态，共
//! [`POLL_STEPS`] 步。调用方（runtime 的 worker）每轮循环只推进一步，两步之间先取
//! 命令队列；单步超过预算就记一次「慢来源」并让出。`Collector` 的所有权没有变化。
//!
//! [`Collector::poll`] 保留为「一口气跑完整轮」的薄封装：测试与一次性调用方零改动，
//! 也保证「分片」与「整轮」永远走同一份实现（不会出现两套采集逻辑各自漂移）。

use super::stage::{PollStep, Stage, STEP_BUDGET};
use super::Collector;
use crate::settings;
use crate::text;
use serde_json::Value;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// 一轮分片的步数：来源数 + 「自定义接入」+ 「Codex 已读状态」。
const POLL_STEPS: usize = settings::SOURCES.len() + 2;

impl Collector {
    /// 推进**一个** poll 阶段就返回。
    ///
    /// 顺序与原 `poll()` 完全一致（来源按 [`settings::SOURCES`] 顺序，然后是
    /// `hub.ready` + 自定义接入，最后是 Codex 已读状态），所以跑满一圈得到的状态与
    /// [`Collector::poll`] 逐字段相同。
    pub fn poll_step(&mut self, budget: Duration) -> PollStep {
        if self.poll_cursor >= POLL_STEPS {
            self.poll_cursor = 0;
        }
        let index = self.poll_cursor;
        let stage = stage_at(index);
        self.stage.enter(stage);
        let started = Instant::now();
        match settings::SOURCES.get(index) {
            Some(source) => self.poll_source(source),
            None if index == settings::SOURCES.len() => {
                // 原 `poll()` 在来源循环之后、自定义接入之前置 ready。
                self.hub.ready = true;
                self.poll_custom();
            }
            None => self.poll_codex_read_state(),
        }
        let elapsed = started.elapsed();
        self.stage.clear();
        let slow = elapsed > budget;
        if slow {
            self.stage.note_slow(stage, elapsed);
        }
        let round_complete = index + 1 >= POLL_STEPS;
        self.poll_cursor = index + 1;
        PollStep {
            stage,
            elapsed,
            slow,
            round_complete,
        }
    }

    /// 跑完整轮。分片序列一口气跑完，语义与分片之前完全一致。
    pub fn poll(&mut self) {
        self.poll_cursor = 0;
        while !self.poll_step(STEP_BUDGET).round_complete {}
    }

    /// 放弃当前轮的剩余步骤，下一次 [`Collector::poll_step`] 从第一个来源重新开始。
    ///
    /// `settings_set` 会清掉被改动来源的偏移量与已建档会话，必须整轮重扫，否则
    /// 新配置要等当前轮的那些步跑完才生效。
    pub fn restart_poll_round(&mut self) {
        self.poll_cursor = POLL_STEPS;
    }

    /// 单个来源的一步：开关判定 + 采集 + 健康行。与原 `poll()` 的循环体一致。
    fn poll_source(&mut self, id: &str) {
        if self.settings["sources"][id]["enabled"] != true {
            self.hub.health(id, "disabled", "已关闭监听");
            return;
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

    /// Codex `viewedRoundId` 的观察与持久化。单独成步：它读的是客户端状态文件，
    /// 慢的时候会拖住后面的步骤。
    fn poll_codex_read_state(&mut self) {
        if self.settings["sources"]["codex"]["enabled"] != true {
            self.codex_read_state = Default::default();
            return;
        }
        let previous_viewed: HashMap<String, Value> = self
            .hub
            .sessions
            .iter()
            .filter(|(_, s)| s["source"] == "codex")
            .map(|(id, s)| (id.clone(), s["viewedRoundId"].clone()))
            .collect();
        let file = self.paths("codex")[0].join(".codex-global-state.json");
        self.codex_read_state
            .poll(&file, &mut self.hub, crate::now());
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
    }
}

/// 第 `index` 步对应的阶段（与 [`Collector::poll_step`] 的分派必须同步）。
fn stage_at(index: usize) -> Stage {
    match settings::SOURCES.get(index) {
        Some(source) => Stage::for_source(source),
        None if index == settings::SOURCES.len() => Stage::Custom,
        None => Stage::CodexReadState,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::{Path, PathBuf};

    #[test]
    fn a_round_visits_every_source_then_the_two_tail_steps() {
        let stages: Vec<Stage> = (0..POLL_STEPS).map(stage_at).collect();
        let expected: Vec<Stage> = settings::SOURCES
            .iter()
            .map(|source| Stage::for_source(source))
            .chain([Stage::Custom, Stage::CodexReadState])
            .collect();
        assert_eq!(stages, expected);
    }

    /// 沙箱 home：`settings::paths` 在 `path` 为空时把每个来源都解析到 home 下面，
    /// 所以这里不会碰到真实客户端数据（AGENTS.md 第 8 节）。
    fn sandbox(name: &str) -> PathBuf {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let home = std::env::temp_dir().join(format!(
            "companion-poll-{name}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        for dir in [".codex", ".workbuddy-ai", ".workbuddy", ".codebuddy"] {
            std::fs::create_dir_all(home.join(dir)).expect("创建沙箱来源目录");
        }
        home
    }

    /// 一份固定的 hub 内容：时间戳写死，不读 `now()`，两次采集才会逐字段可比。
    fn seed(home: &Path) -> Collector {
        let mut collector = Collector::new(home.to_path_buf()).expect("沙箱采集器");
        for event in [
            json!({"source":"workbuddy","sessionId":"s1","type":"start","roundId":"r1","ts":1_000_000,"cwd":"/p"}),
            json!({"source":"workbuddy","sessionId":"s1","type":"tokens","ts":1_001_000,"tokens":{"input":10,"output":5}}),
            json!({"source":"codex","sessionId":"c1","type":"start","roundId":"r2","ts":1_000_500,"cwd":"/q"}),
        ] {
            collector.hub.ingest(event);
        }
        collector
    }

    /// 去掉「两次采集不可能相同」的字段：快照时刻、各来源的检查时刻、会话已运行时长。
    ///
    /// 其余字段必须逐字段相等——这条断言防的是「分片」与「整轮」长出两套采集
    /// 逻辑各自漂移（例如某个来源只在整轮里置 ready，或者收尾步顺序反了）。
    fn comparable(snapshot: &Value) -> Value {
        let mut value = snapshot.clone();
        value["ts"] = Value::Null;
        if let Some(sources) = value["sources"].as_object_mut() {
            for row in sources.values_mut() {
                row["checkedAt"] = Value::Null;
            }
        }
        if let Some(sessions) = value["sessions"].as_array_mut() {
            for session in sessions {
                // `elapsed` = 现在 - startedAt，两次采集必然差几毫秒。
                session["elapsed"] = Value::Null;
            }
        }
        value
    }

    #[test]
    fn a_full_round_of_steps_matches_one_whole_poll() {
        let home = sandbox("equivalence");
        // 两份采集器都在任何 poll 之前建好：之后谁写盘都不影响对方的起点。
        let mut whole = seed(&home);
        let mut sharded = seed(&home);
        whole.poll();
        let mut steps = 0;
        loop {
            steps += 1;
            assert!(steps <= 32, "一轮分片步数不应无限增长");
            if sharded.poll_step(STEP_BUDGET).round_complete {
                break;
            }
        }
        assert_eq!(steps, settings::SOURCES.len() + 2);
        assert_eq!(
            comparable(&whole.hub.snapshot()),
            comparable(&sharded.hub.snapshot()),
            "分片一轮与整轮必须产出同一份状态"
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_finished_round_starts_over_from_the_first_source() {
        let home = sandbox("restart");
        let mut collector = seed(&home);
        for _ in 0..POLL_STEPS {
            collector.poll_step(STEP_BUDGET);
        }
        assert_eq!(
            collector.poll_step(STEP_BUDGET).stage,
            Stage::for_source(settings::SOURCES[0])
        );
        // `settings_set` 后的重扫：丢掉本轮的剩余步，下一步仍然从第一个来源开始。
        collector.restart_poll_round();
        assert_eq!(
            collector.poll_step(STEP_BUDGET).stage,
            Stage::for_source(settings::SOURCES[0])
        );
        let _ = std::fs::remove_dir_all(&home);
    }
}

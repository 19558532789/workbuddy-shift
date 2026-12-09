//! ISS-06 运行标记（崩溃窗口取证）：操作进行中持久记录 + 启动横幅数据结构。
//!
//! - [`begin`]：操作开始时原子写入 `runtime/active-operation.json`；
//! - [`finish`]：正常结束时删除标记；
//! - [`take_unclean`]：启动时读取标记，存在即视为上次异常退出，返回操作名 /
//!   开始时间 / 建议下一步；读取后消费（删除）标记，避免下次重启重复展示旧横幅。
//!
//! # 路径与沙箱
//!
//! 路径为 `<store_dir>/runtime/active-operation.json`，`store_dir` 由
//! [`crate::modules::config::store_dir()`] 解析（认 `WB_SHIFT_HOME` 沙箱，不硬编码
//! `%USERPROFILE%`）。所有写读函数都接受 `home: Option<&Path>` 显式路径参数：单测注入
//! 临时目录，不读写真实 store。
//!
//! # 并发口径
//!
//! 进程内串行由一把 [`Mutex<()>`] 守卫（`recover` 语义：串行化守卫，中毒可恢复）；
//! 跨进程场景下同一时刻只有一个宿主实例在跑，标记文件本身的存在性即崩溃判定依据。

mod text;

#[cfg(test)]
mod tests;

pub use text::*;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::modules::config::{atomic_write, now_ms, store_dir, store_dir_at};
use crate::modules::locks::recover;

/// 标记文件名（`runtime/` 目录下）。
pub const MARKER_FILE_NAME: &str = "active-operation.json";
const RUNTIME_DIR_NAME: &str = "runtime";

static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// 正在执行的操作记录（落盘 JSON，camelCase 键）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ActiveOperation {
    /// 操作名（如「复制会话」「同步会话」「切换账号」）。
    pub operation: String,
    /// 账号匿名标识（不含令牌）；无账号上下文时为 `None`。
    pub account_ref: Option<String>,
    /// 涉及的会话 id 列表。
    pub session_ids: Vec<String>,
    /// 开始时间（毫秒，[`now_ms`] 口径）。
    pub started_at: i64,
    /// 构建指纹（版本 / 构建标识）；缺失时为 `None`。
    pub build_fingerprint: Option<String>,
}

/// 启动横幅建议的下一步动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkerNextStep {
    /// 查看日志 / 诊断信息。
    ViewLogs,
    /// 重试上次未完成的操作。
    RetryOperation,
}

/// 上次异常退出的可读结果（启动横幅数据源）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UncleanExit {
    /// 上次正在执行的操作名；标记损坏无法解析时为「未知操作」。
    pub operation: String,
    /// 开始时间（毫秒）；标记损坏时为 `0`。
    pub started_at: i64,
    /// 首要建议动作。
    pub suggestion: MarkerNextStep,
}

impl UncleanExit {
    /// 横幅可提供的两个下一步动作：查看日志 / 重试操作。
    pub fn next_steps() -> [MarkerNextStep; 2] {
        [MarkerNextStep::ViewLogs, MarkerNextStep::RetryOperation]
    }
}

/// 标记文件路径（显式家目录，单测注入用）。
pub fn marker_file_at(home: &Path) -> PathBuf {
    store_dir_at(home)
        .join(RUNTIME_DIR_NAME)
        .join(MARKER_FILE_NAME)
}

fn resolve(home: Option<&Path>) -> PathBuf {
    match home {
        Some(home) => marker_file_at(home),
        None => store_dir().join(RUNTIME_DIR_NAME).join(MARKER_FILE_NAME),
    }
}

/// 标记文件路径（默认 store 目录，认沙箱）。
pub fn marker_file() -> PathBuf {
    resolve(None)
}

/// 操作开始：原子写入运行标记。
///
/// `operation` / `account_ref` / `session_ids` / `build_fingerprint` 由调用方提供；
/// `started_at` 由本函数打时间戳。
pub fn begin(
    operation: &str,
    account_ref: Option<&str>,
    session_ids: &[String],
    build_fingerprint: Option<&str>,
    home: Option<&Path>,
) -> Result<(), String> {
    let _guard = recover(&WRITE_LOCK);
    let marker = ActiveOperation {
        operation: operation.to_string(),
        account_ref: account_ref.map(str::to_string),
        session_ids: session_ids.to_vec(),
        started_at: now_ms(),
        build_fingerprint: build_fingerprint.map(str::to_string),
    };

    let path = resolve(home);
    let dir = path
        .parent()
        .ok_or_else(|| "运行标记目录无效".to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| format!("创建运行目录失败：{e}"))?;
    let text =
        serde_json::to_string_pretty(&marker).map_err(|e| format!("序列化运行标记失败：{e}"))?;
    atomic_write(&path, &text).map_err(|e| format!("写入运行标记失败：{e}"))
}

/// 操作正常结束：删除标记。标记不存在时按成功处理（幂等）。
pub fn finish(home: Option<&Path>) -> Result<(), String> {
    let _guard = recover(&WRITE_LOCK);
    let path = resolve(home);
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| format!("删除运行标记失败：{e}"))?;
    }
    Ok(())
}

/// 启动时读取并消费异常退出标记。
///
/// - 标记不存在 → `Ok(None)`；
/// - 标记存在且可解析 → `Ok(Some(UncleanExit))`，操作名 / 开始时间 / 建议下一步；
/// - 标记存在但损坏 → 按「未知操作」兜底，不抛错。
///
/// 无论解析成功与否，读取后都删除标记：崩溃窗口只提示一次。
pub fn take_unclean(home: Option<&Path>) -> Result<Option<UncleanExit>, String> {
    let _guard = recover(&WRITE_LOCK);
    let path = resolve(home);
    if !path.exists() {
        return Ok(None);
    }

    let text = std::fs::read_to_string(&path).map_err(|e| format!("读取运行标记失败：{e}"))?;
    let parsed: Result<ActiveOperation, _> = serde_json::from_str(&text);
    // 读完即消费：损坏的标记也删掉，避免下次重启重复展示旧横幅。
    let _ = std::fs::remove_file(&path);

    let operation = match parsed {
        Ok(op) => op,
        Err(_) => {
            return Ok(Some(UncleanExit {
                operation: "未知操作".to_string(),
                started_at: 0,
                suggestion: MarkerNextStep::ViewLogs,
            }));
        }
    };

    Ok(Some(UncleanExit {
        operation: operation.operation,
        started_at: operation.started_at,
        suggestion: MarkerNextStep::RetryOperation,
    }))
}

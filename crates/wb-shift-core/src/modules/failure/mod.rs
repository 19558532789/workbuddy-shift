//! ISS-05 失败契约映射层：把既有 `Err(String)` 映射为稳定的 `{ code, message, hint, detail }`。
//!
//! 本轮只做**纯映射**（不接线）：两个宿主与前端的错误信封改造由后续批次接入。
//!
//! # 契约
//!
//! - `code`：稳定、非空，形如 `SHIFT-<模块>-<原因>`；同一段失败重复调用映射结果不变。
//! - `message`：保留既有 `Err(String)` 原文；四段式改写只对阻断类 / 跳过类 / 本清单登记条目，
//!   未登记条目走兜底（兜底同样保留原文，不得丢原文）。
//! - `hint`：下一步可执行动作 + 界面入口路径；确实没有可执行动作时才允许为空，此时
//!   `detail` 必须说明原因。
//! - `detail`：操作 id、账号匿名标识、关键数字（不含令牌）；映射层不掌握这些上下文时为 `None`。
//!
//! # 边界
//!
//! 本模块不做 IO、不加锁、不读配置；分类只依赖原始错误字符串。接线时宿主在返回信封里
//! 把 `message` 放进既有 `error` 字段（语义不变），`code` / `hint` 增量下发。

mod fallback;
mod mapping;

#[cfg(test)]
mod tests;

/// 失败严重度。
///
/// - [`FailureSeverity::Blocking`]：操作被阻断，需要用户在对话框内决策（toast 会自动消失，
///   阻断类必须用对话框）；
/// - [`FailureSeverity::Skipped`]：部分失败 / 跳过，需要告知影响与是否可重试；
/// - [`FailureSeverity::Background`]：后台类提示，留日志、可在诊断里查到。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureSeverity {
    Blocking,
    Skipped,
    Background,
}

/// 结构化失败信息（ISS-05 失败契约）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailureInfo {
    code: String,
    message: String,
    hint: Option<String>,
    detail: Option<String>,
    severity: FailureSeverity,
}

impl FailureInfo {
    fn new(
        code: &str,
        severity: FailureSeverity,
        message: String,
        hint: Option<&str>,
        detail: Option<&str>,
    ) -> Self {
        Self {
            code: code.to_string(),
            message,
            hint: hint.map(str::to_string),
            detail: detail.map(str::to_string),
            severity,
        }
    }

    /// 稳定错误码（非空，形如 `SHIFT-<模块>-<原因>`）。
    pub fn code(&self) -> &str {
        &self.code
    }

    /// 既有 `Err(String)` 原文。
    pub fn message(&self) -> &str {
        &self.message
    }

    /// 下一步可执行动作 + 界面入口路径；无可执行动作时为 `None`（此时 `detail` 说明原因）。
    pub fn hint(&self) -> Option<&str> {
        self.hint.as_deref()
    }

    /// 操作 id、账号匿名标识、关键数字（不含令牌）；映射层不掌握上下文时为 `None`。
    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    /// 严重度。
    pub fn severity(&self) -> FailureSeverity {
        self.severity
    }

    /// 是否阻断类：宿主据此决定 toast / 对话框。
    pub fn is_blocking(&self) -> bool {
        self.severity == FailureSeverity::Blocking
    }
}

/// 一条登记过的映射条目。
pub(super) struct Entry {
    code: &'static str,
    severity: FailureSeverity,
    needles: &'static [&'static str],
    hint: Option<&'static str>,
}

impl Entry {
    /// 若原始文案命中任一关键词，返回结构化失败信息；未命中返回 `None`。
    fn match_raw(&self, raw: &str) -> Option<FailureInfo> {
        self.needles
            .iter()
            .any(|needle| raw.contains(needle))
            .then(|| FailureInfo::new(self.code, self.severity, raw.to_string(), self.hint, None))
    }
}

/// 纯函数入口：把原始错误字符串分类为 [`FailureInfo`]。
///
/// 未登记的字符串走兜底：`code = SHIFT-UNKNOWN`，`message` 保留原文，`hint` 指向
/// 「复制诊断信息」入口。
pub fn classify(raw: &str) -> FailureInfo {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return fallback::unknown_failure("（空错误消息）");
    }

    let mapped = [
        mapping::session::entries(),
        mapping::copy::entries(),
        mapping::sync::entries(),
        mapping::switch::entries(),
        mapping::refresh::entries(),
        mapping::process::entries(),
    ]
    .iter()
    .flat_map(|entries| entries.iter())
    .find_map(|entry| entry.match_raw(trimmed));

    mapped.unwrap_or_else(|| fallback::unknown_failure(trimmed))
}

/// 阻断类判定：按错误码查询（不依赖界面文案）。
///
/// 未知错误码一律按「非阻断」处理：兜底类走 toast + 展开诊断，不会误弹对话框。
pub fn is_blocking(code: &str) -> bool {
    let known = [
        mapping::session::entries(),
        mapping::copy::entries(),
        mapping::sync::entries(),
        mapping::switch::entries(),
        mapping::refresh::entries(),
        mapping::process::entries(),
    ]
    .iter()
    .flat_map(|entries| entries.iter())
    .find(|entry| entry.code == code);

    matches!(known, Some(entry) if entry.severity == FailureSeverity::Blocking)
}

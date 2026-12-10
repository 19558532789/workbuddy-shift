//! ≥64MB 会话复制的流式两遍写入（ISS-01 / Q1）。
//!
//! 内存目标：O(一行) + 摘要向量，不把 GB 级正文读进内存。
//!
//! 两遍顺序（硬约束，不得调换）：
//! 1. 第一遍 [`inspect_stream_source`]：逐行校验合法性，定位最后一条 assistant 消息行；
//! 2. 第二遍重新打开源文件，逐行做 id 精确等值改写（[`rewrite_ids_in_line`]，不是整串
//!    replace），对末条 assistant 行做 `incomplete` 归一，边写边累加摘要，落到同目录
//!    `*.tmp-<uuid>`；
//! 3. 调用方把期望摘要先落盘（`save_operation`），再由 [`finalize_stream_tmp`] 把 tmp
//!    改名成最终正文，并用 [`read_content_digests`] 做写后校验（不整份读回）。
//!
//! 中途失败的 `*.tmp-<uuid>` **在本函数返回错误前删除**；调用方在 `save_operation` /
//! 改名失败时也必须删除（见 `plan_execute::copy_body`）。进程被强杀这类没有错误返回的
//! 场景无法在此收尾，残留文件由维护入口按「严格文件名 + 24 小时」条件清理。

use super::*;
use crate::modules::rewrite::rewrite_ids_in_line;
use std::io::{BufRead, Write};

/// 源正文是否走流式大文件路径（与 [`session_link::read_content_digests`] 同一阈值与开关口径）。
pub(in crate::modules::session) fn is_large_source(path: &Path) -> bool {
    session_link::is_streamed_large(path)
}

/// 临时文件的「失败即删」守卫：任何提前返回（`?` / 显式 `Err`）都会删掉半成品。
///
/// 成功路径必须调用 [`TmpFileGuard::disarm`]，把文件交给后续的 `rename`。
struct TmpFileGuard {
    path: PathBuf,
    armed: bool,
}

impl TmpFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TmpFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// 第一遍校验 + 第二遍写临时文件并累加摘要。返回临时文件路径与待写入正文的摘要/时间戳。
///
/// 写入的临时文件与目标正文同目录；调用方负责在 `save_operation(expected_digest)` 之后
/// 调 [`finalize_stream_tmp`] 改名落盘。
pub(in crate::modules::session) fn prepare_stream_tmp(
    source_path: &Path,
    source_paths: &SessionPaths,
    target_paths: &SessionPaths,
    old_id: &str,
    new_id: &str,
    normalize_stamp: &str,
) -> Result<(PathBuf, CopyBody), String> {
    let meta = session_link::inspect_stream_source(source_path)?;

    let dest = target_body_path(source_path, source_paths, target_paths, new_id);
    let parent = dest
        .parent()
        .ok_or_else(|| "目标工作区目录缺失，无法创建临时文件".to_string())?;
    std::fs::create_dir_all(parent).map_err(|error| format!("目标工作区目录创建失败：{error}"))?;
    let tmp_path = parent.join(format!("{new_id}.tmp-{}", uuid::Uuid::new_v4().simple()));

    let file =
        std::fs::File::open(source_path).map_err(|error| format!("内容读取失败：{error}"))?;
    let mut reader = std::io::BufReader::new(file);
    let mut tmp = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&tmp_path)
        .map_err(|error| format!("临时文件创建失败：{error}"))?;
    // 从这里开始，任何提前返回都会删掉半成品（成功路径在返回前 disarm）。
    let mut guard = TmpFileGuard::new(tmp_path.clone());

    let mut accumulator = session_link::StreamAccumulator::new();
    let mut buf: Vec<u8> = Vec::new();
    let mut index = 0usize;
    loop {
        buf.clear();
        let read = reader
            .read_until(b'\n', &mut buf)
            .map_err(|error| format!("内容读取失败：{error}"))?;
        if read == 0 {
            break;
        }
        let mut line_bytes = buf.as_slice();
        let ends_crlf = line_bytes.ends_with(b"\r\n");
        if ends_crlf {
            line_bytes = &line_bytes[..line_bytes.len() - 2];
        } else if line_bytes.ends_with(b"\n") {
            line_bytes = &line_bytes[..line_bytes.len() - 1];
        }
        let line = std::str::from_utf8(line_bytes)
            .map_err(|_| format!("第 {} 行不是合法 UTF-8，内容可能不完整", index + 1))?;

        let mut written = rewrite_ids_in_line(line, old_id, new_id);
        if Some(index) == meta.last_assistant_line {
            if let Some(patched) = session_link::normalize_line_incomplete(
                &written,
                normalize_stamp,
                NORMALIZE_REASON_COPY,
            ) {
                written = patched;
            }
        }

        let facts =
            session_link::stream_line_facts(&[(index, written.as_str(), false)], new_id, &[])?;
        for fact in facts {
            accumulator.push(fact);
        }

        tmp.write_all(written.as_bytes())
            .map_err(|error| format!("临时文件写入失败：{error}"))?;
        if ends_crlf {
            tmp.write_all(b"\r\n")
                .map_err(|error| format!("临时文件写入失败：{error}"))?;
        } else if buf.last() == Some(&b'\n') {
            tmp.write_all(b"\n")
                .map_err(|error| format!("临时文件写入失败：{error}"))?;
        }
        index += 1;
    }

    let (normalized, latest_at) = accumulator
        .finish()
        .map_err(|reason| format!("复制后的内容无法校验（{reason}），未复制"))?;
    if normalized.record_count != meta.record_count {
        return Err("复制后的内容行数与源正文不一致，未复制".to_string());
    }
    guard.disarm();
    Ok((
        tmp_path,
        CopyBody {
            text: String::new(),
            normalized,
            latest_at,
        },
    ))
}

/// 摘要已落盘后：把临时文件改名成最终正文，再用摘要做写后校验。
///
/// 改名前目标正文必须不存在（与小文件路径同口径，避免覆盖既有副本）。
pub(in crate::modules::session) fn finalize_stream_tmp(
    tmp_path: &Path,
    body: &CopyBody,
    source_path: &Path,
    source_paths: &SessionPaths,
    target_paths: &SessionPaths,
    new_id: &str,
) -> Result<PathBuf, String> {
    let dest = target_body_path(source_path, source_paths, target_paths, new_id);
    if dest.exists() {
        // 清理已经写好的临时文件：它没有被登记成业务产物。
        let _ = std::fs::remove_file(tmp_path);
        return Err("目标内容已存在同名文件，已停止复制".to_string());
    }
    std::fs::rename(tmp_path, &dest).map_err(|error| format!("复制后的内容保存失败：{error}"))?;
    match session_link::read_content_digests(&dest, new_id) {
        ContentState::Ready(read_back)
            if read_back.normalized.total_digest == body.normalized.total_digest =>
        {
            Ok(dest)
        }
        ContentState::Ready(_) => Err("复制后的内容保存后校验不一致，未按成功处理".to_string()),
        ContentState::Missing => Err("复制后的内容保存后不存在，未按成功处理".to_string()),
        ContentState::Unavailable(reason) => Err(format!("复制后的内容保存后无法确认：{reason}")),
    }
}

#[cfg(test)]
mod tmp_guard_tests {
    use super::*;

    /// 失败路径（未 disarm）必须删文件；成功路径（disarm）必须保留，交给 rename。
    #[test]
    fn guard_removes_file_unless_disarmed() {
        let dir = std::env::temp_dir().join(format!("wb-shift-tmp-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("建临时目录");
        let removed = dir.join("a.tmp-0123456789abcdef0123456789abcdef");
        let kept = dir.join("b.tmp-0123456789abcdef0123456789abcdef");
        std::fs::write(&removed, b"x").expect("写夹具");
        std::fs::write(&kept, b"x").expect("写夹具");

        {
            let _guard = TmpFileGuard::new(removed.clone());
        }
        {
            let mut guard = TmpFileGuard::new(kept.clone());
            guard.disarm();
        }

        assert!(!removed.exists(), "提前返回必须删掉半成品");
        assert!(kept.exists(), "成功路径必须保留临时文件供 rename");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

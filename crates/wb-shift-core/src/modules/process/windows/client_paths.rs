//! 客户端安装位置的**解析链**与「保存后立即生效」（issue #74 / T12）。
//!
//! 解析优先级（四类客户端共用同一份顺序，实现见 [`resolve_slot`]）：
//!
//! ```text
//! 手动（通过校验） → 进程 → 缓存 → 注册表 → 快捷方式 → 扫描
//! ```
//!
//! 手动值失效（文件被删 / 改名 / 变成目录）时**静默**回退到自动探测，并把
//! `manualState = "stale"` 回给设置页标黄——它绝不阻断账号页、切号、打开客户端的任何
//! 流程：「客户端被卸载了」是常态，不是错误。
//!
//! ## 为什么 IDE 两档位也在这里解析
//!
//! CodeBuddy IDE（国际版 / 国内版）的自动探测链写在它们自己的模块里
//! （`codebuddy_ide` / `codebuddy_cn_ide`，各自已有「进程 → 缓存 → 注册表 → 扫描」）。
//! 这里**只调用**它们，不复制那份逻辑（复制必然漂移）。手动值对它们生效的方式是
//! 写进同一个应用路径缓存文件（`codebuddy_ide_app.json` / `codebuddy_cn_app.json`），
//! 这两个文件正是它们解析链的「缓存」一级：因此「保存后立即生效」对手动路径成立，
//! 而客户端已运行时仍以**正在运行的进程路径**为准（那就是用户眼前那个程序）。

use super::registry::ClientPathSource;
use crate::modules::config::{
    clear_codebuddy_cn_app_cache, clear_codebuddy_ide_app_cache, load_client_paths,
    mutable_client_path, save_client_path, save_codebuddy_cn_app_cache,
    save_codebuddy_ide_app_cache, validate_client_path, ClientPathVerdict, ClientSlot,
};
use crate::modules::variant::WbVariant;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// 手动值失效时的提示（设置页黄条；**唯一**文案来源）。
pub const MANUAL_STALE_MESSAGE: &str = "上次指定的路径已不存在，当前使用自动检测";
/// 手动值存在但形态不对（不是 exe / 不是绝对路径）时的提示。
pub const MANUAL_UNUSABLE_MESSAGE: &str = "上次指定的路径不可用，当前使用自动检测";

/// 单档位的解析结果。
struct ResolvedSlot {
    path: Option<PathBuf>,
    source: Option<ClientPathSource>,
}

/// 按优先级为某个 slot 解析安装位置。
fn resolve_slot(slot: ClientSlot, manual: Option<&Path>) -> ResolvedSlot {
    if let Some(path) = manual {
        // 调用方已保证 manual 通过校验（`Ok`）：手动值优先，命中即返回。
        return ResolvedSlot {
            path: Some(path.to_path_buf()),
            source: Some(ClientPathSource::Manual),
        };
    }
    match slot.workbuddy_variant() {
        Some(variant) => workbuddy_auto(variant),
        None => ide_auto(slot),
    }
}

/// WorkBuddy 两档位的自动探测（Windows 走完整五级链；其它平台交给各自模块）。
fn workbuddy_auto(variant: WbVariant) -> ResolvedSlot {
    #[cfg(target_os = "windows")]
    {
        return match super::registry::windows_workbuddy_exe_path_with_source(variant) {
            Some((path, source)) => ResolvedSlot {
                path: Some(path),
                source: Some(source),
            },
            None => ResolvedSlot {
                path: None,
                source: None,
            },
        };
    }
    #[cfg(not(target_os = "windows"))]
    {
        let path = crate::modules::auth_file::workbuddy_app_path(variant);
        let exists = path.is_file() || path.is_dir();
        ResolvedSlot {
            path: exists.then_some(path),
            source: exists.then_some(ClientPathSource::Auto),
        }
    }
}

/// IDE 两档位的自动探测：直接复用它们自己的解析链（进程 → 缓存 → 注册表 → 扫描）。
fn ide_auto(slot: ClientSlot) -> ResolvedSlot {
    let path = match slot {
        ClientSlot::CodebuddyIde => crate::modules::codebuddy_ide::codebuddy_ide_app_path(),
        ClientSlot::CodebuddyIdeCn => crate::modules::codebuddy_cn_ide::codebuddy_cn_app_path(),
        // WorkBuddy 两档位不走这里（`resolve_slot` 已按档位分流）。
        _ => None,
    };
    ResolvedSlot {
        path: path.clone(),
        source: path.map(|_| ClientPathSource::Auto),
    }
}

/// 手动值的展示状态：未设置 / 可用 / 失效（失效时带提示文案）。
fn manual_state(slot: ClientSlot, manual: Option<&Path>) -> (&'static str, Option<String>) {
    let Some(path) = manual else {
        return ("unset", None);
    };
    match validate_client_path(slot, path) {
        ClientPathVerdict::Ok => ("ok", None),
        ClientPathVerdict::NotFound | ClientPathVerdict::NotAFile => {
            ("stale", Some(MANUAL_STALE_MESSAGE.to_string()))
        }
        _ => ("stale", Some(MANUAL_UNUSABLE_MESSAGE.to_string())),
    }
}

/// 四类客户端的完整视图：手动值、手动状态、当前实际解析结果与来源。
///
/// 形状是**前端契约**（`src/lib/types/client-paths.ts` 与之逐字对应）：
/// ```json
/// { "slots": [ { "slot": "workbuddyCn", "label": "...", "expectedNames": ["WorkBuddy.exe"],
///   "manualPath": null, "manualState": "unset", "manualMessage": null,
///   "resolvedPath": "C:\\...", "resolvedSource": "registry" } ] }
/// ```
pub fn client_paths_overview() -> Value {
    let stored = load_client_paths();
    let mut slots: Vec<Value> = Vec::new();
    for slot in ClientSlot::ALL {
        let manual = mutable_client_path(&stored, slot);
        let (state, message) = manual_state(slot, manual.as_deref());
        // 只有通过校验的手动值才进解析链；失效值在这里被丢掉，于是自动探测接手。
        let usable_manual = manual
            .as_deref()
            .filter(|path| validate_client_path(slot, path) == ClientPathVerdict::Ok);
        let resolved = resolve_slot(slot, usable_manual);
        slots.push(json!({
            "slot": slot.key(),
            "label": slot.label(),
            "expectedNames": slot.accepted_exe_names(),
            "manualPath": manual.map(|path| path.to_string_lossy().to_string()),
            "manualState": state,
            "manualMessage": message,
            "resolvedPath": resolved.path.map(|path| path.to_string_lossy().to_string()),
            "resolvedSource": resolved.source.map(ClientPathSource::code),
        }));
    }
    json!({ "slots": slots })
}

/// 手动值写盘后，把 IDE 两档位同步进它们自己的应用路径缓存（立即生效的唯一手段）。
fn mirror_to_client_cache(slot: ClientSlot, path: Option<&Path>) {
    match slot {
        ClientSlot::CodebuddyIde => match path {
            Some(path) => {
                let _ = save_codebuddy_ide_app_cache(path);
            }
            None => clear_codebuddy_ide_app_cache(),
        },
        ClientSlot::CodebuddyIdeCn => match path {
            Some(path) => {
                let _ = save_codebuddy_cn_app_cache(path);
            }
            None => clear_codebuddy_cn_app_cache(),
        },
        // WorkBuddy 两档位由 `windows_workbuddy_exe_path_with_source` 直接读手动值，
        // 不需要镜像（写缓存会把「手动」和「自动探测到的」混成一条，无法再区分来源）。
        _ => {}
    }
}

/// 保存一个手动路径。
///
/// 返回体（前端按 `saved` / `needsConfirm` 分支）：
/// - `{"saved": true, ...}`：已写盘并立即生效；
/// - `{"saved": false, "needsConfirm": true, "message": "文件名不像 …，仍要使用吗？"}`：
///   文件名不匹配，**没有写盘**，用户确认后带 `force = true` 再来一次；
/// - 硬错误（相对路径 / 不存在 / 是目录）返回 `Err(中文说明)`，由宿主变成 400 / 字符串错误。
pub fn set_client_path(slot: ClientSlot, path: &str, force: bool) -> Result<Value, String> {
    let raw = path.trim().trim_matches('"').trim();
    if raw.is_empty() {
        return Err(format!("请填写 {} 的安装位置", slot.label()));
    }
    let target = Path::new(raw);
    let verdict = validate_client_path(slot, target);
    if verdict == ClientPathVerdict::NameMismatch && !force {
        return Ok(json!({
            "saved": false,
            "needsConfirm": true,
            "slot": slot.key(),
            "verdict": verdict.code(),
            "message": verdict.message(slot, target),
        }));
    }
    if !verdict.writable() {
        return Err(verdict.message(slot, target));
    }
    save_client_path(slot, Some(target)).map_err(|error| format!("保存客户端路径失败: {error}"))?;
    mirror_to_client_cache(slot, Some(target));
    Ok(json!({
        "saved": true,
        "slot": slot.key(),
        "verdict": verdict.code(),
        "path": raw,
    }))
}

/// 恢复自动检测：删掉手动值（并清掉 IDE 侧镜像个缓存）。
pub fn reset_client_path(slot: ClientSlot) -> Result<Value, String> {
    save_client_path(slot, None).map_err(|error| format!("清除客户端路径失败: {error}"))?;
    mirror_to_client_cache(slot, None);
    Ok(json!({ "saved": true, "slot": slot.key(), "reset": true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_state_maps_verdicts_to_settings_badges() {
        // 未设置 → unset，没有提示。
        assert_eq!(manual_state(ClientSlot::WorkbuddyCn, None), ("unset", None));
        // 不存在 → stale + 黄条原话（验收要求逐字一致）。
        let missing = Path::new(r"D:\Gone\WorkBuddy.exe");
        assert_eq!(
            manual_state(ClientSlot::WorkbuddyCn, Some(missing)),
            ("stale", Some(MANUAL_STALE_MESSAGE.to_string()))
        );
        assert!(MANUAL_STALE_MESSAGE.contains("上次指定的路径已不存在"));
        assert!(MANUAL_STALE_MESSAGE.contains("当前使用自动检测"));
        // 相对路径 → 另一句（不是「已不存在」，路径可能真存在，只是不可用）。
        let relative = Path::new(r"Tools\WorkBuddy.exe");
        assert_eq!(
            manual_state(ClientSlot::WorkbuddyCn, Some(relative)),
            ("stale", Some(MANUAL_UNUSABLE_MESSAGE.to_string()))
        );
    }

    #[test]
    fn set_client_path_rejects_hard_errors_without_writing() {
        // 相对路径：直接报错（不会写盘，因此文件不存在也不影响结论）。
        let error = set_client_path(ClientSlot::WorkbuddyCn, r"Tools\WorkBuddy.exe", false)
            .expect_err("相对路径必须报错");
        assert!(error.contains("绝对路径"), "{error}");
        // 不存在的绝对路径。
        let error = set_client_path(ClientSlot::WorkbuddyCn, r"D:\Gone\WorkBuddy.exe", false)
            .expect_err("不存在的路径必须报错");
        assert!(error.contains("不存在"), "{error}");
        // 空串。
        assert!(set_client_path(ClientSlot::WorkbuddyCn, "   ", false).is_err());
    }

    #[test]
    fn name_mismatch_requires_confirmation_before_writing() {
        let dir = std::env::temp_dir().join(format!(
            "wb-shift-client-path-confirm-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|value| value.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let fake = dir.join("SomethingElse.exe");
        std::fs::write(&fake, b"fake exe").expect("write fake exe");

        let replied = set_client_path(ClientSlot::WorkbuddyCn, &fake.to_string_lossy(), false)
            .expect("文件名不像不是硬错");
        assert_eq!(replied["saved"], json!(false));
        assert_eq!(replied["needsConfirm"], json!(true));
        let message = replied["message"].as_str().unwrap_or_default();
        assert!(message.contains("仍要使用吗"), "{message}");
        assert!(message.contains("WorkBuddy.exe"), "{message}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn overview_shape_is_stable_and_covers_all_four_slots() {
        let overview = client_paths_overview();
        let slots = overview["slots"]
            .as_array()
            .expect("slots 必须是数组");
        assert_eq!(slots.len(), 4);
        assert_eq!(
            slots
                .iter()
                .map(|item| item["slot"].as_str().unwrap_or_default().to_string())
                .collect::<Vec<String>>(),
            vec![
                "workbuddyCn".to_string(),
                "workbuddyAi".to_string(),
                "codebuddyIde".to_string(),
                "codebuddyIdeCn".to_string(),
            ]
        );
        for item in slots {
            // 每行都必须带这些字段（前端逐字段渲染，缺一个就整行错位）。
            for key in [
                "slot",
                "label",
                "expectedNames",
                "manualPath",
                "manualState",
                "manualMessage",
                "resolvedPath",
                "resolvedSource",
            ] {
                assert!(item.get(key).is_some(), "缺少字段 {key}: {item}");
            }
            let state = item["manualState"].as_str().unwrap_or_default();
            assert!(matches!(state, "unset" | "ok" | "stale"), "{state}");
        }
    }
}

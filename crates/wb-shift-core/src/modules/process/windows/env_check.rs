//! 环境自检（ISS-09）：把「探测路径是否可用 / WebView2 数据目录是否可写 /
//! WebView2 子进程是否在跑 / WMI(PowerShell) 是否可用」汇合成结构化事实，
//! 供启动日志与诊断包消费。
//!
//! 每条事实独立探测：单项失败不阻断其它项，结论只进日志 / 诊断，不据此改业务行为。

use serde_json::{json, Value};

use super::toolhelp;
use crate::modules::config;

/// 汇总自检事实：`[{ probe, ok, detail }]`；非 Windows 返回空数组。
#[cfg(target_os = "windows")]
pub fn env_self_check() -> Value {
    let mut facts = Vec::new();

    // 1. Toolhelp32 快照（无 WMI 进程枚举主路径）。
    let snapshot = toolhelp::snapshot_process_rows();
    match &snapshot {
        Ok(rows) => facts.push(json!({
            "probe": "toolhelp-snapshot",
            "ok": true,
            "detail": format!("{} 个进程", rows.len()),
        })),
        Err(error) => facts.push(json!({
            "probe": "toolhelp-snapshot",
            "ok": false,
            "detail": error.to_string(),
        })),
    }

    // 2. WMI / PowerShell 可用性（旧 CIM 路径的兜底是否还在）。
    let powershell_ok = super::ps_output("$true", 5).is_some();
    facts.push(json!({
        "probe": "wmi-powershell",
        "ok": powershell_ok,
        "detail": if powershell_ok { "powershell 可执行" } else { "powershell 不可用 / 超时" },
    }));

    // 3. 完整映像路径查询（QueryFullProcessImageNameW）。
    let self_pid = std::process::id();
    let path_ok = toolhelp::full_process_image_path(self_pid).is_some();
    facts.push(json!({
        "probe": "image-path-query",
        "ok": path_ok,
        "detail": if path_ok { "可读取本进程映像路径" } else { "映像路径读取失败（权限受限）" },
    }));

    // 4. PEB 命令行读取（CLI 身份核实路径）。
    let cmdline = toolhelp::process_command_line(self_pid);
    facts.push(json!({
        "probe": "peb-command-line",
        "ok": cmdline.is_some(),
        "detail": match cmdline {
            Some(text) if text.is_empty() => "命令行为空",
            Some(_) => "命令行可读",
            None => "PEB 读取失败（32/64 位不匹配或权限不足）",
        },
    }));

    // 5. WebView2 用户数据目录（落本工具数据目录）可写性：建一个临时文件再删掉。
    let data_dir = config::store_dir();
    let writable = probe_dir_writable(&data_dir);
    facts.push(json!({
        "probe": "webview2-data-dir-writable",
        "ok": writable,
        "detail": data_dir.to_string_lossy().into_owned(),
    }));

    // 6. WebView2 子进程是否在跑（信息项：失败只说明渲染进程尚未起 / 已退出）。
    let webview2_running = snapshot
        .as_ref()
        .map(|rows| {
            rows.iter()
                .any(|row| row.name.eq_ignore_ascii_case("msedgewebview2.exe"))
        })
        .unwrap_or(false);
    facts.push(json!({
        "probe": "webview2-child-process",
        "ok": webview2_running,
        "detail": if webview2_running { "检测到 WebView2 子进程" } else { "未检测到 WebView2 子进程" },
    }));

    Value::Array(facts)
}

#[cfg(target_os = "windows")]
fn probe_dir_writable(dir: &std::path::Path) -> bool {
    let Ok(()) = std::fs::create_dir_all(dir) else {
        return false;
    };
    let probe = dir.join(".wb-shift-write-probe");
    match std::fs::write(&probe, b"") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// 非 Windows 占位：自检事实为空数组，宿主日志 / 诊断包照常下发。
#[cfg(not(target_os = "windows"))]
pub fn env_self_check() -> Value {
    Value::Array(Vec::new())
}

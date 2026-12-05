//! 总览页「最近一次手动 / 后台续期」（R14 T01）。
//!
//! # 为什么单独一个模块
//!
//! 数据来自 `refresh-audit.jsonl`（只有 500 行的环形日志），而聚合口径（按账号取
//! `trigger=manual|keepalive` 的最近一条）与「写审计」是两件事：写侧要求每条都落盘、
//! 读侧要求**绝不写盘**。放在 `refresh_audit` 里最容易发生的回归是「读的时候顺手把
//! 环形裁剪也跑一遍」，于是总览页每打开一次就把审计文件重写一次。
//!
//! # 只读
//!
//! 本模块只做 `fs::read_to_string`：不建目录、不碰 `locks/`、不写 `refresh-audit.jsonl`。
//! 与写侧并发时最多读到半行，半行解析失败按「跳过该行」处理，不影响其它行。
//!
//! # 缺失 / 损坏 / 裁剪的语义
//!
//! - 文件缺失、读失败、为空、**所有行都不可解析** → `{ accounts: [] }`：前端显示「无记录」，
//!   不得据此写「从未续期」；
//! - 文件可读但某账号没有记录 → 该账号仍在 `accounts` 里，两个字段为 `null`。这与
//!   「从未」在数据上无法区分（环形日志会裁掉旧行），所以前端只能显示「无记录」。

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

use crate::modules::account::{accounts_file_in, load_accounts_at};
use crate::modules::config::store_dir;
use crate::modules::refresh_audit::REFRESH_AUDIT_FILE_NAME;

/// 单账号的最近一次续期记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshActivityEntry {
    /// 审计行写入时刻（epoch 毫秒）。
    pub at: i64,
    /// 受控枚举原样透传（`refreshed` / `revoked` / `temporary` / `skipped_envelope` …）。
    pub outcome: String,
    /// 给用户看的原因；`refreshed` 为 `null`。
    pub reason: Option<String>,
}

/// 一个账号的手动 / 后台两条记录；`null` = 审计日志里查不到（含被环形裁剪）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshActivityAccount {
    pub account_id: String,
    pub last_manual: Option<RefreshActivityEntry>,
    pub last_auto: Option<RefreshActivityEntry>,
}

/// `get_refresh_activity` 的回包：账号顺序与账号库一致，便于前端按 id 索引。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshActivitySnapshot {
    pub accounts: Vec<RefreshActivityAccount>,
}

/// 只读聚合（生产入口）：命令名 = ROUTES key = `GET /api/refresh-activity`。
pub fn get_refresh_activity() -> RefreshActivitySnapshot {
    snapshot_at(&store_dir())
}

/// 可注入存储根的实现（单测用临时目录，绝不读真实账号库）。
pub(crate) fn snapshot_at(root: &Path) -> RefreshActivitySnapshot {
    let path = root.join(REFRESH_AUDIT_FILE_NAME);
    let Ok(text) = fs::read_to_string(&path) else {
        // 缺失与读失败都按「无法判断」处理：空数组，不报错。
        return RefreshActivitySnapshot::default();
    };
    if text.trim().is_empty() {
        return RefreshActivitySnapshot::default();
    }

    // 按审计里的账号序号（1-based）聚合。
    let mut latest: Vec<Option<Aggregate>> = Vec::new();
    let mut parsed_any = false;
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let Ok(row) = serde_json::from_str::<AuditRow>(line) else {
            // 半行 / 历史格式 / 损坏行：跳过这一行，不影响其它行。
            continue;
        };
        parsed_any = true;
        let Some(number) = row.account else {
            continue;
        };
        let Some(index) = number
            .checked_sub(1)
            .and_then(|index| usize::try_from(index).ok())
        else {
            continue;
        };
        if latest.len() <= index {
            latest.resize(index + 1, None);
        }
        let slot = &mut latest[index];
        let entry = RefreshActivityEntry {
            at: row.ts,
            reason: reason_for(&row.outcome, row.http_status),
            outcome: row.outcome,
        };
        let target = match row.trigger.as_str() {
            "manual" => &mut slot.get_or_insert_with(Aggregate::default).manual,
            "keepalive" => &mut slot.get_or_insert_with(Aggregate::default).auto,
            // 其它 trigger（credits / checkin / travel / rotate / verify）不属于本页口径。
            _ => continue,
        };
        // 同毫秒按「后写的行更新」：审计是追加写，后一行才代表最新一次。
        if target.as_ref().is_none_or(|current| entry.at >= current.at) {
            *target = Some(entry);
        }
    }
    if !parsed_any {
        // 整个文件都解析不出：按损坏处理，返回空数组而不是一串 null。
        return RefreshActivitySnapshot::default();
    }

    let accounts = load_accounts_at(&accounts_file_in(root));
    let accounts = accounts
        .iter()
        .filter_map(|account| {
            let id = account
                .get("id")
                .and_then(|value| value.as_str())?
                .to_string();
            Some((id, account))
        })
        .enumerate()
        .map(|(index, (account_id, _account))| {
            let aggregate = latest.get(index).cloned().flatten().unwrap_or_default();
            RefreshActivityAccount {
                account_id,
                last_manual: aggregate.manual,
                last_auto: aggregate.auto,
            }
        })
        .collect();
    RefreshActivitySnapshot { accounts }
}

/// 审计行里本模块关心的字段；其余字段（jti、elapsedMs、hop）不读。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AuditRow {
    ts: i64,
    account: Option<u32>,
    trigger: String,
    outcome: String,
    #[serde(default)]
    http_status: Option<u16>,
}

#[derive(Debug, Clone, Default)]
struct Aggregate {
    manual: Option<RefreshActivityEntry>,
    auto: Option<RefreshActivityEntry>,
}

/// 把受控枚举翻成用户能读的原因；成功不需要原因。
///
/// 未知取值不 panic、也不把英文枚举直接塞进 UI：统一「未知结果」，等前端按 `outcome`
/// 决定要不要显示原始码。
fn reason_for(outcome: &str, status: Option<u16>) -> Option<String> {
    let with_status = |prefix: &str| {
        Some(match status {
            Some(status) => format!("{prefix}（HTTP {status}）"),
            None => prefix.to_string(),
        })
    };
    match outcome {
        "refreshed" => None,
        "revoked" => Some("已吊销".to_string()),
        "temporary" => with_status("临时失败"),
        "persist_failed" => Some("写回账号库失败".to_string()),
        "skipped_lock" => Some("凭据写入锁占用".to_string()),
        "skipped_envelope" => Some("加密信封不改库".to_string()),
        "gateway_rejected" => with_status("网关拒绝"),
        _ => Some("未知结果".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;
    use std::path::PathBuf;

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "wb-shift-refresh-activity-{}-{name}",
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&root).expect("创建临时存储根");
        root
    }

    fn write_accounts(root: &Path, ids: &[&str]) {
        let accounts: Vec<_> = ids
            .iter()
            .enumerate()
            .map(|(index, id)| json!({"id": id, "uid": format!("uid-{index}"), "variant": "cn"}))
            .collect();
        fs::write(
            accounts_file_in(root),
            serde_json::to_string(&accounts).expect("序列化账号库"),
        )
        .expect("写账号库");
    }

    fn write_audit(root: &Path, lines: &[serde_json::Value]) {
        let text = lines
            .iter()
            .map(|line| serde_json::to_string(line).expect("序列化审计行"))
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(root.join(REFRESH_AUDIT_FILE_NAME), format!("{text}\n")).expect("写审计");
    }

    fn row(ts: i64, account: u32, trigger: &str, outcome: &str) -> serde_json::Value {
        json!({
            "ts": ts,
            "account": account,
            "trigger": trigger,
            "outcome": outcome,
            "httpStatus": null,
            "prevRtJti": null,
            "newRtJti": null,
            "elapsedMs": 12
        })
    }

    #[test]
    fn aggregates_latest_manual_and_keepalive_per_account() {
        let root = temp_root("aggregate");
        write_accounts(&root, &["acc-a", "acc-b"]);
        write_audit(
            &root,
            &[
                row(100, 1, "manual", "refreshed"),
                row(200, 1, "keepalive", "skipped_envelope"),
                row(300, 1, "manual", "revoked"),
                row(250, 2, "keepalive", "temporary"),
                // 其它 trigger 不参与本页口径。
                row(400, 1, "credits", "refreshed"),
                row(500, 2, "rotate", "refreshed"),
            ],
        );

        let snapshot = snapshot_at(&root);
        assert_eq!(snapshot.accounts.len(), 2);

        let first = &snapshot.accounts[0];
        assert_eq!(first.account_id, "acc-a");
        let manual = first.last_manual.as_ref().expect("手动记录");
        assert_eq!(manual.at, 300);
        assert_eq!(manual.outcome, "revoked");
        assert_eq!(manual.reason.as_deref(), Some("已吊销"));
        let auto = first.last_auto.as_ref().expect("后台记录");
        assert_eq!(auto.at, 200);
        assert_eq!(auto.outcome, "skipped_envelope");
        assert_eq!(auto.reason.as_deref(), Some("加密信封不改库"));

        let second = &snapshot.accounts[1];
        assert_eq!(second.account_id, "acc-b");
        assert!(second.last_manual.is_none());
        assert_eq!(
            second.last_auto.as_ref().map(|entry| entry.at),
            Some(250),
            "credits/rotate 行不得覆盖后台续期记录"
        );
    }

    #[test]
    fn missing_or_empty_audit_returns_empty_accounts() {
        let root = temp_root("missing");
        write_accounts(&root, &["acc-a"]);
        assert!(snapshot_at(&root).accounts.is_empty(), "缺失文件");

        fs::write(root.join(REFRESH_AUDIT_FILE_NAME), "\n\n").expect("写空审计");
        assert!(snapshot_at(&root).accounts.is_empty(), "空文件");
    }

    #[test]
    fn corrupt_audit_is_empty_but_partially_valid_lines_are_kept() {
        let root = temp_root("corrupt");
        write_accounts(&root, &["acc-a"]);
        fs::write(root.join(REFRESH_AUDIT_FILE_NAME), "not-json\n{\"ts\":1}\n")
            .expect("写损坏审计");
        assert!(
            snapshot_at(&root).accounts.is_empty(),
            "全部不可解析时按损坏处理"
        );

        write_audit(
            &root,
            &[row(10, 1, "manual", "refreshed"), json!({"ts": 11})],
        );
        let snapshot = snapshot_at(&root);
        assert_eq!(snapshot.accounts.len(), 1);
        assert_eq!(
            snapshot.accounts[0]
                .last_manual
                .as_ref()
                .map(|entry| entry.at),
            Some(10),
            "坏行被跳过，好行仍然生效"
        );
    }

    #[test]
    fn account_without_records_is_null_not_fabricated_never() {
        let root = temp_root("trimmed");
        write_accounts(&root, &["acc-a", "acc-b"]);
        // 环形日志只剩 B 的行：A 的记录已被裁掉，只能返回 null。
        write_audit(&root, &[row(900, 2, "manual", "refreshed")]);

        let snapshot = snapshot_at(&root);
        assert_eq!(snapshot.accounts.len(), 2);
        assert!(snapshot.accounts[0].last_manual.is_none());
        assert!(snapshot.accounts[0].last_auto.is_none());
        assert_eq!(
            snapshot.accounts[1]
                .last_manual
                .as_ref()
                .map(|entry| entry.at),
            Some(900)
        );
    }

    #[test]
    fn reading_does_not_touch_the_audit_file() {
        let root = temp_root("readonly");
        write_accounts(&root, &["acc-a"]);
        write_audit(&root, &[row(1, 1, "manual", "refreshed")]);
        let path = root.join(REFRESH_AUDIT_FILE_NAME);
        let before = fs::read(&path).expect("读前快照");
        let _ = snapshot_at(&root);
        let _ = snapshot_at(&root);
        assert_eq!(fs::read(&path).expect("读后快照"), before);
    }

    #[test]
    fn failure_reason_carries_the_http_status_from_camel_case_field() {
        let root = temp_root("http-status");
        write_accounts(&root, &["acc-a"]);
        let mut failing = row(1, 1, "keepalive", "temporary");
        failing["httpStatus"] = json!(503);
        write_audit(&root, &[failing]);
        let reason = snapshot_at(&root).accounts[0]
            .last_auto
            .as_ref()
            .and_then(|entry| entry.reason.clone())
            .expect("失败记录要有原因");
        assert_eq!(
            reason, "临时失败（HTTP 503）",
            "审计行的 httpStatus 必须被读进原因（camelCase）"
        );
    }

    #[test]
    fn unknown_outcome_gets_a_chinese_reason_without_english_leak() {
        let root = temp_root("unknown");
        write_accounts(&root, &["acc-a"]);
        write_audit(&root, &[row(1, 1, "manual", "brand_new_outcome")]);
        let reason = snapshot_at(&root).accounts[0]
            .last_manual
            .as_ref()
            .and_then(|entry| entry.reason.clone())
            .expect("未知结果也要有原因");
        assert_eq!(reason, "未知结果");
    }
}

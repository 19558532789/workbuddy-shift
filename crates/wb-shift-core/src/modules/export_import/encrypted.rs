//! 加密导出/导入的**文件桥接层**：口令策略 + 文件读写 + 复用既有 payload 与合并语义。
//!
//! `crypto.rs` 只做字节进/字节出的信封加解密（纯函数，不碰文件系统）；本模块把信封
//! 接到用户手上的文件上：
//!
//! - **导出**：账号记录 → 既有导出 payload（与 `export.rs` 同形的 JSON 数组）→
//!   `encrypt_export` → 原子写（临时文件 + rename，失败不留半截文件）；
//! - **导入**：读文件 → `decrypt_export` → 反序列化 → `merge_import_records`
//!   （合并语义、`uid` 去重、本地字段保留、缺 id 补齐全部沿用导入备份那条路径，
//!   本模块**不另造一套**）；
//! - **导入的三段**（T23）：`decrypt_backup_at`（阻塞：读文件 + 解密）→
//!   `probe_backup`（异步：逐账号一次只读探活）→ `merge_backup`（阻塞：读账号库 +
//!   合并 + 写回）。拆开是为了让宿主把 PBKDF2 放进阻塞线程池、把探活留在异步上下文，
//!   而不是为了让文件变短；`import_accounts_encrypted_at` 仍是"不探活"的旧入口；
//! - **不落盘的部分**（[`merge_encrypted_bytes`]）：错口令、坏文件必须能
//!   在"还没写账号库"的时候失败，测试也只能靠它证明这一点。
//!
//! ## 口令策略：至少 8 位
//!
//! 校验放在 core 而不是两个宿主里：桌面端与 WebUI 必须给同一句错误文案，否则
//! 同一个口令在两边一边能过一边不能过。8 位不是"强度足够"的承诺，而是堵住
//! "空口令 / 一位数"这种等于把凭据放明文的用法；真正的强度由 PBKDF2 600000 次
//! 迭代承担（见 `crypto.rs` 的 `PBKDF2_ITERATIONS`）。
//!
//! 口令只作为参数向下传：**不进日志、不进错误文案**。错误里只出现"至少 8 位"与
//! 当前长度（长度不是秘密），绝不回显口令本身。
//!
//! ## 体积上限：两个数不是同一个
//!
//! 明文 16 MiB 沿用 `export_file::MAX_EXPORT_BYTES`（由 `crypto` 侧的
//! `MAX_PLAINTEXT_BYTES` 引用）；加密后的信封上限是 24 MiB
//! （`crypto::MAX_ENCRYPTED_BYTES`，base64 膨胀 4/3 后留余量）。读文件时必须用**后者**
//! 先按字节数拒绝，不能把 24 MiB 的信封当成 16 MiB 的明文上限去判。

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::crypto::{decrypt_export, encrypt_export, MAX_ENCRYPTED_BYTES};
use super::export::validate_export_path;
use super::import::{merge_import_records, parse_accounts_json, probe_records};
use super::ImportResult;
use crate::modules::account;
use crate::modules::auth_file;
use crate::modules::config::atomic_write_bytes;

/// 加密导出/导入的最短口令长度（按**字符**计，不按字节：中文口令两位也算两位）。
///
/// 前端 `src/lib/encrypted-backup.ts` 的同名常量必须与它一致；改这里要同步改那边，
/// 否则会出现"界面上能点、后端拒绝"或反过来的裂缝。
pub const MIN_PASSWORD_LEN: usize = 8;

/// 口令策略校验：不足 [`MIN_PASSWORD_LEN`] 位直接拒绝。
///
/// 错误文案明确写出"至少 8 位"与当前长度，便于用户当场改；不含口令本身。
pub fn validate_password(password: &str) -> Result<(), String> {
    let length = password.chars().count();
    if length < MIN_PASSWORD_LEN {
        return Err(format!(
            "密码至少 {MIN_PASSWORD_LEN} 位（当前 {length} 位）"
        ));
    }
    Ok(())
}

/// 导出：把 `accounts` 加密写入 `path`。
///
/// - `accounts` 由调用方传入（宿主传 `account::load_accounts()`），便于单测注入夹具，
///   也让"导出全部账号"这件事在 core 里保持无状态；
/// - `created_at_ms` 同样由调用方注入（core 不读系统时间，测试才能固定信封内容）；
/// - 路径校验与明文导出一致：绝对路径 + `.json` 结尾（信封本身就是 JSON）；
/// - 目标文件已存在时**整体替换**（原子写 = 临时文件 + rename）。与"导出备份"覆盖同名
///   文件的行为一致，不做追加、不做二次确认——用户刚在保存对话框里选过这个路径。
pub fn export_accounts_encrypted_at(
    path: &str,
    password: &str,
    accounts: &[Value],
    created_at_ms: i64,
) -> Result<(), String> {
    validate_password(password)?;
    validate_export_path(path)?;
    if accounts.is_empty() {
        return Err("请先选择要导出的账号".to_string());
    }

    let plain = serde_json::to_vec_pretty(accounts)
        .map_err(|error| format!("序列化导出内容失败：{error}"))?;
    let sealed = encrypt_export(&plain, password, created_at_ms)?;
    if sealed.len() > MAX_ENCRYPTED_BYTES {
        return Err(format!(
            "加密导出文件超过 {} MiB 上限（{} 字节）",
            MAX_ENCRYPTED_BYTES / 1024 / 1024,
            sealed.len()
        ));
    }

    let target = PathBuf::from(path.trim());
    // 父目录必须已存在：不替用户在任意位置造目录（与 `export_file::save_text_file` 同口径）。
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() && !parent.is_dir() {
            return Err(format!("目标目录不存在：{}", parent.display()));
        }
    }
    atomic_write_bytes(&target, &sealed).map_err(|error| format!("写入加密导出文件失败：{error}"))
}

/// 解密 + 合并，**不碰文件系统**：错口令 / 坏文件在这里就失败，账号库一个字都不会改。
///
/// `text` 的解析与合并全部复用导入备份的实现（`parse_accounts_json` +
/// `merge_import_records`），索引取文件里的全部记录——加密导出导的就是整份账号集，
/// 导入时不该再让用户勾选一遍。
///
/// T23 之后它只是 [`decrypt_bytes_to_backup`] + [`DecryptedBackup::merge_into`] 的组合
/// （不探活）：保留这个入口是为了让"加密导入就是不探活"这条旧行为继续可被直接断言。
///
/// `#[cfg(test)]`：生产路径已经不调它（两个宿主都走三段式）。留着不加 cfg 会让
/// 生产构建报 `dead_code`，而删掉它就没人能证明"错口令时账号库一个字都没改"——
/// 那是这条导入路径最要紧的性质。
#[cfg(test)]
pub(super) fn merge_encrypted_bytes(
    bytes: &[u8],
    password: &str,
    accounts: &mut Vec<Value>,
) -> Result<ImportResult, String> {
    let backup = decrypt_bytes_to_backup(bytes, password)?;
    backup.merge_into(accounts)
}

// ---------------------------------------------------------------------------
// T23：加密导入拆三段 —— 解密 → 探活 → 合并写回
//
// 加密导入此前是"读文件 + 解密 + 合并 + 写回"一个同步函数，与 Q25 的明文导入
// （`import::import_accounts_probed`）分叉成两条：同一份备份，走明文入口会逐账号探活，
// 走加密入口却只做格式校验，过期 token 照样静默入库。本段把加密导入按同一口径拆开，
// 不是为了拆文件，而是为了让**三个阶段的执行位置可被宿主分别安排**：
//
//   1. `decrypt_backup_at`（**阻塞**，PBKDF2 600000 次 ≈ 0.1–0.3 s）：两个宿主都必须放进
//      `spawn_blocking` / `tokio::task::spawn_blocking`，否则会占住异步 worker，导入期间
//      同一进程的其它请求（总览轮询、进度）一起排队，界面表现为"卡死"。
//   2. `probe_backup`（**异步**）：逐账号一次只读请求，必须在异步上下文里跑；它自己
//      **不碰磁盘、不碰账号库**，所以"探活期间用户关掉进程"不会留下半条账号。
//   3. `merge_backup`（**阻塞**）：重新读账号库 → 合并 → 写回。放在最后一步，是为了让
//      账号库始终用"探活结束那一刻"的最新内容做合并基准（探活可能持续十几秒，
//      期间用户可能在别处加了账号），也保证解密失败 / 探活异常都不会写坏账号库。
//
// **解密失败与探活失败是两种不同的表达**（这是本任务明确要求的分离）：
//   - 解密失败 = `decrypt_backup_at` 返回 `Err`，整次导入中止，账号库一个字都不改；
//   - 探活失败 = 逐账号 `probes` 条目里的 `unknown` + 原因（网络失败 / 超时 / 403），
//     导入照常进行；`invalid` 同理——只标记，不拦截。
//
// 三条不变量沿用 Q25，不在加密路径另立一套（实现就是 `import::probe_records`）：
// 每账号**恰好一次**请求、绝不刷新、绝不重试；跳过探活时一个请求都不发。
// ---------------------------------------------------------------------------

/// 加密导入**第一段（解密）**的产物，也是后两段唯一的输入。
///
/// 字段全私有：后两段都是本模块的函数，宿主只负责"把这一段的结果搬给下一段"，
/// 不读里面的记录内容（记录里有明文 token，越少经手越好）。
pub struct DecryptedBackup {
    /// 解密出来的明文 JSON 文本：合并阶段原样交给 [`merge_import_records`]，
    /// 保证与明文导入、预览共用同一份解析/归一化口径（不另造合并语义）。
    text: String,
    /// 解析（并归一化第三方凭据别名）后的待合并记录，供探活使用。
    records: Vec<Value>,
    /// 待合并的记录索引。加密备份导的是整份账号集，因此恒为 `0..records.len()`。
    indexes: Vec<usize>,
}

impl DecryptedBackup {
    /// 解密出来的账号条数（= 本次要合并的记录数）。
    ///
    /// 只暴露条数、不暴露记录：宿主用它做日志/进度口径（例如"正在校验 50 个账号"），
    /// 不需要拿到含 token 的原始记录。
    pub fn record_count(&self) -> usize {
        self.records.len()
    }

    /// 按既有合并语义合入 `accounts`（不写盘）：错口令早已在解密阶段失败，
    /// 这里只可能因解析/合并失败，且失败时 `accounts` 保持调用前的内容。
    fn merge_into(&self, accounts: &mut Vec<Value>) -> Result<ImportResult, String> {
        merge_import_records(accounts, &self.text, &self.indexes)
    }
}

/// 手写 `Debug`：`records` / `text` 里是**明文 token**，`derive` 会让它们出现在任何
/// `{:?}`（日志、错误链、测试失败信息）里。这里只报条数——排障需要的也正是"解出几条"。
impl std::fmt::Debug for DecryptedBackup {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DecryptedBackup")
            .field("record_count", &self.records.len())
            .finish_non_exhaustive()
    }
}

/// 字节 → 解密 → 解析，纯内存（不读文件、不写账号库）。
///
/// 两条输入校验（口令 ≥ 8 位、解密成功）都在这里，所以"错口令 / 坏文件"永远先于
/// 任何写操作失败：调用方拿到 `Err` 时账号库还躺在床上没被碰过。
fn decrypt_bytes_to_backup(bytes: &[u8], password: &str) -> Result<DecryptedBackup, String> {
    validate_password(password)?;
    let plain = decrypt_export(bytes, password)?;
    let text = String::from_utf8(plain)
        .map_err(|_| "解密后的内容不是合法的 UTF-8 文本（文件可能已损坏）".to_string())?;
    let records = parse_accounts_json(&text)?;
    let indexes: Vec<usize> = (0..records.len()).collect();
    Ok(DecryptedBackup {
        text,
        records,
        indexes,
    })
}

/// **第一段（阻塞）**：读文件 → 校验体积 → 解密 → 解析，返回待探活/待合并的记录。
///
/// 失败场景都返回可读错误（**不是** empty 结果）：路径为空、文件不存在、体积超限、
/// 读取失败、口令不足 8 位、文件不是本工具的信封、口令错误 / 文件被篡改。
/// 任何一步失败都**不会**写账号库——本函数根本不碰账号库。
///
/// 调用约束：内部有 PBKDF2 600000 次迭代（本机实测 0.1–0.3 s），**必须**在宿主侧放进
/// 阻塞线程池，不要在 tokio worker 上直接 await 它。
pub fn decrypt_backup_at(path: &str, password: &str) -> Result<DecryptedBackup, String> {
    validate_password(password)?;
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("缺少导入文件路径".to_string());
    }
    let target = Path::new(trimmed);
    if !target.is_file() {
        return Err(format!("导入文件不存在：{}", target.display()));
    }
    let metadata =
        std::fs::metadata(target).map_err(|error| format!("读取导入文件失败：{error}"))?;
    let size = metadata.len() as usize;
    if size > MAX_ENCRYPTED_BYTES {
        return Err(format!(
            "导入文件超过 {} MiB 上限（{} 字节）",
            MAX_ENCRYPTED_BYTES / 1024 / 1024,
            size
        ));
    }
    let bytes = std::fs::read(target).map_err(|error| format!("读取导入文件失败：{error}"))?;
    decrypt_bytes_to_backup(&bytes, password)
}

/// **第二段（异步）**：逐账号只读探活，返回与 `ImportResult::probes` 同形的脱敏条目。
///
/// 口径与明文导入完全一致（共用 `import::probe_records`）：每账号**恰好一次**请求、
/// 绝不刷新、绝不重试；结论只有 `valid` / `invalid` / `unknown`，网络失败与离线一律
/// `unknown`（绝不伪造成 `valid`）；信封态 / 第三方密文凭据一个字节都不发。
///
/// 本函数**不返回 `Result`**：探活失败是逐账号的结论，不是整次导入的失败——把它做成
/// `Err` 会逼调用方在"标记失效"与"取消导入"之间二选一，而产品口径是"只标记、不拦截"。
pub async fn probe_backup(backup: &DecryptedBackup) -> Vec<Value> {
    probe_records(&backup.records, &backup.indexes).await
}

/// **第三段（阻塞）**：读账号库 → 合并 → 写回，返回计数与逐账号探活结论。
///
/// `probes` 只作为结果字段透传，**不参与** imported / skipped / overwritten 的判定
/// （失效也照常导入）；跳过探活时传空 `Vec` 即可，行为与改造前逐字一致。
///
/// 账号库在**这里**才重新读取：探活可能持续十几秒，用旧快照合并会覆盖掉期间新增的账号。
pub fn merge_backup(backup: DecryptedBackup, probes: Vec<Value>) -> Result<ImportResult, String> {
    // 与刷新/切号共用 credentials.lock（见 import::import_accounts 注释）。
    let lock = auth_file::try_acquire_credential_write_lock()
        .map_err(|reason| format!("凭据写入正忙（{reason}），本次导入未改动账号库；请稍后重试"))?;
    let mut accounts = account::load_accounts();
    let before = super::import::ownership_snapshot(&accounts);
    let mut result = backup.merge_into(&mut accounts)?;
    result.probes = probes;
    account::save_accounts(&accounts).map_err(|error| format!("保存账号库失败：{error}"))?;
    drop(lock);
    // 加密备份同样是“历史 RT 副本”：导入只恢复账号资料，不恢复刷新能力。
    super::import::note_imported_ownership(&before, &accounts);
    Ok(result)
}

/// 导入：读 `path` → 解密 → 按既有合并语义写回账号库（**不探活**，改造前行为）。
///
/// 保留这个入口是因为"离线导入 / 旧调用方"要能逐字复现改造前的行为；要带探活请用
/// [`decrypt_backup_at`] + [`probe_backup`] + [`merge_backup`] 三段（两个宿主都这么调）。
pub fn import_accounts_encrypted_at(path: &str, password: &str) -> Result<ImportResult, String> {
    let backup = decrypt_backup_at(path, password)?;
    merge_backup(backup, Vec::new())
}

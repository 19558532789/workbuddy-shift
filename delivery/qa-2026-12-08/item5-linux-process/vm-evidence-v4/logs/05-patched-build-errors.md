# 补丁段 Linux 编译失败清单（issue #82 / item5）

## 环境与命令

- 宿主：云主机 Ubuntu 22.04.5，kernel 6.6.95 x86_64；cargo/rustc 1.100.1（stable），Node v22.23.4
- 补丁副本：`/home/user/wb-patched`，基线 commit `2619901f25cb17122d01a4129e0fba0a638949e9`
- 命令：`cargo build -p wb-shift-server`（在 `/home/user/wb-patched`）
- 结果：**EXIT=101**，`wb-shift-core` lib 18 个错误、2 个 warning；产物二进制未更新（`target/debug/workbuddy-shift` 仍为基线预热构建残留，不可用作改后验证）
- 完整原始日志：`logs/04-patched-build.log`
- 补丁包：`item5-bundle.tar.gz`（bundle/item5.patch + 5 个新文件）；已逐文件与 Windows 工作树 `D:\workbuddy-shift` 核对，**传输无截断、无 LF/CRLF 导致的内容差异**——下列错误在补丁源码本身。

## 错误分组（按根因，共 4 处；18 条报错）

### 根因 1：`codebuddy_cli/linux_close.rs` 缺少 `process` 模块导入（E0433 ×9，另引发 E0277 ×6 级联）

文件头第 17 行只从模块导入了类型：

```rust
use crate::modules::process::{ProcRow, TargetRef};
```

但文件正文 9 处以裸模块路径 `process::…` 调用函数，模块别名未导入：

| # | 位置 | 调用 | 原始报错 |
| --- | --- | --- | --- |
| 1 | `linux_close.rs:25:27` | `process::ancestor_chain()` | E0433 `cannot find module or crate process in this scope` |
| 2 | `linux_close.rs:32:22` | `process::collect_proc_rows(...)` | E0433 同上 |
| 3 | `linux_close.rs:55:23` | `process::close_timeout_error_message(...)` | E0433 同上 |
| 4 | `linux_close.rs:71:20` | `process::collect_proc_rows(...)` | E0433 同上 |
| 5 | `linux_close.rs:83:13` | `process::run_cmd_timeout(...)` | E0433 同上 |
| 6 | `linux_close.rs:91:15` | `process::recheck_row(...)` | E0433 同上 |
| 7 | `linux_close.rs:112:15` | `process::recheck_row(...)` | E0433 同上 |
| 8 | `linux_close.rs:138:27` | `process::ancestor_chain()` | E0433 同上 |
| 9 | `linux_close.rs:151:22` | `process::collect_proc_rows(...)` | E0433 同上 |

编译器建议：`13 + use crate::modules::process;`。

**级联 E0277（×6）**：`linux_close.rs:32:9 / 33:12 / 33:9 / 151:9 / 152:12 / 152:9`，
`size for values of type [ProcRow] cannot be known`。这是上面 `process::collect_proc_rows` 解析失败后返回类型无法推断导致的，根因 1 修好后预期随之消失；`collect_proc_rows` 在 `linux_proc_io.rs:76` 的真实签名是 `Result<Vec<ProcRow>, String>`。

> 注：被调用符号本身在补丁树中存在——`mod.rs:42` 重导出 `ancestor_chain / collect_proc_rows / recheck_row`，`mod.rs:128` `run_cmd_timeout`，`mod.rs:292` `close_timeout_error_message`。问题仅是本文件没把模块引入作用域。

### 根因 2：`process/linux_proc_io.rs:149` 缺 `PathBuf` 导入（E0425）

- 报错：`cannot find type PathBuf in this scope`，`linux_proc_io.rs:149:47`
- 上下文：`fn canonical_if_exists(path: &Path) -> Option<PathBuf>`
- 文件头第 7 行只有 `use std::path::Path;`，缺 `use std::path::PathBuf;`（编译器建议 `7 + use std::path::PathBuf;`）。

### 根因 3：`process/linux_proc_io.rs:172` 信号闭包返回类型不符（E0271）

- 报错位置：`linux_proc_io.rs:220:9`（`&mut send_signal` 传入 `close_verified`）
- 原文：`expected send_signal to return Result<(), String>, but it returns ()`
- 签名要求：`linux_proc_close.rs:70` 闭包绑定为
  `sink: &mut dyn FnMut(u32, SignalKind) -> Result<(), String>`；
  而 `linux_proc_io.rs:172` 定义为 `fn send_signal(pid: u32, kind: SignalKind) { … }`（返回 `()`）。
- 当前实现内部只 `eprintln!` 记录失败/超时，未把错误上抛；需要改成返回 `Result<(), String>`（kill 失败/超时映射为 `Err`）以满足 trait 边界。

### 根因 4：`process/linux_proc_io.rs:254` 对 `WbVariant` 用了 `{}` 格式（E0277）

- 报错：`variant::WbVariant doesn't implement std::fmt::Display`，`linux_proc_io.rs:254:35`
- 上下文：`format!("variant={variant}；{error}")`
- `WbVariant`（`variant.rs:140`）未实现 `Display`；同文件第 231 行已正确写法 `variant.as_str()`（方法在 `variant.rs:152`）。此行应改为 `variant.as_str()` 或 `{:?}`。

## 警告（2 条，非阻断，但 `-D warnings` 下会失败）

- `codebuddy_cli/mod.rs:10:5` unused import `std::time::Duration`
- `codebuddy_cli/mod.rs:14:5` unused import `std::time::Instant`

（这两条是既有导入，补丁 Linux 路径未用到；CI clippy 带 `-D warnings`，修复编译后需一并确认。）

## 为什么 Windows QA 没拦住

这 5 个新文件 / 相关函数全部带 `#[cfg(not(any(target_os = "macos", target_os = "windows")))]` 或同效平台门控；
在 Windows 构建里对应模块**整段不参与编译**，类型检查也不会进入其函数体。Windows 侧 `core-test.txt / server-test.txt`
通过只能说明 Windows 分支与纯逻辑单测，覆盖不到 Linux `/proc` 适配层。建议修复后在 Linux 上跑一次
`cargo build -p wb-shift-server` 与 `cargo test -p wb-shift-core` 作为门禁。

## 已核对、不属于问题的部分

- 模块接线：`process/mod.rs:37` 声明 `mod linux_proc;`；`linux_proc.rs:34` 用 `#[path = "linux_proc_close.rs"]` 接入关闭编排并在 `:36` 重导出 `close_verified / CloseOutcome / ProcSource / SignalKind`；`linux_proc_io` 与其重导出带 Linux cfg。`codebuddy_cli/mod.rs:62` 声明 `mod linux_close;`。
- 服务侧接线（静态读到，未编译验证）：`wb-shift-server/src/cli/mod.rs` 新增 `EXIT_REFUSED_SELF = 5`；`cli/switch.rs` 已接 `codebuddy_cli::process_snapshot()`、`processSnapshot`（含 `heartbeatCount / matchesHeartbeat`）、`refused: "self-tree"` 与退出码 5。
- 被调符号存在：`ancestor_chain / collect_proc_rows / recheck_row / run_cmd_timeout / close_timeout_error_message / host_name_stem / is_host_process_name / is_self_image_name` 均在补丁树中可定位；`WbVariant::as_str()` 在 `variant.rs:152`。

## 下一轮重跑前的环境备注

- 基线构建曾因 rust-embed 的前端 `dist/` 目录缺失报 E0599（非产品问题）；本轮 core lib 先失败，尚未走到 server 资产派生。若修完 core 后 server 段复现 E0599，按基线口径在工作副本补 gitignored 占位 `dist/index.html` 夹具（不改产品代码）。
- 每次 Bash 调用需 `source ~/.cargo/env`；隔离环境 `source /home/user/wb-item5/env.sh`；cwd 不跨调用保留，一律用绝对路径。

## 修复后注意

这是该 Linux 路径第一次在 Linux 工具链下编译；上述 4 处修好后，编译器可能继续报出此前被 E0433/E0425 掩盖的后续错误。建议代码 agent 修完在 Linux 跑 `cargo build -p wb-shift-server` 全绿后再交回第二段验证。

## 修复前被阻塞的改后验证（脚本已就位，未执行）

- `scripts/post-service.sh`：服务 PID/端口切号前后不变；假 Cn/Ai/异路径/launcher 隔离判定；rotate `disabled` + 状态文件哈希不变；POST /api/switch 后存活核对。
- `scripts/post-cli.sh`：dry-run 含 `processSnapshot`；活跃会话退出 3；`--force` 关闭数 = 实际终止数；祖先场景退出码 5、父进程零信号存活、凭据/会话/state.json 哈希前后一致。
- `scripts/post-respawn.sh`：setsid + 3s respawn 循环下服务不自我终止。

基线（改前）证据已全部采集完成，不受本次阻塞影响；见 `logs/` 下 `baseline-serve/`、`cli-baseline-*`。

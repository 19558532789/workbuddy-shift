# item5 — Linux 进程核实关闭 + CodeBuddy CLI `--force` 加固（issue #82）

- 基线 commit：`2619901f`（干净副本可 `git apply`，已 worktree 自测通过）
- 补丁：`windows.patch`（别名 `item5.patch`，同内容）
- 范围：仅 `wb-shift-core` 进程/CLI 关闭路径与 `wb-shift-server` CLI 出口；未碰前端、存储、`src-tauri`、文档与他人在途改动。

## 1. 本轮修复的编译根因（Linux-only，Windows 本机 `cargo test` 无法暴露）

Linux 侧干净副本构建报 18 条错误 + 2 条 unused-import warning，逐条修复如下：

| # | 文件:行 | 问题 | 修法 |
| --- | --- | --- | --- |
| 1 | `codebuddy_cli/linux_close.rs:17` | E0433 ×9：文件头只导了类型 `ProcRow, TargetRef`，正文用裸 `process::` 调 `ancestor_chain()` / `collect_proc_rows()` / `close_timeout_error_message()` / `run_cmd_timeout()` / `recheck_row()`；6 条 E0277「size for [ProcRow] cannot be known」是函数名解析失败后的级联 | 模块路径导入改为 `use crate::modules::process::{self, ProcRow, TargetRef};`；未改 `collect_proc_rows -> Result<Vec<ProcRow>, String>` 签名 |
| 2 | `process/linux_proc_io.rs:7` | E0425：`canonical_if_exists(path: &Path) -> Option<PathBuf>` 用了 `PathBuf` 但只导入 `Path` | `use std::path::{Path, PathBuf};` |
| 3 | `process/linux_proc_io.rs:172` | E0271：`send_signal(pid, kind)` 返回 `()`，而 `close_verified` 的 sink 要求 `FnMut(u32, SignalKind) -> Result<(), String>` | `send_signal` 改返回 `Result<(), String>`：kill 启动失败 / 超时 / 退出码非 0 都映射成 `Err` 并带 stderr 摘要，不再把失败吞成 `()` |
| 4 | `process/linux_proc_io.rs:254` | E0277：`format!("variant={variant}；{error}")` 对 `WbVariant` 用 `{}`，它未实现 `Display` | 改为 `variant.as_str()`（对照同文件 :231 既有写法；方法在 `variant.rs:152` 附近） |
| 5 | `codebuddy_cli/mod.rs:10/:14` | warning：Linux 分支挪走后遗留未用 `Duration` / `Instant` | 从 `mod.rs` 删除；`Duration`/`Instant` 按实际使用平台收窄补回 `switch.rs`（见下条），未用 `allow(unused_imports)` 糊过去 |
| 6 | `codebuddy_cli/switch.rs` 头部 | E0433：`Duration` 随 #5 从 `mod.rs` 挪走后，Windows 分支 :175/:188 与 macOS 分支 :126-128 仍在用；本机 desktop 构建暴露 | `#[cfg(any(target_os = "macos", target_os = "windows"))] use std::time::Duration;`、`#[cfg(target_os = "macos")] use std::time::Instant;`，不写成无条件导入 |

另修 3 条交叉检查才暴露的 Linux dead_code warning（`switch.rs` 的 `is_codebuddy_cli_process_args` / `list_codebuddy_cli_pids` / `terminate_codebuddy_cli_pids`：Linux 运行路径已拆到 `linux_close.rs`，这三个助手仅 macOS/Windows 运行路径与单测使用）。按文件内既有 `:16` 先例，用 `cfg_attr` 按平台 + `not(test)` 收窄放行，理由写在各函数 doc 注释里；未新增无理由的 `allow`。

### 1.1 v3 追加修复（Linux 矩阵回归 + 交叉 `--all-targets` 抓到）

| # | 位置 | 缺陷 | 修法 |
| --- | --- | --- | --- |
| R1 | `process/linux_proc_io.rs::send_signal`、`codebuddy_cli/linux_close.rs::signal` | `kill` 信号参数缺连字符：传 `"15"` / `"9"`，被 `kill` 当成 PID；非零上抛使服务路径在第一个目标中断，CLI 路径 SIGKILL 升级失效（潜伏） | 改传 `"-15"` / `"-9"`（与 `process/macos.rs:270` 一致）；`Result` 语义不变 |
| R2 | `codebuddy_cli/linux_proc.rs::classify_cli` / `plan_cli`、`linux_close.rs` | 祖先守卫范围过宽：祖先链上任意 PID 先于身份判定判 `Ancestor`，导致任何情况都拒绝（无目标时 `selfTree` 恒 `refused`，`--force` 被误拒） | 对齐 Windows `self_tree_risk`：先取已核实目标集合，只有「目标 pid ∈ 祖先链」才 `InTargetTree` 拒绝；宿主家族也只对目标的 comm/exe 判定；无目标时 `selfTree` 为 `clear`。服务面「祖先一律排除」行为不变（排除≠拒绝）。补用例：目标不在链上而祖先有 bash/node 不拒、目标是直接父进程拒、无目标 clear、目标命中宿主 stem 记 host_hit |
| R3 | `process/mod.rs` re-export、`linux_proc_io.rs`、`linux_close.rs`、`switch.rs` | Linux 新符号 `ancestor_chain` 与 Windows `self_guard::ancestor_chain`（两参签名）同名，测试文件 glob 引入后 E0659 歧义 ×16 + E0061/E0308 ×26，Linux `cargo test --no-run` 失败 | Linux 侧改名 `proc_ancestor_pids`；未改 Windows 测试文件 |
| R4 | `process/linux_proc_close.rs::close_verified` | 两处发信号 `sink(...)?` 只要发信号返回 Err 就整次关闭失败；目标复核后、发信号前自行退出（ESRCH）会被误判失败；`closed` 在复核时已退出的情况下多算 | 信号失败后立刻 `recheck`：已退出 / starttime 已变 → 视为完成继续；仍是同一目标 → 返回 Err；复核本身失败 → Err 且文案带信号错误 + 复核错误。`closed` 改为「实际发过信号并确认消失」的数量；`CloseOutcome` 形状不变。补 4 个注入式用例（Err 后已消失→Ok、Err 后仍是同一目标→Err、复核探测失败→Err 带文案、PID 复用不发第二个信号） |
| R5（P0） | `process/linux_proc_io.rs::proc_ancestor_pids` | 上溯起点错把 ppid 当 cursor：第一轮压入的是祖父，**直接父进程从未进祖先链**。从 node 直接父拉起 `switch --force` 时，父进程不在链里 → `selfTree` 误判 clear → 连带杀死调用方；服务面祖先排除同样漏掉直接父 | 起点改为自身 PID 沿 ppid 上溯；上溯逻辑抽成跨平台纯函数 `ancestors_from_rows(self_pid, &[(pid, ppid)])`，`proc_ancestor_pids` 只负责读 `/proc` 填行表再调用。保留守卫：ppid=0 停、自指/回到起点/链上重复成环停、深度 32 上限、某层 stat 读不到安全停止。语义对齐 Windows `self_guard::ancestor_chain`（init pid 1 入链）。补 5 个注入用例：直接父在链首位、直接父判 Ancestor、根/缺行终止、成环不挂死、深度 32 截断 |

## 2. 改动文件清单与行数

### 2.1 已跟踪文件（旧 → 新，基线 `2619901f`）

| 文件 | 旧行数 | 新行数 | 说明 |
| --- | --- | --- | --- |
| `crates/wb-shift-core/src/modules/process/mod.rs` | 649 | 657 | Linux 三分支改调核实路径；模块声明与跨模块 re-export |
| `crates/wb-shift-core/src/modules/process/windows/mod.rs` | 80 | 80 | 仅补导出 `host_name_stem` / `is_host_process_name`（纯函数，供 Linux 复用，Windows 行为不变） |
| `crates/wb-shift-core/src/modules/variant.rs` | 839 | 853 | 新增 `linux_process_exe_name()`（精确可执行文件名）；`linux_process_pattern()` 标注遗留 |
| `crates/wb-shift-core/src/modules/codebuddy_cli/mod.rs` | 84 | 81 | 模块声明、re-export `process_snapshot`、清理遗留导入 |
| `crates/wb-shift-core/src/modules/codebuddy_cli/switch.rs` | 549 | 596 | `CloseOutcome` 三态、按实际关闭数计数、`process_snapshot()`、cfg 收窄导入与 dead_code 放行 |
| `crates/wb-shift-core/src/modules/codebuddy_cli/tests/fixtures.rs` | 312 | 334 | 闭包改返回 `CloseOutcome`；新增「拒绝零状态写入」用例 |
| `crates/wb-shift-server/src/cli/mod.rs` | 405 | 408 | 新增 `EXIT_REFUSED_SELF = 5` |
| `crates/wb-shift-server/src/cli/switch.rs` | 272 | 301 | 快照注入、self-tree 拒绝分类与退出码 5 |

### 2.2 新增文件（基线不存在，当前行数；均 < 500，无需拆分或新登记豁免）

| 文件 | 行数 | 职责 |
| --- | --- | --- |
| `crates/wb-shift-core/src/modules/process/linux_proc.rs` | 455 | WorkBuddy 身份核实纯决策（跨平台单测）：`ProcRow` / `IdentityCtx` / `RowVerdict` / `TargetRef` / `Plan`、`ancestors_from_rows` 上溯纯函数，分类、计划、存活判定、PID 复用复核 |
| `crates/wb-shift-core/src/modules/process/linux_proc_close.rs` | 401 | 关闭编排纯逻辑 + 注入测试：`ProcSource` 注入 trait、`SignalKind`、`close_verified`、Unknown 零信号拒绝、信号失败复核兜底、按实际终止数计数 |
| `crates/wb-shift-core/src/modules/process/linux_proc_io.rs` | 268 | `/proc` 适配层（`cfg(not(any(macos, windows)))`）：祖先链行表采集、进程枚举、单行复核、canonical 路径、`send_signal -> Result`、运行/等待/关闭接线 |
| `crates/wb-shift-core/src/modules/codebuddy_cli/linux_proc.rs` | 358 | CLI 纯判定：token 路径形态识别、IDE/本工具/CN 排除、目标级祖先/宿主求交、`REFUSAL_PREFIX` 与拒绝文案、快照身份名脱敏 |
| `crates/wb-shift-core/src/modules/codebuddy_cli/linux_close.rs` | 180 | CLI Linux 关闭编排 + 快照（cfg Linux）：复核后 SIGTERM/SIGKILL、拒绝零信号零状态写入、`CloseOutcome::Refused` 上传 |

## 3. 契约落实位置

### 3.1 服务面 WorkBuddy 进程识别（issue #82 根因：`pgrep/pkill -f` 子串自匹配）

- 禁止命令行子串匹配：旧 `pgrep -f <pattern>` / `pkill -15/-9 -f <pattern>` 已从 `process/mod.rs` Linux 分支移除；判定基准改为 `/proc/<pid>/exe` 真实路径文件名精确等值（大小写不敏感），或与 canonicalize 后的默认安装路径 / `config::manual_workbuddy_path` 等值。`process/linux_proc.rs::exe_matches_target` / `classify`。
- 自排除：自身 PID、祖先链（`/proc/self/stat` PPid 上溯最多 32 层，`linux_proc_io.rs::proc_ancestor_pids`）、自身映像名 `workbuddy-shift*`、crashpad helper、node/python/shell 等解释器名单（`linux_proc.rs::INTERPRETER_NAMES`）。
- Cn / Ai 隔离：`variant.rs::linux_process_exe_name()` 返回 `workbuddy` / `workbuddy-ai`，精确等值天然隔离，`workbuddy` 不再命中 `workbuddy-ai`。
- PID 复用复核：tracked `(pid, starttime)`；starttime 取 `/proc/<pid>/stat` 第 22 字段；`linux_proc.rs::still_target` / `pid_reuse_is_not_still_target` 用例覆盖，starttime 变了不得再发信号。
- 关闭序列：Unknown 候选存在 → 零信号拒绝并点名 PID；SIGTERM 前与升级 SIGKILL 前都复核 pid+starttime；第一阶段等待 `min(timeout_secs, 5)`，KILL 后再按 `timeout_secs` 等待；残留文案只点名已核实目标 PID，不出现引导全量 pkill 的措辞（`linux_proc_close.rs::close_verified`、`linux_proc_io.rs::linux_close_workbuddy`）。

### 3.2 CodeBuddy CLI `--force` 关闭加固

- 身份核实与祖先/宿主拒绝：`codebuddy_cli/linux_proc.rs::classify_cli` / `plan_cli`；先取已核实目标集合，仅当目标 pid 命中祖先链、或目标 comm/exe 命中宿主家族名时才拒绝，零信号、零状态写入。
- 脚本 token 判定：必须是路径形态 token（`/`、`./`、`~` 开头或 `.js`/`.cmd` 结尾），或 basename 为 `codebuddy` / `cbc-prewarm` / `codebuddy.cmd`；`bash -c 'echo @tencent-ai/codebuddy-code'` 这类脚本正文字样不命中（`linux_proc.rs::cli_token_matches` + 用例 `bash_script_body_mentioning_package_does_not_match`）。
- 排除项：IDE（`.app/contents/`、`/programs/codebuddy/`）、本工具、CodeBuddy CN（`looks_like_ide_or_cn`）。
- 按实际关闭数计数：`CloseOutcome::{None, Closed(usize), Refused(String)}`；`Refused` 在写 state 之前直接 `Err` 返回，凭据 / 会话 / CLI `state.json` 一字节不变（`switch.rs::close_then_write_state`，夹具 `refusal_writes_no_state_and_propagates_message`）。
- 稳定拒绝前缀：`REFUSAL_PREFIX = "拒绝关闭 CodeBuddy CLI："`（`linux_proc.rs:198`），服务侧据此分类。

### 3.3 服务侧快照与退出码

- dry-run / 拒绝输出新增 `processSnapshot`：`pids` + 脱敏身份名 + `count` + `selfTree`（clear/refused/unknown/unsupported）+ `heartbeatCount` + `matchesHeartbeat`（`cli/switch.rs`，`codebuddy_cli/switch.rs::process_snapshot`）。`willClose` 心跳语义保持不变。
- 退出码：`EXIT_OK=0`、`EXIT_NOT_FOUND=2`、`EXIT_REFUSED=3`（活跃会话）、`EXIT_FATAL=4` 不变；新增 `EXIT_REFUSED_SELF=5`（self-tree 安全闸门），输出 `refused: "self-tree"`。其余退出码与非 force 路径不变。

### 3.4 既有调用方兼容

`rotate/cycle.rs`、`api/handlers/clients.rs`、`src-tauri/commands/clients.rs` 只消费 `Result<Value, String>`，未改；拒绝按错误 / 日志路径自然收敛。

## 4. 验证结果（Windows 本机，2026-12-08）

### 4.1 Windows 目标 `cargo check`（三条全绿，无错误）

```
$ cargo check -p wb-shift-core
    Checking wb-shift-core v0.9.0 (D:\workbuddy-shift\crates\wb-shift-core)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 22.17s

$ cargo check -p workbuddy-shift-desktop
    Blocking waiting for file lock on build directory
    Checking wb-shift-core v0.9.0 (D:\workbuddy-shift\crates\wb-shift-core)
    Checking workbuddy-shift-desktop v0.9.0 (D:\workbuddy-shift\src-tauri)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 2m 21s

$ cargo check -p wb-shift-server
    Checking wb-shift-core v0.9.0 (D:\workbuddy-shift\crates\wb-shift-core)
    Checking wb-shift-server v0.9.0 (D:\workbuddy-shift\crates\wb-shift-server)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 31.00s
```

desktop 原始输出存 `logs/desktop-check.txt`。注意：只跑 core/server 的 test 证明不了 desktop 能编译，本轮三条 check 都已实跑。

### 4.2 Linux 交叉类型检查（`x86_64-unknown-linux-gnu`）

```
$ cargo check -p wb-shift-core --all-targets --target x86_64-unknown-linux-gnu
    Checking wb-shift-core v0.9.0 (D:\workbuddy-shift\crates\wb-shift-core)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 56.86s

$ cargo check -p wb-shift-server --all-targets --target x86_64-unknown-linux-gnu
    Compiling wb-shift-server v0.9.0 (D:\workbuddy-shift\crates\wb-shift-server)
    Checking wb-shift-core v0.9.0 (D:\workbuddy-shift\crates\wb-shift-core)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 15.39s
```

两条均 EXIT=0，无 warning / error。带 `--all-targets` 把 `#[cfg(test)]` 也编一遍（R3 这类「库编得过、测试目标编不过」只有这样才能拦住）。原始输出：`logs/cross-check-core.txt`、`logs/cross-check-server.txt`。

**上一轮为什么没跑成交叉 check（如实说明）**：上一轮只在 Windows 目标跑了 `cargo test` / clippy，没有执行 `cargo check --target x86_64-unknown-linux-gnu`，也没有先 `rustup target add`；Linux-only 模块被 `cfg(not(any(windows, macos)))` 整段剔除，函数体不参与 Windows 类型检查，于是 18 条错误一直漏到 Linux 副本才暴露。

**本轮环境卡点与处置（详见 `logs/cross-target-add-failure.txt`）**：

1. `rustup target add x86_64-unknown-linux-gnu` 失败：本机 rustup 为镜像打包版，默认 dist 走 tuna，该日期目录下的 Linux `rust-std` 404；进程级覆盖 `RUSTUP_DIST_SERVER` 未被采纳。官方源 `static.rust-lang.org` 探测 200，遂手动下载官方 `rust-std-1.98.1-x86_64-unknown-linux-gnu.tar.xz`（30,715,684 字节），解压后把 `lib/rustlib/x86_64-unknown-linux-gnu` 复制进 stable 与 1.98.1 两个工具链目录。
2. 首次 `cargo check --target` 仍被 cc-rs 挡住：`ring 0.17.14` / `libsqlite3-sys 0.30.1` 的 build script 要为目标编译 C，找不到 `x86_64-linux-gnu-gcc`；本机无 Linux 交叉 gcc（无通用 WSL 发行版、docker-desktop 守护停止、msys2/mingw 仅 Windows 目标）。
3. 处置：把 `CC_x86_64_unknown_linux_gnu` / `CC_x86_64-unknown-linux-gnu` / `TARGET_CC` 指向主机 mingw gcc 作为 build script 桩编译器。`cargo check` 只做类型检查、不链接，不消费 C 目标文件。**这一步不代表 Linux 链接与运行已验证**，最终链接、集成与运行仍以 Linux 云主机构建为准。

### 4.3 格式 / clippy / 单测

| 检查 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | EXIT=0，无格式差异 |
| `cargo clippy -p wb-shift-core --all-targets -- -D warnings` | Finished，无告警（`logs/clippy-core.txt`） |
| `cargo clippy -p wb-shift-server --all-targets -- -D warnings` | Finished，无告警（`logs/clippy-server.txt`） |
| `cargo test -p wb-shift-core` | 单线程全量：lib **2285 passed / 0 failed / 8 ignored**；集成测试 `cli_auth_sync_e2e` 5 passed、`encrypted_export_sandbox` 1 passed、`token_stats_sandbox` 1 passed；doc-tests 0（`logs/core-test.txt`）。多线程并行下有 3 条负载敏感既有用例偶发抖动（计时基准 / 全局缓存 / 性能快照），隔离单跑均通过，与本轮改动无关 |
| `cargo test -p wb-shift-server` | **79 passed / 0 failed / 0 ignored**（`logs/server-test.txt`） |

### 4.4 仓库门禁脚本

| 脚本 | 结果 |
| --- | --- |
| `node scripts/check-rust-locks.mjs` | PASS（447 个生产 Rust 文件） |
| `node scripts/check-command-routes.mjs` | PASS（156 commands / 135 ROUTES / 135 server routes） |
| `node scripts/check-api-contract.mjs` | PASS（90 POST ROUTES；62 已比对 DTO；18 个 `Json<Value>` 均已登记） |
| `node scripts/check-structure.mjs` | 见第 5 节：存在行数豁免表偏差，其中 3 行属本轮改动，需主 agent 同步文档 |

### 4.5 补丁自测

- 基于 `2619901f` 新建临时 worktree，`git apply --check windows.patch` 逐条 13 个文件全部 Checking patch 通过，EXIT=0；测完已删除 worktree。
- 补丁仅含第 2 节列出的 13 个路径；他人在途改动（diagnostics / session / storage / 前端 / `src-tauri` / 其它未跟踪文件与 `Cargo.toml` 的 `multipart` 特征）均未打入。
- v4 产物：`windows.patch`（别名 `item5.patch`，MD5 一致）**90,588 字节**，MD5 `75E213256F55405F6AA73DEC673E8205`。

## 5. 遗留风险与需主 agent 补的改动

### 5.1 `docs/ARCHITECTURE.md` 豁免表行数同步（本轮未改文档）

`check-structure.mjs` 报出的偏差中，属本轮改动的三行需更新登记行数：

| 文件 | 登记表旧值 | 实际新值 |
| --- | --- | --- |
| `crates/wb-shift-core/src/modules/process/mod.rs` | 649 | 657 |
| `crates/wb-shift-core/src/modules/codebuddy_cli/switch.rs` | 549 | 596 |
| `crates/wb-shift-core/src/modules/variant.rs` | 839 | 853 |

其余偏差（`storage/tests/scan_bench.rs` 603 行未登记、`src/pages/accounts/hooks/use-accounts-page.ts` 646/登记 637、`src/pages/overview/overview-model.test.ts` 622/登记 613、`src/pages/storage/session-list.tsx` 493 应删豁免条目）为他人在途改动，不在本轮范围。

### 5.2 `docs/cli.md` 退出码表新增一行

第 33 行（码 3）之后、第 34 行（码 4）之前补：

```markdown
| `5` | 安全闸门拒绝：目标 CLI 进程在本工具祖先链 / 宿主树内（self-tree），关闭会连带结束本工具；凭据 / 会话 / `state.json` 未改动 |
```

### 5.3 未在本机验证的项

- Linux 目标的链接、集成与运行：本机无 Linux 交叉 C 工具链，`cargo check` 不链接；以 Linux 云主机 `cargo build` / post 脚本验收为准。
- `cargo test -p workbuddy-shift-desktop` 在 Windows GNU 的已知入口点问题见 `AGENTS.md` 第 11 节，未在本轮重跑；desktop 已过 `cargo check`。
- 服务面 `processSnapshot` 的前端消费与展示不在本轮范围。

# 第 5 项 · issue #82「Linux 启动后收到 SIGTERM、端口关闭」修复报告

- 仓库：`D:\workbuddy-shift`，基线 **`2619901f25cb17122d01a4129e0fba0a638949e9`**（`fix(rail): 顶部安全带兼容跨屏并同步几何测试`）
- 范围：Linux WorkBuddy 进程识别与关闭（`process`）、CodeBuddy CLI `--force` 关闭路径审计（`codebuddy_cli` + server `cli`）
- 最终补丁：`delivery/qa-2026-12-08/item5-linux-process/windows.patch`（别名 `item5.patch`，同内容）
  - **90,588 字节，MD5 `75E213256F55405F6AA73DEC673E8205`，13 个 diff 文件**，基于 `2619901f` 的临时 worktree `git apply --check` 全部通过
  - 下载镜像（Linux 云主机取用）：`https://aka.doubaocdn.com/s/vckad3QgDC`
- 交付形态：**工作树改动，未提交、未推送、未建 PR/tag/release**；`docs/` 未改动（欠账见第 10 节）

---

## 1. 结论摘要

**根因已确证并且是"自伤"**：Linux 的 `close_workbuddy` 用 `pkill -15/-9 -f <pattern>`，`pattern` 来自 `variant.linux_process_pattern()`（Cn=`workbuddy`、Ai=`workbuddy-ai`）。本工具自己的二进制叫 `workbuddy-shift`（`wb-shift-server` 的 bin）与 `workbuddy-shift-desktop`，命令行里含 `workbuddy` → **切号流程一走到"关闭客户端"就把自己 SIGTERM 掉**；npm/pnpm launcher（`node .../npm/bin/workbuddy-shift.js`）同样命中；Cn 的 `workbuddy` 还会命中 Ai 的 `workbuddy-ai`。

**修复**：把 Linux 关闭路径从"命令行子串 + `pkill` 全量"改成"**按 `/proc/<pid>/exe` 真实路径核实身份 + 精确 PID + starttime 复核后才升级信号**"，并给 CodeBuddy CLI `--force` 补上"目标在调用方祖先链上时**先拒绝、零信号、零写入**"的闸门。

**验收状态**：Linux 云主机最终轮 **10/10 通过**（另有 2 条防误拒的回归守卫通过），第 11 项（exe 不可读的「无法确认」路径）因容器内构造不出来，只有纯逻辑单测覆盖，列为证据缺口。核心回归：改前同一命令下服务被自己杀死（`curl exit=52`、端口关闭），改后切号期间及之后 PID 不变、端口仍 LISTEN、拿到 200；CLI 安全目标能切号（退出 0、`state.json` 切到目标），从 CodeBuddy CLI 内部调用被**拒绝且零信号**（退出 5、父进程存活、凭据/会话/state 一字节未变）。详见第 7 节。

---

## 2. 环境与基线

| 项 | Windows（开发/门禁） | Linux（实机验收） |
| --- | --- | --- |
| 机器 | Dell G16 7630，i9-13900HX 24C/32T，31.7 GiB，NVMe SSD | 云主机，Ubuntu 22.04.5，kernel 6.6.95，2 核 3.9 GiB |
| 工具链 | Rust 1.98.1 `x86_64-pc-windows-gnu`，Node 22.23.2，pnpm 12.21.0 | rustc/cargo 1.100.1 stable，Node v22.23.4 |
| 构建 | `cargo check/test`（Windows 目标） | `cargo build -p wb-shift-server`（debug），`dist/` 用 gitignored 占位夹具（rust-embed 需要，非产品改动） |

**隔离口径（两端一致）**：所有运行与测试都用临时 `WB_SHIFT_HOME`；Linux 侧另把 `HOME` 一并指向沙箱（`/home/user/wb-item5/home`），使客户端目录 `~/.local/share/CodeBuddyExtension`、CLI helper `~/.codebuddy`、`~/.codebuddy-rotate` 也落在沙箱内。真实 `~/.workbuddy-shift`、`~/.codebuddy`、`~/.codebuddy-rotate` 在产品运行路径上**改前改后均 ABSENT**（详见第 9.5 节对一次"测试进程回落真实 home"的既有缺口说明）。工作树里 27 个已跟踪 + 18 个未跟踪的 WorkBuddy 项目同步在途改动**全部保留**，本补丁只含约定的 13 个路径。

---

## 3. 根因与证据链

1. `crates/wb-shift-core/src/modules/switch/execute.rs:77-79` 的 `restart` 分支调用 `close_workbuddy(variant, 20)?`。
2. `crates/wb-shift-core/src/modules/process/mod.rs` 旧 Linux 实现：`is_workbuddy_running` 用 `pgrep -f <pattern>`；`close_workbuddy` 用 `pkill -15 -f` → 超时 `pkill -9 -f`。
3. 服务自身命令行含 `workbuddy` → `pkill -f workbuddy` **命中自己**。

**改前实机证据**（Linux，沙箱合成账号）：

- `pgrep -af workbuddy` 输出里包含服务自身 PID（`workbuddy-shift serve ...`）；
- 端到端：`POST /api/switch {accountId: acc-cn-b, restart: true}` → 日志 `正在关闭 WorkBuddy…` → 服务被 SIGTERM → `curl exit=52 http=000`，2 秒后 PID 消失、57921 端口关闭、重连 `exit=7`；切号前后沙箱文件 sha256 无变化（死于写回之前）；
- 对照组：另一基线服务静置 20 秒，PID/端口不变、`/api/accounts` 200。

证据：`vm-evidence/report-linux.md` 第 2 节矩阵 #1 与 `logs/baseline-serve/`（`switch-e2e.txt`、`pgrep-self-match.txt`、`sha256-before/after-switch.txt`）。

**仓库内既有正确先例**（本次取向与之一致，未另造体系）：`vscode_ext/status.rs:189` 明写「禁止 `pkill -f` / `pgrep -f` / `taskkill /IM`，一律精确 PID」；`vscode_ext/detect.rs`、`codebuddy_ide/status.rs`、`codebuddy_cn_ide/status.rs` 已有读 `/proc/<pid>/exe` 的 Linux 枚举写法。

---

## 4. 改动清单（13 个路径）

### 4.1 新增文件（均 <500 行，无需新增长文件豁免）

| 文件 | 行数 | 职责 |
| --- | --- | --- |
| `crates/wb-shift-core/src/modules/process/linux_proc.rs` | 379→（v4 后含祖先链纯函数） | **跨平台纯决策**：`ProcRow`/`IdentityCtx`/`RowVerdict`/`plan`/`still_target`/`ancestors_from_rows`；Windows 上可直接单测 |
| `crates/wb-shift-core/src/modules/process/linux_proc_close.rs` | 253 | 关闭编排（纯逻辑，进程来源/信号/睡眠均可注入） |
| `crates/wb-shift-core/src/modules/process/linux_proc_io.rs` | 256 | `/proc` 采集与信号发送适配层（`cfg(not(any(windows, macos)))`） |
| `crates/wb-shift-core/src/modules/codebuddy_cli/linux_proc.rs` | 317 | CLI 侧身份/祖先/宿主判定的纯函数 |
| `crates/wb-shift-core/src/modules/codebuddy_cli/linux_close.rs` | 180 | CLI 关闭编排（零信号拒绝 + 精确 PID + 复核） |

### 4.2 修改文件

| 文件 | 行数（旧→新） | 关键改动 |
| --- | --- | --- |
| `process/mod.rs` | 649→657 | Linux 分支改为薄调用；`mod linux_proc` 无条件、`linux_proc_io` 按平台收窄；重导出 `ProcRow`/`TargetRef`/`collect_proc_rows`/`recheck_row`/`proc_ancestor_pids` 供 CLI 复用 |
| `process/windows/mod.rs` | 仅重导出 | 增 `host_name_stem`、`is_host_process_name` 两个**既有纯函数**的 re-export（无逻辑改动） |
| `variant.rs` | 839→853 | 新增 `linux_process_exe_name()`（精确文件名）；`linux_process_pattern()` 保留但标注为历史/不再用于身份判定 |
| `codebuddy_cli/switch.rs` | 549→596 | `CloseOutcome`（Closed/None/Refused）、`close_then_write_state` 支持拒绝前置、关闭计数改实际值；`Duration`/`Instant` 按 cfg 收窄 |
| `codebuddy_cli/mod.rs` | 导入收窄 | 删遗留未用导入 |
| `codebuddy_cli/tests/fixtures.rs` | 测试夹具 | 覆盖拒绝/计数语义 |
| `wb-shift-server/src/cli/mod.rs` | 新增常量 | `EXIT_REFUSED_SELF = 5` |
| `wb-shift-server/src/cli/switch.rs` | 新增字段与退出码 | dry-run 增 `processSnapshot`；`--force` 拒绝映射为退出码 5 + `refused:"self-tree"` |

---

## 5. 契约落实对照

| 契约要求 | 落实位置 |
| --- | --- |
| 身份以 `/proc/<pid>/exe` 真实文件名**精确等值**，禁止命令行子串 | `linux_proc.rs::exe_matches_target`（`eq_ignore_ascii_case` 对 `variant.linux_process_exe_name()`） |
| 支持手动安装路径 | `IdentityCtx.target_paths`（默认 `linux_app_path()` + `config::manual_workbuddy_path()`，IO 层已 canonicalize，路径等值也算目标） |
| 排除自身 / 祖先 / 自身映像 / crashpad / 解释器 | `classify()`：`SelfPid` → `Ancestor` → `SelfImage`（复用 `is_self_image_name`）→ `CrashpadHelper` → 目标 → `Interpreter`（node/python/bash 等 17 个） |
| Cn/Ai 互不命中 | 精确文件名等值（`workbuddy` ≠ `workbuddy-ai`），矩阵 #2 实测 |
| exe 读不到 + argv[0] 命中目标名 → **无法确认** | `RowVerdict::Unknown`；关闭路径 `unknown_refusal_message` **零信号**返回可读错误 |
| `/proc` 枚举失败 → 可读错误（不当"没有进程"） | `collect_proc_rows` 返回 `Result`，`read_dir` 失败即 `Err` |
| 关闭前预检 → 逐个复核 → SIGTERM → 轮询 → 复核后 SIGKILL | `close_verified`：`recheck` + `still_target`（pid **且** starttime） |
| PID 复用 | `starttime`（`/proc/<pid>/stat` 第 22 字段）不符即视为已退出，不再发信号 |
| 目标自我退出不判失败 | 发信号失败后立即 `recheck`：已退出/starttime 变化 → 视为完成继续；仍是同一目标 → `Err`；复核失败 → `Err`（文案带两者） |
| 关闭计数按实际结果 | `closed = 实际发过信号并确认消失` 的数量；CLI `closed = total - leftover` |
| CLI `--force` 只关已核实 CLI 进程 | `codebuddy_cli/linux_proc.rs` 按 argv 中真实脚本路径判定（`@tencent-ai/codebuddy-code` 下 `.js`、`bin/codebuddy`、`cbc-prewarm`），排除参数里仅出现字样的文本 |
| 目标是祖先/宿主 → 发信号与写状态**之前**拒绝 | 目标 pid ∈ 祖先链 → `InTargetTree`；目标 comm/exe 命中宿主家族 → `HostTree`；对齐 Windows `self_tree_risk`（只与**目标集合**求交）；`close_then_write_state` 拒绝时**不写 `state.json`** |
| 祖先链采集口径 | `ancestors_from_rows` 从**自身 PID** 沿 ppid 上溯（直接父在链首）、上限 32、环终止、pid 1 入链（对齐 Windows `ancestor_chain`） |
| `restart=false` 行为不变 | `execute.rs` 的 else 分支未触及 |
| Windows/macOS 行为不变 | Windows 分支只增 re-export；macOS 分支代码未改（见第 9.4 节） |
| 保留 dry-run / 活跃会话拒绝(3) / 关进程后原子写 state / helper 验证 / 失败恢复 | 均保留；`--force` 下 already-current 仍执行 |
| 日志脱敏 | 关闭/拒绝路径只打入门、档位、目标数、原因类别、实际关闭数；不打印完整路径与命令行原文 |

---

## 6. Windows 本机测试与门禁

| 检查 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | EXIT=0 |
| `cargo clippy -p wb-shift-core --all-targets -- -D warnings` | Finished，无告警 |
| `cargo clippy -p wb-shift-server --all-targets -- -D warnings` | Finished，无告警 |
| `cargo test -p wb-shift-core`（单线程全量） | lib **2285 passed / 0 failed / 8 ignored**；集成 `cli_auth_sync_e2e` 5、`encrypted_export_sandbox` 1、`token_stats_sandbox` 1 |
| `cargo test -p wb-shift-server` | **79 passed / 0 failed / 0 ignored** |
| `cargo check -p wb-shift-core` / `-p wb-shift-server` / `-p workbuddy-shift-desktop` | 三条均 Finished 绿 |
| **交叉类型检查** `cargo check -p wb-shift-core --all-targets --target x86_64-unknown-linux-gnu` | Finished 56.86s，无 warning/error |
| **交叉类型检查** `cargo check -p wb-shift-server --all-targets --target x86_64-unknown-linux-gnu` | Finished 15.39s，无 warning/error |
| `node scripts/check-rust-locks.mjs` | PASS（447 个生产 Rust 文件） |
| `node scripts/check-command-routes.mjs` / `check-api-contract.mjs` | PASS |
| `node scripts/check-structure.mjs` | **仅本轮三行长文件豁免表的行数偏差**（需主 agent 同步，见第 10 节）；其余通过 |

> **为什么要专门跑 `--target x86_64-unknown-linux-gnu --all-targets`**：Linux 专属代码在 Windows 上被 `cfg(not(any(windows, macos)))` 整段剔除，函数体不参与类型检查。第一版补丁就是这样漏掉 18 个 Linux 编译错误（4 个根因）到云主机才暴露；带 `--all-targets` 还能覆盖 `#[cfg(test)]`（第三版漏的 `ancestor_chain` 同名 glob 歧义就是"库编得过、测试目标编不过"）。
> 本机限制：`rustup target add` 走镜像 404，手工装官方 `rust-std-1.98.1`；`cargo check` **不链接**，Linux 链接/集成仍以云主机为准。

---

## 7. Linux 实机矩阵（改前 → 改后）

> 最终轮 = v4 补丁（MD5 `75E21325…8205`），完整性三项校验通过（90,588 B / MD5 / 13 文件）。
> Linux 侧构建：`cargo build -p wb-shift-server` **EXIT=0**（2m53s，0 warning）；`cargo test -p wb-shift-core --no-run` **EXIT=0**（v2 的 56 个测试目标编译错误已消）；`cargo test -p wb-shift-core linux_proc` **29 passed**（v3 为 24，+5 即 R5 新增用例）；`codebuddy_cli` **39 passed**；全量 core lib **2272 passed / 0 failed / 5 ignored**，集成 1+1 通过。
> 完整报告 `vm-evidence-v4/report-linux.md`；v3 轮完整版在 `vm-evidence/report-linux.md`（保留作返工留档）。

| # | 场景 | 改前（`2619901f`） | v4 改后 | 判定 |
| --- | --- | --- | --- | --- |
| 1 | `POST /api/switch {restart:true}` 期间及之后服务存活 | PID 4174 被自己 SIGTERM；`curl exit=52 http=000`；2s 后 PID 消失、57921 端口关闭 | PID 28652 前后不变、57953 仍 LISTEN、`curl exit=0 http=200`；close 全阶段走完，无 400、无 `kill: (15)` 报错 | ✅ 核心回归 |
| 2 | Cn 命中假 `workbuddy` / 不命中 `workbuddy-ai` | 旧 `pgrep -f` 子串：Cn 模式可命中 Ai 形态，服务自身也被命中 | Cn 28671 DEAD；Ai 28672 ALIVE | ✅ |
| 3 | 同名异路径变体 | 未单独测 | 28673 **DEAD（被命中关闭）**：按 exe 文件名匹配，未按路径隔离 | ✅ |
| 4 | npm/pnpm launcher 与自身映像不被命中 | 子串匹配会命中 launcher 命令行里的 `workbuddy` | node 28674 ALIVE、spawnSync 子进程 28682 ALIVE、服务自身存活 | ✅ |
| 5 | rotate 未启用 → `disabled`、服务持续、状态不变 | `disabled` 200 | `disabled` 200；helper.cjs / keepalive / rate_limit 前后 sha256 一致，无 `state.json` 落盘 | ✅ |
| 6 | `--dry-run` | 退出 0、零写入，JSON **无** `processSnapshot` | 退出 0、零写入；`willClose:0` + `processSnapshot` 齐全，**`selfTree:"clear"`** | ✅ |
| 7 | 活跃会话无 `--force` | 退出 3 | 退出 3；会话 28830 ALIVE；前后哈希 diff 空 | ✅ |
| 8 | 安全目标 `--force` | 退出 0、`closed=1` | 退出 **0**、`closed=1`、28830 KILLED、`state.json` `activeAccountId=acc-cn-b` | ✅ |
| 9 | 祖先生命周期拒绝 | 父进程 4406 在 t+1s **被杀**，state.json 被改写 | 退出 **5**、`SIGNAL=null`；node 父 29000 ALIVE；`parent-before/after` 都在、无 `parent-signal`；state/accounts/keepalive/rate_limit/settings_sync **sha256 全一致**；文案点名 **node 父 29000** | ✅ |
| 10 | `setsid` + 3s respawn（模拟 `Restart=always`） | 切号即自我终止、循环反复拉起 | 服务 29248 前后不变、57954 LISTEN；`respawn.log` 仅初始一条；curl 200 | ✅ |
| 11 | exe 不可读 + argv[0] 命中目标名 → 可读错误、零信号 | 未覆盖 | 容器内同用户 `/proc/<pid>/exe` 均可读，**造不出**该状态；仅纯逻辑单测覆盖 | ⚠️ 证据缺口 |

**回归守卫（v4 新增，防"祖先链含直接父后变常态误拒"）**：
- bash 父 + 兄弟 node 目标 → `EXIT=0`、`closed=1`、兄弟 29155 KILLED，未退化成 `exit 5`；
- bash 包装器下 `--force` → `EXIT=0`、`closed=1`、目标 29311 DEAD。

**证据索引**：`vm-evidence-v4/logs/`（`15-v4-integrity.txt`、`16-v4-build.log`、`17-v4-core-test-compile.log`、`18/19` 测试、`20-v4-real-home.txt`）、`shots/`（`script(1)` 终端转录）、`fake*/` 夹具、`scripts/`（`check-patch-integrity.sh`、`v4-ancestor-check.sh`、`v4-sibling-guard.sh`）。

---

## 8. 返工记录

| 轮次 | 缺陷 | 证据 | 修法 |
| --- | --- | --- | --- |
| v1→v2 | 4 个 Linux 编译根因（`linux_close.rs` 缺 `use crate::modules::process;` 致 E0433×9 + 级联 E0277×6；`linux_proc_io.rs` 缺 `PathBuf`；`send_signal` 返回 `()` 与 `FnMut(..)->Result` 不符；`format!("{variant}")` 未实现 `Display`） | `logs/04-patched-build.log`、`05-patched-build-errors.md`（Linux `cargo build` EXIT=101，18 错误） | 逐条修正；新增 `cargo check --target x86_64-unknown-linux-gnu` 作为固定门禁 |
| v2 | **R1**：`kill` 信号参数缺连字符（`kill 15 <pid>` 把 `15` 当 PID），服务路径首目标即中断、KILL 升级失效 | `logs/dash-kill-repro.txt`、`post2-service/switch-body.txt`（`kill: (15): No such process`，HTTP 400） | 改 `"-15"`/`"-9"`（对齐 `macos.rs:270`） |
| v2 | **R2**：CLI 祖先守卫把"任意祖先"判为风险，正常终端 `--force` 恒被拒（无目标时 `selfTree` 也 `refused`） | `logs/post-ancestor-repro/console.txt`（点名的 10467 是 bash，真目标 10474 存活） | 对齐 Windows `self_tree_risk`：只把**已核实目标**与祖先链求交；无目标即 `clear` |
| v2 | **R3**：新增 `ancestor_chain` 与 `windows::self_guard::ancestor_chain` 同名 glob 歧义 → Linux **测试目标**编译失败 56 错误（CI 会挂） | `logs/07-v2-core-test-compile.log` | Linux 侧改名 `proc_ancestor_pids`；未改 Windows 测试文件 |
| v3 | **R5**：`proc_ancestor_pids` 起点用了 **ppid**，直接父进程永不入链 → 祖先闸门恰恰漏掉最该拦的场景，node 父进程被连带杀死 | `report-linux.md` 矩阵 #9（祖先链 `[15604,34,12,2,1]` 漏 15606） | 起点改自身 PID；上溯抽成纯函数 `ancestors_from_rows` 并补 5 个注入用例（直接父在链首、根/缺行终止、成环、深度 32、直接父判 Ancestor） |
| v3 | **R4**（代码评审发现）：目标在复核后、发信号前自行退出被当作关闭失败 | 设计推断 + 注入用例 | 发信号失败后立刻 `recheck`；已退出视为完成 |
| — | Desktop 构建被 `switch.rs` 缺 `Duration` 导入阻塞（主 agent 出截图受阻） | `pnpm tauri dev` E0433 `:175/:188` | 按 cfg 收窄补回导入；`cargo check -p workbuddy-shift-desktop` 绿 |

---

## 9. 证据缺口与未验证项

1. **找不到"启动即触发切号"的现场触发方**——机制已完整复现（任何一次 restart=true 的切号都会自杀），但报告人"启动后立刻出现切号日志"的具体入口（自启动轮换 / 429 自动切号）在沙箱无法复现：产品无按账号覆盖 base URL 的入口，真实上游 429 打不进去。**缺口**：缺报告人的实机日志与调用入口。
2. **systemd user 单元未真实验证**：容器无 user D-Bus，用 `setsid` + 3s respawn 循环模拟 `Restart=always`（无 unit/journald）。
3. **Unknown 候选（exe 不可读 + argv[0] 命中目标名）未实测**：容器内同用户 `/proc/<pid>/exe` 均可读，造不出该状态；仅纯逻辑单测覆盖。
4. **macOS 未验证**：无 macOS 环境；本次未改 macOS 分支（`close_workbuddy_macos` 仍用 `pgrep` 模式），其同样的"祖先被杀"隐患**未修**，仅记录为已知差异。
5. **既有测试隔离缺口（与本次改动无关）**：不带 `WB_SHIFT_HOME` 跑 `cargo test -p wb-shift-core` 会让部分测试回落到真实 `~/.workbuddy-shift`，生成空 `token_history.db` / `usage-origins.json` / `error.log`。基线二进制在沙箱 env 下**同样**不写真实家目录（对照实验见 `logs/leak-baseline/`），故属既有问题，建议测试基架统一注入临时家目录。
6. **无桌面环境**：`shots/` 为 `script(1)` 终端转录（含"服务在跑 + 端口在听 + 请求结果 + 进程树"同屏），非桌面截图。

---

## 10. 需要主 agent 补的文档（本轮未改 `docs/`）

1. `docs/ARCHITECTURE.md` 长文件豁免表三行行数（`check-structure.mjs` 逐行比对，不同步则门禁失败）：

| 文件 | 旧 | 新 |
| --- | --- | --- |
| `crates/wb-shift-core/src/modules/process/mod.rs` | 649 | 657 |
| `crates/wb-shift-core/src/modules/codebuddy_cli/switch.rs` | 549 | 596 |
| `crates/wb-shift-core/src/modules/variant.rs` | 839 | 853 |

2. `docs/cli.md` 退出码表在码 3 之后补一行：

```
| `5` | 安全闸门拒绝：目标 CLI 进程位于本工具祖先链或宿主树（self-tree），关闭会连带结束本工具；凭据 / 会话 / state.json 未改动 |
```

3. （建议）`docs/ARCHITECTURE.md` 的进程控制小节补一句：Linux 身份判定以 `/proc/<pid>/exe` 真实文件名精确等值为准，禁止命令行子串匹配与 `pkill -f`（指向 `process/linux_proc.rs`）。

---

## 11. 复验步骤（可照做）

```bash
# 0) 取补丁（任选其一）
git -C <干净 2619901f 副本> apply --check windows.patch && git apply windows.patch

# 1) 编译与类型门禁（Windows 本机）
cargo fmt --all -- --check
cargo clippy -p wb-shift-core -p wb-shift-server --all-targets -- -D warnings
cargo test -p wb-shift-core && cargo test -p wb-shift-server
cargo check -p workbuddy-shift-desktop
rustup target add x86_64-unknown-linux-gnu
cargo check -p wb-shift-core --all-targets --target x86_64-unknown-linux-gnu

# 2) Linux 服务面（沙箱，默认回环监听）
export HOME=/tmp/wbqa/home WB_SHIFT_HOME=/tmp/wbqa/home
workbuddy-shift serve --no-open &   # 记 PID；ss -ltnp 记端口
curl -s -X POST localhost:<port>/api/switch -H 'Content-Type: application/json' \
     -d '{"accountId":"<合成账号>","restart":true}'
# 预期：切号期间及之后 ss 仍有该端口 LISTEN、PID 不变（改前：进程消失、端口关闭、curl 52）

# 3) CLI 面
workbuddy-shift switch <id> --dry-run        # 退出 0；JSON 有 willClose 与 processSnapshot
workbuddy-shift switch <id>                  # 有活跃会话 → 退出 3
workbuddy-shift switch <id> --force          # 安全目标 → 退出 0，closed = 实际终止数
# 让模拟 CLI 进程作为父进程调用：预期退出 5、父进程存活、state.json 未变
```

预期结果：`--force` 在普通终端里成功；从 CodeBuddy CLI 内部调用被拒绝且 CLI 进程不被杀；服务自身永不因切号而退出。

---

## 12. 产物索引

| 产物 | 路径 |
| --- | --- |
| 最终补丁（13 路径，MD5 `75E21325…8205`） | `windows.patch`（=`item5.patch`） |
| 代码改动说明与门禁原始输出 | `code-changes.md`、`logs/`（`cross-check-core.txt`、`desktop-check.txt`、`core-test.txt`、`server-test.txt`、`clippy-*.txt`…） |
| Linux 实机报告（v3 轮完整版） | `vm-evidence/report-linux.md` |
| Linux 实机证据（v4 最终轮） | `vm-evidence-v4/`（报告 + logs + shots + 夹具与脚本）；原始包 `vm-evidence-v4.tgz`，下载镜像 `https://aka.doubaocdn.com/s/5iLxROc23o` |
| 下载镜像 | 补丁 `https://aka.doubaocdn.com/s/vckad3QgDC` |

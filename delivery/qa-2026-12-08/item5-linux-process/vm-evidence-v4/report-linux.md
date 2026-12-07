# WorkBuddy Shift — Linux 进程误关修复（issue #82）改前/改后实机验证报告（v4 最终口径）

- 验证主机：云主机 Ubuntu 22.04.5，kernel 6.6.95 x86_64，2 核 3.9G；cargo/rustc 1.100.1（stable），Node v22.23.4
- 基线 commit：`2619901f25cb17122d01a4129e0fba0a638949e9`（"fix(rail): 顶部安全带兼容跨屏并同步几何测试"），基线副本 `/home/user/wb-linux-check` 全程未改动
- 验证副本：`/home/user/wb-v4`（本任务专用，`git reset --hard 2619901f` + `git clean -fd` 后重打 v4）；v3 对照副本 `/home/user/wb-patched` 保留未动
- 本轮补丁：`item5-v4.patch`，声明 90,588 字节 / MD5 `75E213256F55405F6AA73DEC673E8205` / 13 个 diff 文件
  - 实测 90,588 字节，MD5 `75e213256f55405f6aa73dec673e8205`（小写一致），13 个 `diff --git`（8 已跟踪 + 5 新增 Linux 模块），传输无截断 —— 证据 `logs/15-v4-integrity.txt`
- 隔离口径：每次起服务/跑 CLI `HOME=WB_SHIFT_HOME=/home/user/wb-item5/home`；夹具账号 `acc-cn-a` / `acc-cn-b`（variant=cn，fake token，example.com）
- 验证日期：2026-12-08
- 本轮口径：**以 v4 实测结果为最终判定**；v1/v2/v3 的失败项作为「返工记录」保留在第四节。

## 一、构建与单测结果（v4，真 Linux 实跑）

| 项 | 结果 | 证据 |
| --- | --- | --- |
| `cargo build -p wb-shift-server` | **EXIT=0**，2m53.2s，**0 warning / 0 error**；二进制 `target/debug/workbuddy-shift` | `logs/16-v4-build.log` |
| `cargo test -p wb-shift-core --no-run` | **EXIT=0**，测试目标在 Linux 编过 | `logs/17-v4-core-test-compile.log` |
| `cargo test -p wb-shift-core linux_proc` | **29 passed / 0 failed / 0 ignored**（2248 filtered；v3 为 24，+5 即 R5 新增注入用例） | `logs/18-v4-unit-tests.log` |
| `cargo test -p wb-shift-core codebuddy_cli` | **39 passed / 0 failed / 0 ignored**（2238 filtered） | `logs/18-v4-unit-tests.log` |
| `cargo test -p wb-shift-core` 全量 | lib **2272 passed / 0 failed / 5 ignored**；集成测试 1+1 通过；**EXIT=0** | `logs/19-v4-full-test.log` |

> 备注：rust-embed 需要前端 `dist/` 目录；验证副本内放了 gitignored 占位 `dist/index.html` 夹具（非产品改动，基线轮即按同一口径处理）。
> R5 新增 5 个纯函数注入用例（`process/linux_proc.rs:293/300/309/322/329`）：直接父在链首、直接父判为祖先、到 root/缺行安全停止、成环不挂起、深度上限 32。

## 二、覆盖矩阵（同一脚本、同一夹具、同一沙箱；改前 / v2 / v3 / v4 对照）

| # | 场景 | 改前结果（2619901f） | v2 结果 | v3 结果 | **v4 结果** | 判定 | 证据文件 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | `POST /api/switch {restart:true}` 期间及之后：服务 PID 不变、端口 LISTEN、curl 拿到响应；关闭阶段本身成功 | 服务 PID 4174 被自身关闭分支 SIGTERM：`curl exit=52 http=000`，2s 后 PID 消失、端口关闭、重连 exit=7 | 服务 9790 存活、端口在听；但 close 阶段报 400（R1 信号号缺陷），后续目标漏杀 | 服务 12670 存活、57941 在听，curl 200，close 全阶段走完 | 服务 PID **28652** 切号前后不变，57953 持续 LISTEN；`switch curl_exit=0 http=200 time=0.171s`；body `ok:true`，progress 走完「关闭 WorkBuddy → 同步界面设置 → 写入认证 → 启动 WorkBuddy → 切换完成」，**无 `kill: (15): No such process`、无 400** | **通过** | `logs/v4-service/console.txt`、`switch-body.txt`、`procs-before/after.txt`、`stderr.log` |
| 2 | Cn 档精确命中假 `workbuddy`；假 Ai `workbuddy-ai` 不被 Cn 命中 | 旧 `pgrep -f` 子串匹配，Cn/Ai 互相污染，服务自身被自匹配 | Cn 关闭；Ai 存活 | Cn 12690 DEAD；Ai 12691 ALIVE | 假 Cn PID **28671** **DEAD**（精确命中并关闭）；假 Ai PID **28672** **ALIVE**（未被 Cn 命中） | **通过** | `logs/v4-service/console.txt`、`procs-after.txt` |
| 3 | 同名异路径变体（exe 名同为 `workbuddy`、路径 `/home/user/wb-item5/fake/alt/path/workbuddy`） | 未单独测 | 变体存活，但流程在第一个目标后中断，**未判定** | 变体 12692 DEAD（被命中关闭） | 变体 PID **28673** **DEAD** —— 实测结论：**被命中关闭**（按 exe 名 + 手动路径形态匹配，未按路径隔离存活）；close 流程跑到第二个目标，二选一结论成立 | **通过（被命中关闭）** | `logs/v4-service/procs-after.txt`、`console.txt` |
| 4 | npm launcher（node + `npm/bin/workbuddy-shift.js`）与本工具自身映像不被命中、不被杀 | 旧子串匹配命中 launcher cmdline 字样 | node 与子进程存活 | launcher 12693 + 子 12701 存活 | node launcher PID **28674** **ALIVE**；其 `spawnSync` 子进程 `workbuddy-shift-linux-x64` PID **28682** **ALIVE**；服务自身映像存活 | **通过** | `logs/v4-service/procs-after.txt`、`launcher.log` |
| 5 | rotate 未启用：`POST /api/rotate/run` → disabled；服务持续监听；状态文件 sha256 不变 | `enabled=false`；run → `{"status":"disabled"}` 200 | 同左 | 同左 | `config.enabled=false`；status HTTP 200；run → `{"status":"disabled"}` HTTP 200；服务持续监听；`helper.cjs` / `keepalive-state.json` / `rate_limit_state.json` 前后 sha256 一致，无 `state.json` 落盘 | **通过** | `logs/v4-service/console.txt`、`files-before/after.sha256` |
| 6 | CLI `--dry-run`：退出 0、零写入、JSON 同时有 `willClose` 与 `processSnapshot`；无目标时 `selfTree=clear` | 退出 0、零写入；JSON 无 `processSnapshot` | 退出 0、含快照；但无目标时 `selfTree` 误标 `refused`（R2） | 退出 0、`selfTree:"clear"` | **EXIT=0**；`willClose:0`；`processSnapshot{count:0,heartbeatCount:0,matchesHeartbeat:true,pids:[],processes:[],selfTree:"clear"}`；`wouldRefuse:false` | **通过** | `logs/v4-cli/A-exit.txt`、`A-dryrun.json`、`A-after.sha256` |
| 7 | 活跃会话无 `--force` → 退出 3（refused live-session），会话不被杀 | 退出 3，目标存活 | 退出 3，目标存活，前后哈希空 | 退出 3，12858 存活，哈希空 | **EXIT=3**，`refused:"live-session"`，会话 PID **28830** **ALIVE**；B-before/B-after 快照 diff **为空**（零写入） | **通过** | `logs/v4-cli/B-exit.txt`、`B-refuse.json`、`B-before/after.sha256` |
| 8 | 安全目标 `--force`：退出 0、`closed`=实际终止数、state.json 切到目标、目标确实死 | 退出 0，closed=1，目标被杀，state 切 b | **未通过**：误拒 exit 5（R2） | 退出 0，closed=1，12858 KILLED，state 切 b | **EXIT=0**；`cliClosed:true`，**`closed=1`**；会话 PID **28830** **KILLED**；`state.json` `activeAccountId="acc-cn-b"`；closed 数 = 实际终止数（1=1）。回归守卫见下节 sibling 专项 | **通过** | `logs/v4-cli/C-exit.txt`、`C-force.json`、`C-before/after.sha256`、`state.json` |
| 9 | 祖先场景：node 父进程调本工具 → 退出 5、父进程零信号存活、零写入；归因点名那个 node 父进程（不是无关 bash 祖先） | 父进程 4406 在 t+1s 被杀，来不及写 child-result；state 被切 b | 表面 exit 5 / 父存活 / 零写入，但归因错落在 bash 祖先（R2） | **未通过（R5）**：node 父 12968 DEAD，child-result 未生成，state/accounts 被改写；祖先链漏掉直接父进程 | **EXIT=5 SIGNAL=null**；node 父 PID **29000** **ALIVE**；`parent-before.txt` / `parent-after.txt` 均在（父自己跑到了后置逻辑），`parent-signal.txt` **ABSENT**；child-result 记 `EXIT=5 SIGNAL=null`；`state.json` / `accounts.json` / `keepalive-state.json` / `rate_limit_state.json` / `settings_sync_state.json` 前后 sha256 **全部一致**；拒绝文案点名 **PID 29000**（node 父，ppid=28990 bash），`selfTree:"refused"` | **通过** | `logs/v4-ancestor/console.txt`、`before/after.sha256`、`parent-before.txt`、`parent-after.txt`、`child-result.txt` |
| 10 | `setsid` + 3s respawn 循环（模拟 systemd `Restart=always`）下服务不自我终止 | 旧版切号即自我终止，循环反复拉起 | 循环 PID 不变，无额外重启条目 | 服务 16854 不变，57942 在听，respawn 仅初始一条 | 循环 PID **29245** / 服务 PID **29248** 切号前后不变；57954 持续 LISTEN；`respawn.log` 仅初始一条 `respawned pid=29248`，切号后无重启条目；switch `curl_exit=0 http=200` | **通过** | `logs/v4-respawn/console.txt`、`pid.txt`、`respawn.log`、`switch-curl.txt` |
| 11 | exe 读不到且 argv[0] 命中目标名 → 可读错误、零信号（Unknown 候选拒绝） | 未覆盖 | 未覆盖 | 未覆盖 | 未覆盖：容器内同用户对自身 `/proc/<pid>/exe` 均可读，造不出不可读候选 | **证据缺口** | — |

### 专项 A：bash 父进程下 `--force` 不误拒（R2 收窄复核）

合成 CLI 会话 PID 29311 由 bash 包装器拉起，`--force` 经 bash 父进程执行（模拟终端切号）：**EXIT=0**，`closed=1`，目标 29311 DEAD；无关 bash 祖先未被点名拒绝。证据 `logs/v4-ancestor-repro/console.txt`、`force.json`。

### 专项 B：兄弟目标 `--force` 回归守卫（祖先链含直接父之后，会不会变成常态误拒）

直接父是 bash（非目标）、目标 node 29155 与工具进程同为 bash 子进程（兄弟）：进程树快照 `29155 ← 29151(bash) ← 29149(bash) ← 29147(bash)`。`--force` **EXIT=0**（未退化成 exit 5 self-tree 误拒），`closed=1`，兄弟目标 **29155 KILLED**；state 切到 acc-cn-b。证据 `logs/v4-sibling/console.txt`、`force.json`、`force-exit.txt`。

> 注：本专项首轮跑时上一轮祖先夹具 node 29000 尚未清理，被一并计入 `closed=2`；清理残留会话与进程后重跑得到上表干净记录 `closed=1`。首轮留档 `logs/v4-sibling/console.run1-leftover.txt`。

## 三、R5 根因与 v4 修复对照（本轮关键）

### v3 暴露的 R5（本地单行修复假设已在 v3 轮验证）

- 位置：`crates/wb-shift-core/src/modules/process/linux_proc_io.rs:55`（v3 `proc_ancestor_pids`）。
- 根因：`parse_stat` 返回 `(pid, ppid, starttime)`，v3 解构 `(_, mut cursor, _)` 把 **ppid** 绑给起点 cursor；循环第一次就压入祖父，**直接父进程从未入链**。node 父进程作为目标时不在祖先链上，self-tree 拒绝不触发，反被关闭分支连带杀掉。
- v3 本地假设验证（仅专用副本、验证后源码已还原 v3 原样）：把起点改成自身 PID 后，链含直接父、`selfTree:"refused"`、EXIT=5、SIGNAL=null、父存活、哈希 diff 为空、文案点名 node 父 PID 16237。探针留档 `logs/v3-ancestor-fix-probe/`。

### v4 修复（源码层已核实在位）

- 上溯抽成纯函数 `ancestors_from_rows(self_pid, &[(pid, ppid)])`（`process/linux_proc.rs:47`）：起点 cursor = 自身 PID，先压入直接父再逐级上溯；ppid=0 / 自指 / 回到起点成环 / 链上重复 / 深度 32 / 缺行安全停止，语义对齐 `windows::self_guard::ancestor_chain`。
- IO 层 `proc_ancestor_pids`（`process/linux_proc_io.rs:55`）先从 `/proc/self/stat` 取 `(self_pid, self_ppid)`，沿 ppid 收集 `(pid, ppid)` 行表，再交给纯函数；某层 stat 读不到安全停止，不跳过这一层继续向上。
- 新增 5 个注入用例（`linux_proc.rs:293/300/309/322/329`），`linux_proc` 组实跑 29 passed（v3 24）。
- 实机 #9：直接父 node 29000 在链上 → EXIT=5、零信号、零写入、文案点名 29000；兄弟守卫专项 #B：兄弟目标不在链上 → EXIT=0 正常关闭，未误拒。

## 四、返工记录：R1–R5 各是什么、前几轮怎么失败、v4 怎么通过

| 编号 | 问题 | v2 / v3 失败表现 | 处置与 v4 实测 | 状态 |
| --- | --- | --- | --- | --- |
| R1 | Linux 发信号 `kill` 参数缺连字符：`"15"/"9"` 被当成 PID，`kill: (15): No such process`；服务路径首个目标即中断上抛 400，CLI 路径 KILL 升级失效（潜伏） | v2：服务面 close 阶段 400，后续目标漏杀 | `linux_proc_io.rs:186-187` 为 `"-15"/"-9"`；`codebuddy_cli/linux_close.rs:93/114` 同步 `"-15"/"-9"`。#1/#3 实测两个 Cn 形态目标均被关闭，switch `ok:true` 无 400；#8 `closed=1` 与实际终止数一致 | **v3 已修复，v4 回归通过** |
| R2 | CLI 祖先守卫过宽：祖先链任意 PID 直接判 Ancestor，先于身份判定；终端/bash 下 `--force` 一律 exit 5；无目标时 `selfTree` 恒 refused | v2：bash 祖先场景误拒 exit 5；#6 无目标 `selfTree=refused` | `linux_proc.rs` `plan_cli` 先收集已核实 Target 集合，再只对目标检查 `ctx.ancestors.contains(&target.pid)`；宿主判定也只对目标行；无目标 `selfTree=clear`。#6 实测 `selfTree:"clear"`；专项 A bash 父 `--force` exit 0；专项 B 兄弟目标 exit 0 | **v3 已修复，v4 回归通过** |
| R3 | core 测试目标 Linux 编译失败 56 错误：Windows 测试按旧两参签名调 `ancestor_chain`，glob 歧义 | v2：`cargo test -p wb-shift-core --no-run` 56 编译错误 | Linux 侧新符号改名 `proc_ancestor_pids`；`process/mod.rs` 重导出。v4 `--no-run` EXIT=0 | **v3 已修复，v4 回归通过** |
| R4 | 发信号失败后未复核：目标已退出 / PID 被复用仍计入失败 | v2 潜伏，未在 e2e 制造竞态 | `linux_proc_close.rs:62` `signal_after_recheck`：信号 Err 后立刻 `recheck_row`，进程已退出或 starttime 已变 → 视为完成继续下一个；仍是同一目标才 Err。单测 `pid_reuse_after_signal_skips_second_signal`、`signal_err_then_recheck_gone_is_ok`、`signal_err_then_recheck_still_target_is_err` 均 ok | **单测覆盖通过**；e2e 未人工制造信号失败竞态，该分支以单测为准 |
| R5 | 祖先链收集漏掉直接父进程：起点把 ppid 绑给 cursor，直接父被跳过；CLI 父作为目标时不触发 self-tree 拒绝，反被信号关闭 | v3：#9 node 父 12968 DEAD、child-result 未生成、state/accounts 被改写；链首是祖父而非直接父 | 见第三节：纯函数 `ancestors_from_rows` 从自身 PID 起步，直接父在链首；5 个注入用例；#9 实测 EXIT=5 零信号零写入点名 node 父；兄弟守卫不误拒 | **v4 已修复并实测通过** |

## 五、证据缺口与环境限制（按既定口径）

1. **systemd user unit 不可用**：容器无 user D-Bus / systemd，`systemctl --user status` 报 `Failed to connect to bus: No such file or directory`。改用 `setsid` + `respawn-loop.sh`（每 3s 按记录 PID 检查、不在则重启）模拟 `Restart=always` 的退出-重启节奏；**无 unit、无 journald**，日志为脚本自记 `respawn.log`。
2. **真实上游 429 触发自动轮换决策无法端到端复现**：产品把接口地址按档位硬编码，沙箱没有按账号覆盖 base URL 的入口；本地 stub（127.0.0.1:48099）接不进账号请求链。已验证口径：轮换未启用时配置门控直接返回 `disabled`、不发出站请求；服务持续监听、状态文件 sha256 不变（#5）。「真实上游 429 → 自动轮换决策」整段列为证据缺口。
3. **Unknown 候选（exe 不可读 + argv0 命中目标名）拒绝路径未覆盖**（#11）：容器内同用户 `/proc/<pid>/exe` 均可读，造不出不可读候选。
4. **无桌面环境**：`shots/` 为 `script(1)` 终端转录（非桌面截图）。
5. **测试进程回落真实 home 的既有隔离缺口（A 项，与本次改动无关）**：经基线二进制与 v3 二进制对照归因——产品运行时在 `HOME=WB_SHIFT_HOME=<沙箱>` 下不写真实家目录；真实 `~/.workbuddy-shift` 空骨架来自 `cargo test -p wb-shift-core` 未带 `WB_SHIFT_HOME` 隔离，部分测试 fallback 到默认 `home_dir()`；基线跑同类 targeted tests 复现逐字节一致的空 `token_history.db`。结论为**既有测试隔离缺口，非 #82 补丁回归**。v4 全量测试带 `WB_SHIFT_HOME=/home/user/wb-item5/test-home` 运行，跑完 `~/.workbuddy-shift` / `~/.codebuddy` / `~/.codebuddy-rotate` 均 ABSENT（`logs/20-v4-real-home.txt`）。归因全文与证据链 `logs/leak-baseline/README.md`。

## 六、关键证据索引

- v4 完整性/构建/测试：`logs/15-v4-integrity.txt`、`16-v4-build.log`、`17-v4-core-test-compile.log`、`18-v4-unit-tests.log`、`19-v4-full-test.log`、`20-v4-real-home.txt`
- v4 服务面：`logs/v4-service/`（console、procs/files 快照、switch body、stderr、launcher.log）
- v4 CLI 面：`logs/v4-cli/`（A dry-run / B exit 3 / C force / D 祖先，前后哈希快照）
- v4 祖先专项：`logs/v4-ancestor/`（强化夹具 before/after/signal 留痕 + 前后哈希）
- v4 兄弟守卫：`logs/v4-sibling/`（首轮残留留档 `console.run1-leftover.txt`）
- v4 bash 祖先专项：`logs/v4-ancestor-repro/`
- v4 respawn：`logs/v4-respawn/`
- 历史轮次：v3 日志 `logs/v3-*`、R5 探针 `logs/v3-ancestor-fix-probe/`；基线 `logs/baseline-serve/`、`baseline-idle/`、`cli-baseline-*`；v1/v2 留证 `logs/04-patched-build.log`、`05-patched-build-errors.md`、`06-v2-build.log`、`07-v2-core-test-compile.log`、`post2-service/`、`post2-cli/`、`post-ancestor-repro/`、`dash-kill-repro.txt`
- 夹具与脚本：`fake/`、`fakecli/`、`fake-launcher/`、`scripts/`、`snap-files.sh`、`snap-procs.sh`、`respawn-loop.sh`、`reset-home.sh`、`env.sh`

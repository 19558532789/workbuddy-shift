# WorkBuddy Shift — Linux 进程误关修复（issue #82）改前/改后实机验证报告

- 验证主机：云主机 Ubuntu 22.04.5，kernel 6.6.95 x86_64，2 核 3.9G；cargo/rustc 1.100.1（stable），Node v22.23.4
- 基线 commit：`2619901f25cb17122d01a4129e0fba0a638949e9`（"fix(rail): 顶部安全带兼容跨屏并同步几何测试"）
- 改后补丁：`item5-v2.patch`，sha256 `abb2c398dd92022dc83e3e3f25f81db3c49f5302337eb1e6fbc3911fbfb74bda`（13 文件：8 已跟踪 + 5 新增 Linux 模块）
- 隔离口径：每次起服务 `HOME=WB_SHIFT_HOME=/home/user/wb-item5/home`；真实家目录 `~/.workbuddy-shift`、`~/.codebuddy`、`~/.codebuddy-rotate` 改前改后均 ABSENT，未被读写（见 `logs/00-real-home-snapshot-*.txt`）
- 验证日期：2026-12-08

## 一、构建结果

| 项 | 结果 | 证据 |
| --- | --- | --- |
| 基线 `cargo build -p wb-shift-server` | 通过（debug），二进制 `wb-linux-check/target/debug/workbuddy-shift` | `logs/01b-baseline-build-retry.log` |
| v1 补丁构建 | **失败 18 错误**（4 个根因，已回报代码 agent） | `logs/04-patched-build.log`、`logs/05-patched-build-errors.md` |
| v2 补丁 `cargo build -p wb-shift-server` | **EXIT=0**，34.77s，0 warning；二进制 161,072,720 B（04:35） | `logs/06-v2-build.log` |
| v2 `cargo test -p wb-shift-core --no-run` | **失败 56 错误**（测试目标，运行时二进制不受影响；见缺陷 R3） | `logs/07-v2-core-test-compile.log` |

> 备注：rust-embed 需要前端 `dist/` 目录；工作副本内放了 gitignored 占位 `dist/index.html` 夹具（非产品改动）。

## 二、覆盖矩阵（同一命令、同一沙箱、同一夹具，改前挂 / 改后过）

| # | 场景 | 改前结果（2619901f） | 改后结果（v2） | 判定 | 证据文件 |
| --- | --- | --- | --- | --- | --- |
| 1 | `POST /api/switch {restart:true}` 期间及之后服务 PID / 端口 / 可连接性 | 服务 PID 4174 被自身关闭分支 SIGTERM：`curl exit=52 http=000`，2s 后 PID 消失、57921 端口关闭、重连 `exit=7 http=000` | 服务 PID 9790 切号后仍存活，57932 仍在 LISTEN，curl 收到 JSON 响应（HTTP 400，close 阶段报错但进程未终止）；respawn 轮 PID 10374 切号前后不变 | **核心回归通过**：服务不再自我 SIGTERM。切号业务在 close 阶段失败，见缺陷 R1 | `logs/baseline-serve/switch-e2e.txt`；`logs/post2-service/console.txt`；`logs/post-respawn/console.txt` |
| 2 | Cn 档精确命中假 `workbuddy`；不命中 `workbuddy-ai` | 旧 `pgrep -f` 子串匹配，Cn 模式串可命中 Ai 形态；服务自身 cmdline 也被自匹配 | 假 Cn PID 9809 被关闭（DEAD）；假 Ai PID 9810 ALIVE（未被 Cn 命中） | **Ai 隔离通过**；Cn 目标被关闭 | `logs/post2-service/procs-after.txt`、`switch-body.txt` |
| 3 | 同名异路径变体（exe 名同为 `workbuddy`、路径不同） | 未单独测 | 变体 PID 9811 ALIVE；但 close 流程在第一个目标后即因 R1 中断，**未枚举/处置第二个目标**，该存活不能作为隔离结论 | **未判定**，待 R1 修复后复测 | `logs/post2-service/console.txt` |
| 4 | npm/pnpm launcher（node + `npm/bin/workbuddy-shift.js`）与本工具自身映像不被命中、不被杀 | 旧子串匹配会命中 launcher cmdline 中的 `workbuddy` 字样 | node launcher PID 9812 与其 spawn 的子进程 PID 9820（`workbuddy-shift-linux-x64`）均 ALIVE；服务自身映像存活 | **通过** | `logs/post2-service/procs-after.txt`、`launcher.log` |
| 5 | rotate 未启用：`POST /api/rotate/run` → disabled；服务持续监听；状态文件不变 | `enabled=false`；run → `{"status":"disabled"}` HTTP 200 | 同左：`enabled=false`；run → `{"status":"disabled"}` HTTP 200；服务持续监听；账号库 / state / 会话哈希无变化（快照 diff 仅 `error.log` 与 `.npmrc`） | **通过** | `logs/baseline-idle/rotate.txt`；`logs/post2-service/console.txt`、`files-before/after.sha256` |
| 6 | CLI `--dry-run`：退出 0、零写入、JSON 同时有 `willClose` 与 `processSnapshot` | 退出 0、零写入；JSON **无** `processSnapshot` | 退出 0；JSON 含 `willClose:0` 与 `processSnapshot{count,pids,processes,selfTree,heartbeatCount,matchesHeartbeat}`；无 state/session 写入 | **通过**（快照 `selfTree` 恒为 `refused` 的口径问题见 R2） | `logs/post2-cli/A-exit.txt`、`A-dryrun.json`、`A-after.sha256` |
| 7 | 活跃会话无 `--force` → 退出 3（refused live-session），会话不被杀 | 退出 3，refused=live-session，目标存活 | 退出 3，`refused:"live-session"`，会话 PID 10200 ALIVE；前后文件哈希 diff 为空 | **通过** | `logs/post2-cli/B-exit.txt`、`B-refuse.json`、`B-before/after.sha256` |
| 8 | 安全目标 `--force`：退出 0、`closed`=实际终止数、state.json 切到目标 | 退出 0，`closed=1`，PID 4676 被杀，state.json 切到 acc-cn-b | **未通过**：退出 **5** `refused:"self-tree"`；拒绝理由点名 bash 祖先 PID 10164（非目标 CLI 10200）；目标 10200 存活；state.json 未生成/未写入 | **缺陷 R2**（祖先守卫过宽，误拒正常终端 `--force`） | `logs/post2-cli/C-exit.txt`、`C-force.json`、`C-before/after.sha256`；专项复现 `logs/post-ancestor-repro/` |
| 9 | 祖先场景：CLI 父进程调本工具 → 拒绝、父进程零信号存活、零写入 | 父进程 PID 4406 在 t+1s 被杀，来不及写 child-result；state.json 被切到 b | 退出 **5**；父进程 PID 10299 ALIVE；前后哈希 diff 为空、无 state.json；但拒绝归因同样落在 shell 祖先 PID 10167（R2），而非 node 父进程 10299 | **表面结果通过**（退出码 5 / 父存活 / 零写入），**归因不准确**，同 R2 | `logs/post2-cli/D-*`、`logs/cli-baseline-ancestor.txt` |
| 10 | `setsid` + 3s respawn 循环（模拟 systemd `Restart=always`）下服务不自我终止 | 旧版切号即自我终止，循环会反复拉起 | 循环内服务 PID 10374 切号前后不变、57934 持续 LISTEN；`respawn.log` 仅初始一条记录，无切号后重启条目；switch body `ok:true` 目标 B | **通过** | `logs/post-respawn/console.txt`、`pid.txt`、`respawn.log`、`switch-body.txt` |
| 11 | exe 读不到且 argv[0] 命中目标名 → 可读错误、零信号（Unknown 候选拒绝） | 未覆盖 | 未覆盖：容器内同用户对自身 `/proc/<pid>/exe` 均可读，无法构造不可读候选 | **证据缺口** | — |

## 三、发现的缺陷（未改产品代码，原样回报 file:line + 复现 + 实测输出）

### R1 — Linux 发信号时信号编号缺连字符（`kill 15 <pid>` 把 `15` 当成 PID）

**位置**

- `crates/wb-shift-core/src/modules/process/linux_proc_io.rs:172-177`
  - `173` `SignalKind::Term => "15"`，`175` `SignalKind::Kill => "9"`；
  - `177` `super::run_cmd_timeout("kill", &[sig, &pid.to_string()], 10)`。
- `crates/wb-shift-core/src/modules/codebuddy_cli/linux_close.rs:82-84,93,114`
  - `83` `process::run_cmd_timeout("kill", &[sig, &pid.to_string()], 10)`；`93` 传 `"15"`、`114` 传 `"9"`，同样无连字符。
- 对照正确口径：`crates/wb-shift-core/src/modules/process/macos.rs:270` 传的是 `"-9"`（带连字符）。

**实测复现**（`logs/dash-kill-repro.txt`）

```
target1=10563 alive=yes
$ /usr/bin/kill 15 10563 (no dash)
kill: (15): No such process
exit=1
target1 alive after: no
target2=10569 alive=yes
$ /usr/bin/kill -15 10569 (dash)
exit=0
target2 alive after: no
```

无连字符时 `kill` 把第一个参数 `15` 当成 PID（不存在）→ 退出码 1、stderr `kill: (15): No such process`；目标进程只是被默认 TERM 顺带杀掉。

**对服务路径的影响（已实测）**：`linux_proc_io.rs:172` 的 `send_signal` 已改为返回 `Result<(), String>`，kill 非零即 `Err` 并上抛；`close_verified` 在第一个目标处 `?` 中断，后续目标不再枚举/处置。实测：

- `logs/post2-service/switch-body.txt`：`{"error":"kill -15 PID 9809 失败: kill: (15): No such process","ok":false}`，HTTP 400；
- `logs/post2-service/` error.log：`variant=cn；kill -15 PID 9809 失败: kill: (15): No such process`，消息归类「关闭 WorkBuddy 被拒绝（Linux，身份无法确认）」；
- 第二个同名变体 9811 因此未被处置（矩阵 #3 未判定）。

**对 CLI 路径的影响（潜伏）**：`linux_close.rs:82` 的 `signal()` 用 `let _ =` 丢弃返回值，不会上抛 Err；但 TERM/KILL 编号同样缺连字符，KILL 升级阶段会失效。R2 修复后这条会暴露，需一并改成 `"-15"` / `"-9"`。

### R2 — Linux CLI 祖先守卫过宽：任意 shell 祖先即判 self-tree 拒绝，未与目标求交

**位置**

- `crates/wb-shift-core/src/modules/codebuddy_cli/linux_proc.rs:124-126`
  ```rust
  if ctx.ancestors.contains(&row.pid) {
      return CliVerdict::Ancestor { pid: row.pid };
  }
  ```
  祖先链上任意 PID 直接判 `Ancestor`，**先于** CLI/宿主身份判定。
- `codebuddy_cli/linux_proc.rs:189`：`CliVerdict::Ancestor => plan.ancestor_hit = Some(pid)`；
- `crates/wb-shift-core/src/modules/codebuddy_cli/linux_close.rs:40-42`：`ancestor_hit` 存在即 `Refused`（零信号、零写入）。

**对照 Windows 正确语义**：`crates/wb-shift-core/src/modules/process/windows/self_guard.rs:95-98`（`self_tree_risk`）只把**目标 PID 集合**与祖先链求交：

```rust
match pids.iter().find(|pid| chain.contains(pid)) {
    Some(pid) => SelfTreeRisk::InTargetTree { target_pid: *pid },
    None => SelfTreeRisk::Clear,
}
```

宿主家族另按映像名单独判定（`host_hit`）。Linux 移植把「祖先在链上」本身当成风险，导致从任何终端/bash 拉起的 `workbuddy-shift switch --force` 都会被误拒。

**专项复现**（`logs/post-ancestor-repro/console.txt`，脚本 `scripts/repro-ancestor-refusal.sh`）

- 合成 CLI 会话 PID 10474（node，argv 含 `@tencent-ai/codebuddy-code/index.js`）；
- 进程树：`10466 bash -c …` → `10467 bash …/repro-ancestor-refusal.sh` → `10470 bash …` → `10474 node …`；
- `--force` 实测：`EXIT=5`，
  ```json
  {"message":"拒绝关闭 CodeBuddy CLI：目标进程 PID 10467 是 WorkBuddy Shift 的祖先进程…",
   "processSnapshot":{"count":1,"pids":[10474],"processes":[{"identity":"node","pid":10474}],"selfTree":"refused"},
   "refused":"self-tree","ok":false}
  ```
  被点名的 10467 是 **bash shell**，不是 CLI 目标；快照里唯一目标 10474 存活；前后文件哈希无账号/state 写入（仅 `.npmrc` 出现，见下注）。
- dry-run 同口径问题：无任何目标时 `selfTree` 仍为 `"refused"`（`logs/post2-cli/A-dryrun.json`）。

**范围说明**：WorkBuddy 服务路径（`process/linux_proc.rs` 的 `plan`）丢弃 `Ancestor` 判定、不据此拒绝；R2 目前只影响 CodeBuddy CLI 关闭路径。

### R3 — core 测试目标在 Linux 编译失败 56 错误（不影响运行时二进制）

**日志**：`logs/07-v2-core-test-compile.log`，`cargo test -p wb-shift-core --no-run` EXIT=101。

- E0061 ×13 / E0308 ×13：`process/windows/tests/self_guard.rs:106/108/110/121/125/126/133/506/509/510/514/515/524/525/528/542/551/552` 仍按旧两参签名调用 `ancestor_chain(pid, &snapshot)`；
- E0659 ×16：`ancestor_chain` 名字在 glob 导入间歧义（Linux io.rs 重导出的 0 参版本与 windows self_guard 版本）；
- 其余 E0624/E0599 为连带类型错误。

运行时库与 server 二进制已编译通过；单测在 Linux 上未执行。建议修完 R1/R2 后让测试目标一并在 Linux 工具链下编过。

## 四、证据缺口与环境限制（按既定口径）

1. **systemd user unit 不可用**：容器无 user D-Bus / systemd，`systemctl --user status` 报 No such file or directory。改用 `setsid` + `respawn-loop.sh`（每 3s 按记录 PID 检查、不在则重启）模拟 `Restart=always` 的退出-重启节奏；**无 unit、无 journald**，日志为脚本自记 `respawn.log`。
2. **真实上游 429 触发自动轮换决策无法端到端复现**：代码无按账号覆盖 base URL 的入口（domain 仅用于档位兜底），本地 stub（127.0.0.1:48099）接不进账号请求链。已验证口径：轮换未启用时配置门控直接返回 `disabled`、不发出站请求；服务持续监听、状态文件 sha256 不变（矩阵 #5）。
3. **Unknown 候选（exe 不可读 + argv0 命中目标名）拒绝路径未覆盖**（矩阵 #11）：容器内同用户 `/proc/<pid>/exe` 均可读，造不出不可读候选。
4. **无桌面环境**：`shots/` 为 `script(1)` 终端转录（非桌面截图），含服务在跑 / 端口在听 / 请求结果 / 进程树同屏记录：`shots/post-service-live.txt`。
5. **`.npmrc` 说明**：拒绝/失败路径下沙箱出现 `~/.npmrc`（`prefix=${HOME}/.npm-global`），账号库、credential-events、`.codebuddy-rotate/state.json`、会话注册表哈希均未变化；该 `.npmrc` 非账号状态写入，未计入凭据/会话变更。

## 五、关键证据索引

- 改前端到端自匹配/自我终止：`logs/baseline-serve/`（`switch-e2e.txt`、`pgrep-self-match.txt`、`sha256-before/after-switch.txt`）
- 改前 CLI：`logs/cli-baseline-dryrun-*`、`cli-baseline-force-*`、`cli-baseline-ancestor.txt`
- 改后服务面：`logs/post2-service/`（首轮 `logs/post-service/` 为 launcher 夹具布局修正前记录，对照保留）
- 改后 CLI 面：`logs/post2-cli/`（首轮 `logs/post-cli/` 为 helper 未安装时的 EXIT=4 记录，对照保留）
- 祖先专项复现：`logs/post-ancestor-repro/`
- respawn 循环：`logs/post-respawn/`
- 信号 dash 复现：`logs/dash-kill-repro.txt`
- 构建/测试日志：`logs/06-v2-build.log`、`logs/07-v2-core-test-compile.log`
- 夹具与脚本：`fake/`、`fakecli/`、`fake-launcher/`、`scripts/`、`snap-files.sh`、`snap-procs.sh`、`respawn-loop.sh`

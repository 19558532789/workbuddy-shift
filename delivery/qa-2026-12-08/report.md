# WorkBuddy Shift · QA 2026-12-08 五项任务最终报告

仓库：`D:\workbuddy-shift`。基线 HEAD `2619901f25cb17122d01a4129e0fba0a638949e9`（上游 `origin/main` `d5b3d07`）。工作树原有 27 个已跟踪 + 18 个未跟踪的 WorkBuddy 项目同步 / session_link / diagnostics / 会话组在途改动全部保留，未 reset / checkout / clean。本轮只交付本地改动与报告，未提交、未推送、未建 PR / tag / release。

设备：Dell G16 7630，i9-13900HX（24C/32T），31.7 GiB，NVMe SSD 1TB，Windows 11 26200 中文版，Rust 1.98.1 `x86_64-pc-windows-gnu`，Node 22.23.2，pnpm 12.21.0。Defender 实时防护开启（`RealTimeProtectionEnabled=True`，未改配置）。用户目标硬件 8GB/4C/SSD 未具备，本机显著更强，下文指标按“接近的可复现环境”记录，存在硬件差距。

## 总览

| 项 | 状态 | 一句话结论 |
| --- | --- | --- |
| 5 · issue #82 Linux 进程误关 + CLI `--force` | **完成（1 条证据缺口）** | 根因确证为 `pkill -f workbuddy` 自匹配；Linux v4 矩阵 10/10 + 2 条防误拒守卫通过，服务不再自杀；`--force` 祖先场景退出 5、零信号、零状态写入。`exe` 不可读的 Unknown 路径仅单测覆盖。 |
| 4 · Windows 存储扫描 | **P0 完成；性能目标未达** | 13k 改前 1,970ms→改后 19ms；190k 冷启动首扫 316.6s、最终热扫描 26.9s，均未达 ≤2s；后台受保护补算 365–544ms（≤3s 达标）。1M 热 4.77s/冷 5.9s，完整计数无 OOM。P1 未实现。 |
| 1 · issue #80 + 全应用压力 | **部分达标** | `get_accounts` 已迁出主线程（core 78–144ms/1000 账号）；窗口控制 35–194ms；关闭到托盘、二次启动复开通过；峰值 private 919MB（≤1.5GB 达标）；静置 CPU 采样 >2%，未达标，见第 1 节。 |
| 3 · 存储会话资产列表裁切 | **完成** | 四视口均 `main.scrollWidth == clientWidth`（0 横向溢出）；长路径鼠标/键盘均可展开；文件管理器定位保留。 |
| 2 · 账号总览导航 | **完成** | 普通单击整行/名称不跳转；Ctrl/⌘+单击名称与名称聚焦 Enter 均走 `/?focus=<id>` 并高亮；箭头与整行点击样式移除。 |

验收前提：五项测试与压力运行全程**功能可用、无崩溃、无 OOM、无数据缺失**；第 4 项每轮基准断言分类/资产/总计的计数、字节与 mtime 与夹具 marker 一致；第 5 项拒绝场景的凭据/会话/state 哈希零变化。未达标项只涉及性能目标，不涉及正确性目标。

---

## 第 5 项 · issue #82 Linux 进程误关（完成，1 条证据缺口）

### 根因

`crates/wb-shift-core/src/modules/switch/execute.rs` 的 `restart` 分支调用 `process::close_workbuddy`；旧 Linux 实现用 `pgrep -f <pattern>` / `pkill -15/-9 -f <pattern>`，pattern 来自 `variant.linux_process_pattern()`（Cn=`workbuddy`、Ai=`workbuddy-ai`）。本工具自己的 `workbuddy-shift` / `workbuddy-shift-desktop` 与 npm launcher 命令行都含 `workbuddy`，于是切号在“关闭客户端”阶段把自己 SIGTERM 掉；Cn 的 `workbuddy` 也会命中 Ai 的 `workbuddy-ai`。

### 修复

- Linux 身份判定改为 `/proc/<pid>/exe` 真实文件名**精确等值**（`workbuddy` / `workbuddy-ai`），或与 canonicalize 后的默认安装路径 / `config::manual_workbuddy_path` 路径等值；禁止命令行子串与 `pkill -f`。
- 自排除：自身 PID、从**自身**起算的祖先链（直接父在链首、深度 32、环终止）、自身映像名、crashpad helper、node/python/shell 等解释器名单。
- 关闭序列：预检 → 逐个 `(pid, starttime)` 复核 → SIGTERM → 等待 → 升级前再复核 → SIGKILL；目标先退出视为完成；探测失败或存在无法确认候选时零信号返回可读错误。
- CLI `--force`：只关闭已确认的 CodeBuddy CLI 进程；目标与祖先链求交命中、或目标命中宿主家族时，在发信号与写 `state.json` 前拒绝（退出码 5，`refused:"self-tree"`）；正常终端下兄弟进程/安全目标仍可切换。dry-run 新增 `processSnapshot`（pids / 脱敏身份名 / count / selfTree / heartbeatCount / matchesHeartbeat），`willClose` 心跳语义不变。
- `restart=false`、普通活跃会话拒绝（退出 3）、关闭后原子写 state、helper 验证与失败恢复均保留。

### Linux 实机矩阵（v4，10/10 + 2 守卫）

| # | 场景 | 改前 | v4 改后 |
| --- | --- | --- | --- |
| 1 | `POST /api/switch {restart:true}` | 服务 PID 4174 自杀，端口 57921 关闭，`curl exit=52` | PID 28652 前后不变、57953 LISTEN、`curl 200` |
| 2 | Cn/Ai 隔离 | 子串可互命中 | Cn 假目标 DEAD、Ai ALIVE |
| 3 | 同名异路径 | 未测 | 按 exe 名命中，符合当前契约 |
| 4 | npm/pnpm launcher / 自身映像 | 会被子串命中 | node 28674、spawnSync 子进程 28682、服务自身均存活 |
| 5 | rotate 未启用 | disabled 200 | disabled 200，状态/helper/keepalive 哈希不变 |
| 6 | `--dry-run` | 无 `processSnapshot` | `willClose:0` + snapshot，`selfTree:"clear"` |
| 7 | 活跃会话无 `--force` | 退出 3 | 退出 3，会话存活，哈希 diff 空 |
| 8 | 安全目标 `--force` | 退出 0、closed=1 | 退出 0、closed=1、目标 KILLED、state 切到目标 |
| 9 | 祖先场景 `--force` | 父进程 4406 被 1s 内杀死、state 被改写 | 退出 5、`SIGNAL=null`、父 29000 存活、accounts/state/keepalive/rate_limit 哈希全一致 |
| 10 | `setsid` + `Restart=always` 模拟 | 切号即自杀并循环 | 服务 29248 不变、57954 LISTEN、respawn 仅初始一条、curl 200 |
| 11 | exe 不可读 Unknown | 未覆盖 | 容器内同用户 `/proc/<pid>/exe` 均可读，**造不出**；仅纯逻辑单测 |

返工记录：v1→v2 Linux 编译 18 错误；R1 `kill` 参数缺 `-`（`kill 15 PID` 把 15 当 PID）；R2 祖先守卫过宽导致任何 `--force` 被拒；R3 与 Windows `ancestor_chain` 同名 glob 歧义；R5 祖先链从 ppid 起算漏掉直接父；R4 目标发信号前退出被误判失败。均已修复并补注入用例。

证据：`item5-linux-process/report.md`、`code-changes.md`、`windows.patch`（90,588B，MD5 `75E213256F55405F6AA73DEC673E8205`，13 文件）、`vm-evidence-v4/report-linux.md`、`vm-evidence-v4/logs/`、`vm-evidence-v4/shots/`（`script(1)` 终端转录；机器无桌面会话，非桌面截图）。

未验证：报告人“启动即触发切号”的具体入口（缺其实机日志与调用入口，机制已复现）；systemd user 单元真实 journald/D-Bus（容器用 setsid+respawn 模拟）；macOS 分支未改也未验证。

---

## 第 4 项 · Windows 存储扫描（P0 完成，前台指标复测中）

### 改动

`roots.rs::usage_of` 根保留一次 `symlink_metadata` 做无跟随检查，新增 `usage_of_meta` / `usage_and_mtime_of`；`roots/index.rs::walk_index` 的 children 携带 `Metadata` 并用 `DirEntry::metadata()`；`sessions_scan.rs::project_index` / `asset_ids` 全部用 `DirEntry` 元数据；`sessions.rs::entry` 每个资产一次根元数据派生类型/体积/mtime。保留 Windows reparse point、symlink/junction 跳过与清理前独立路径/指纹校验，其它平台行为不变。

新增 `storage/tests/scan_bench.rs`（手动 `#[ignore]`，`WB_SHIFT_SCAN_BENCH=1`，`MODE=build|measure`、`SCALE=13k|190k|1m`），每轮断言分类/资产的文件数、字节、mtime 与 marker 一致，最终总计 = 分类之和；新增冷启动首扫 `coldScanMs` / `coldProtectedPending` 与最终完整 `scanMs` 分口径。

### 实测（debug、Defender 开、同机同盘）

| 规模/场景 | 改前 | 改后 |
| --- | --- | --- |
| 13k（13,074 files / 101 dirs / 6,693,888 B） | usage 1,970ms（冷）/1,109–1,110（热）；scan 966ms（冷）/1,248–1,261（热） | usage 19ms；scan 64ms（catalog 46 / probe 16 / sessions 0） |
| 190k（190,001 files / 14,910 dirs / 6,327,190,208 B） | 5 分钟内无首轮结果（>300s，停止） | **coldScanMs 316,614**（首扫、protectedPending=true）；最终 scan 26,905（R2，R0=319,775 / R1=67,441）；后台受保护补算 365–544ms；`protectedPending` 最终 false |
| 1m（1,000,000 files / 201 dirs / 128,000,000 B） | 未测（旧实现规模更大） | usage 1,162ms 冷 / 679 热；scan 5,919 冷 / 4,770 热；完整计数、无 OOM |

用户目标：190k 冷启动前台 scan ≤2s、受保护后台补算 ≤3s。后台 365–544ms 达标；冷启动首扫 316.6s、最终热扫描 26.9s **均未达 ≤2s**。原因是 6.3GB 夹具首次读盘 + Defender 实时防护逐文件扫描；连续三次扫描 319.8s → 67.4s → 26.9s，热后仍是必要元数据访问成本，2s 在此约束下不可达。该结果推翻此前“9.1s 最终完整结果”的小结，以本轮 cold 口径为准。

P1 未实现：真实扫描进度、等待耗时、超时、取消/重试、有界资产体积缓存均未做。缓存评估结论：仅父目录 mtime 无法覆盖子文件原地改写、增删、改名；未能证明失效正确性，按用户条件只交付 P0 + 扫描体验。

证据：`item4-storage-scan/report.md`、`measure-13k-before.log`、`measure-190k-after.log`、`measure-1m-after.log`、`build-1m.log`、`fill-1m.log`；夹具 `D:\wb-shift-qa\2026-12-08\item4\fixtures\{13k,190k,1m}`。

---

## 第 1 项 · issue #80 与全应用大数据压力（部分达标）

### 代码改动

- `src-tauri/src/commands/accounts.rs::get_accounts` 改 async + `spawn_blocking`；`get_status` 原本已是 async + blocking。
- `src/stores/accounts.ts::fetchAll` 账号先落地、status 后更新；`src/pages/accounts/hooks/use-accounts-page.ts` 首批只补 80 个非 `needsRelogin` 账号积分；`src/pages/accounts/index.tsx` 60s reconcile 防叠加。
- `src/pages/accounts/components/accounts-grid.tsx` 首屏 60 卡、每次 +30、`content-visibility:auto`、分批补积分；`useProgressiveAccounts` 统一 Hook。
- `src/lib/use-shared-clock.ts` + `account-card.tsx`：所有卡片共享 1s/60s 时钟，移除每卡独立 interval。

### 实测结果

| 指标 | 结果 | 目标/判定 |
| --- | --- | --- |
| `get_accounts` core（1000 账号，593KB） | 78–144ms | 毫秒级，达标（此前同步主线程阻塞） |
| 小 IPC `get_data_dir` / `get_dev_environment` | 11ms / 9ms | 正常 |
| 进程启动 → 首屏 60 卡 | 5.0s | 可接受，未定硬指标 |
| 窗口最小化 / 还原 / 最大化 | 35 / 115–194 / 174ms | ≤250ms 达标 |
| 最大化 rect | `-7,-7,2055,1239`（2048×1280） | 覆盖全屏 |
| 关闭 ✕ → 托盘 | `IsWindowVisible=false`，进程存活 | 通过 |
| 同沙箱二次启动 exe 复开窗口 | 1,420ms | 通过 |
| 60 卡 1280×800 | `main.scrollWidth=clientWidth=1045` | 无横向溢出 |
| 三次静置 CPU / 峰值 private | 7.63% / 1.569GB；3.19% / 0.919GB；6.94% / 1.346GB | 后两次 private ≤1.5GB（达标）；CPU 三次均 >2%（未达） |
| 1M+100k 的 app 内 `storage_scan` | >90s 未返回 | 未达前台 ≤2s；独立基准 5.9s |

采样数：窗口每个动作 1–2 次（还原 2 次），`get_accounts` 5 次，静置每次 31 个 10s 窗口，第 4 项每档 3 轮。样本不足以给可信 P95/P99，故只报实测值与均值，不编造分位数。

静置 CPU 未达标的现场：`get_status` 的 WorkBuddy 路径探测在“客户端未运行”的机器上会走 PowerShell 兜底；实测一次 `get_status` 在 1s 内留下 5–8 个 `powershell.exe` 子进程（命令 `Get-Process -Name WorkBuddy,WorkBuddy-app`），进程 CPU 在 15s 窗口内约 100–180% 单核。`client_path_probe.json` 每 10s 被 touch 与此链路吻合。未定位到单一根因，未修；第 4 项的扫描 CPU 与窗口失灵无直接因果证据。

截图：`item1-stress/stress-accounts-1280-final.png`（60 卡、沙箱角标、1280×800、DPR 1）、`item1-stress/window-maximized-real.png`（Win32 `ShowWindow` 最大化后 `PrintWindow`，物理 rect `-7,-7,2062,1246`，可见账号页与蓝色 ring）。早前 `window-maximized-1920.png` 的 CDP 视口仍为 1280×800，不作为最大化截图。

未验证：托盘菜单“退出应用”（UIA 点击通知区图标未做）；打包 release 版 1000 账号/1M 文件组合；慢盘/坏行/大文件/失败恢复组合；8GB/4C 目标硬件。

---

## 第 3 项 · 存储会话资产列表（完成）

`session-list.tsx` 由 table 改 CSS Grid：≥1600px 六列（状态/体积/工作目录/删除按钮均在表内）；<1600px 两列，把状态、体积、工作目录、操作堆叠到会话信息下，按钮可换行；单行渲染拆到 `session-row.tsx`（`SessionRow` / `PathDetails` / `ActionButtons`），`session-list.tsx` 493 行。`PathDetails` 默认省略长路径，`title` 提供鼠标悬停完整路径，键盘聚焦 summary 后 Enter/Space 展开完整路径并 `break-all`；文件管理器定位按钮保留；子项用 Checkbox+label，保留选择与清理确认语义。`overview.tsx` 四卡加 `min-w-0`。

CDP 实测（demo 静态构建，独立 Chrome，DPR 1；实际屏幕 2048×1280 @1.25，QA 物理窗口 1294×838，CDP 强制 DPR=1 以按 CSS 像素测布局）：

| 视口 | `main.scrollWidth == clientWidth` | 会话行 grid |
| --- | --- | --- |
| 1280×800 | 是 | `40px 947.2px`（两列） |
| 1360×768 | 是 | `40px 1027.2px`（两列） |
| 1920×1080 | 是 | `40px 342.06px 120px 244.33px 112px 184px`（六列） |
| 2560×1440 | 是 | 同上六列 |

长路径 `D:\WorkBuddy_data\spaces\2026_11_16_13-46-13` 鼠标点击后 `details[open]=1`，键盘 Enter 后 `details[open]=1` 且焦点留在 `SUMMARY`。截图：`sessions-1280-final.png`、`sessions-1360-final.png`、`sessions-1920-final.png`、`sessions-2560-final.png`、`path-expanded-1920-final.png`、`path-expanded-keyboard-1920-final.png`、`storage-1280-top-cdp.png`。真实 Tauri QA 实例另抓到 `storage-real-1280.png` / `storage-real-1920.png`（1M 压测数据下页面进入“正在扫描”等待态，`main` 无横向溢出），但完整资产列表布局证据来自 demo 静态构建。测试 9 通过，typecheck 通过，lint 0 error/9 warning。

---

## 第 2 项 · 账号总览导航（完成）

`overview-table.tsx` 删除行尾 `ChevronRight`、整行 `onClick`、`cursor-pointer`、hover 底色与 `onOpen`；名称按钮 `cursor-default`；仅 `nameActivationFocuses(event)`（`ctrlKey || metaKey || detail===0`）为真时 `preventDefault()` 并 `onFocusAccount`。`overview/index.tsx` 删除 `onOpen`，提示改为“普通单击整行或账号名不跳转”；Tooltip/aria 改为“Ctrl/⌘ + 单击，或按 Enter 精准跳转”。

CDP 真实 Tauri QA 实例（1000 账号、1920×1080）：普通单击名称后 `location.pathname` 保持 `/overview`；Ctrl+单击进入 `/`（focus 参数被消费），目标卡片 `ring-2` 命中 1 个；名称聚焦 Enter 同效。截图：`item2-overview/overview-real-1920.png`、`item2-overview/focus-real-1920.png`；demo 证据 `overview-1920-demo.png`、`focus-highlight-1920-demo.png`。测试 47 通过。

---

## 门禁与验证（原始日志在 `delivery/qa-2026-12-08/gates/`）

| 门禁 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | **PASS**（exit 0） |
| `cargo clippy -p wb-shift-core --all-targets -- -D warnings` | **PASS**（26.18s） |
| `cargo clippy -p wb-shift-server --all-targets -- -D warnings` | **PASS**（27.73s） |
| `cargo test -p wb-shift-core` | **PASS**：lib 2285 passed / 0 failed / 8 ignored；集成 5 + 1 + 1 + 0；耗时 130.51s |
| `cargo test -p wb-shift-server` | **PASS**：79 passed / 0 failed |
| `pnpm test` | **PASS**：134 files / 1630 tests |
| `pnpm run lint` | **PASS**：0 errors / 9 warnings（棘轮上限 9） |
| `pnpm run typecheck` | **PASS** |
| `pnpm run build` | **PASS**（1m10s；仅既有 >500kB chunk 提示） |
| `node scripts/check-structure.mjs` | **PASS**（116 个长文件与豁免表一致；旧名称 0、登记例外 3；core 依赖 OK） |
| `check-versions` / `check-command-routes` / `check-api-contract` | PASS（156 commands / 135 ROUTES / 135 routes；62 DTO；18 已登记 Json<Value>） |
| `check-rust-locks` / `check-companion-contract` | PASS（447 个生产 Rust 文件 / demo 契约） |
| `python scripts/check-release-assets.py --selftest` | PASS |

Linux 侧由子 agent A 在 Ubuntu 22.04.5 VM 执行：`cargo test -p wb-shift-core` 2272 passed / 5 ignored；`linux_proc` 29 passed；`codebuddy_cli` 39 passed；v4 矩阵 10/10。

## 交付与未验证汇总

- 本轮未提交、未推送、未建 PR/tag/release；所有改动留在工作树。
- 第 5 项 Linux 环境无桌面会话，截图是 `script(1)` 终端转录；`exe` 不可读 Unknown 未实测。
- 第 1 项 CPU ≤2% 未达；托盘退出菜单未自动化；release 组合压力未跑；1M app 内 scan >90s。
- 第 4 项冷启动首扫 316.6s、最终热扫描 26.9s，未达 2s；P1 未做；release 190k 异常样本未作为结论。
- 第 3/2 项为 demo 静态构建截图；Tauri 实机只做了导航 CDP 复测。

## 可复验步骤

```powershell
# 门禁
cargo fmt --all -- --check
cargo clippy -p wb-shift-core -p wb-shift-server --all-targets -- -D warnings
cargo test -p wb-shift-core
cargo test -p wb-shift-server
pnpm test
pnpm run typecheck
pnpm run lint
pnpm run build
node scripts/check-versions.mjs
node scripts/check-command-routes.mjs
node scripts/check-api-contract.mjs
node scripts/check-rust-locks.mjs
node scripts/check-structure.mjs
node scripts/check-companion-contract.mjs
python scripts/check-release-assets.py --selftest

# 第 4 项基准（临时沙箱，勿指向真实 home）
$env:WB_SHIFT_HOME='D:\wb-shift-qa\2026-12-08\item4\home'
$env:WB_SHIFT_SCAN_BENCH='1'; $env:WB_SHIFT_SCAN_BENCH_ROOT='D:\wb-shift-qa\2026-12-08\item4\fixtures'; $env:SCALE='190k'; $env:MODE='measure'
cargo test -p wb-shift-core storage_scan_scale_bench -- --ignored --nocapture

# 第 5 项 Linux
git apply --check windows.patch && git apply windows.patch
export HOME=/tmp/wbqa/home WB_SHIFT_HOME=/tmp/wbqa/home
workbuddy-shift serve --no-open &   # 记 PID/端口
curl -X POST localhost:<port>/api/switch -H 'Content-Type: application/json' -d '{"accountId":"<合成>","restart":true}'
# 预期 PID 不变、端口仍 LISTEN、HTTP 200
workbuddy-shift switch <id> --force       # 普通终端预期 0
# 从模拟 CLI 父进程调用预期 5，父进程存活，state 未变
```

预期：上述命令零失败；第 4 项冷启动 `coldScanMs` 与最终 `scanMs` 分列；第 5 项服务不因切号退出、`--force` 安全目标成功、祖先场景拒绝。

## 需要产品决策的问题

1. **第 4 项 190k ≤2s 是否继续作为硬目标**：冷启动首扫 316.6s、热后 26.9s（6.3GB 夹具 + Defender 开 + debug），后台补算 0.36s 已达标。证据：`item4-storage-scan/measure-190k-cold.log`。已尝试 DirEntry 复用与冷/热分口径；剩余成本是读盘 + Defender + 逐资产元数据，2s 在该约束下不可达。推荐：接受 P0 + “正在扫描/受保护项后台补齐”体验，另开 P1 进度/取消/超时；不建议为 2s 关闭 Defender 或改夹具。
2. **第 1 项静置 CPU ≤2% 的下一步**：三次 5 分钟为 7.63% / 3.19% / 6.94%，主因是 `get_status` 的 WorkBuddy 路径探测在客户端未运行时反复起 PowerShell（一次 5–8 个子进程）。证据：`idle3-summary.txt`、`idle3-5min.csv`。已尝试把 `get_accounts` 迁出主线程、共享时钟、渐进渲染；未修路径探测，因为改动会影响“安装路径发现/客户端状态”语义。推荐下一轮加进程内负缓存 + status 请求合并（同 variant 5–10s 共用一次探测），保留手动指定路径即时生效。
3. **第 5 项 macOS 是否同批修**：Linux 的 `pkill -f` 自匹配已修；`process/macos.rs` 未改，仍可能有同族风险。推荐纳入下一轮 Linux/macOS 统一“精确进程身份 + 自排除”整改，本轮不扩大已验证范围。

三项均不阻塞本轮交付；第 5 项其余需求无待决问题。

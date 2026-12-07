# WorkBuddy Shift 性能、稳定性与界面修复交接

2026-12-08 更新。此版本延续 [12 月 7 日清单](performance-and-ui-handoff-2026-12-07.md)，保留原任务编号，新增第 5 项。第 4 和第 5 项并行安排为 P0。正文后的执行提示词可以直接复制。

## Issue #82 排查

- 报告来自 Linux、0.9.0 npm/pnpm 安装版，终端和 systemd user 启动均出现切换日志后退出，终端观察到 SIGTERM 对应的退出码 143。报告还描述了单独用 CLI `--force` 切号被中断。当前核对范围为本地 `v0.9.0`（`24dbd2df`）及检视时的工作树（HEAD `2619901f`）。证据来自报告和源码静态对照。 [Issue #82](https://github.com/magicapple123/workbuddy-shift/issues/82)
- `[switch] progress:` 和「正在关闭 WorkBuddy」在 WorkBuddy 桌面账号切换的 `restart` 分支发出。服务端 `POST /api/switch` 走这条链，`restart` 默认开启。轮换入口共用 `run_rotate_cycle`，配置缺失时 `enabled=false`，函数本身也检查开关。启用时执行的是 CodeBuddy CLI 切换。Issue 提到的调用来源尚未取证。 [桌面切号](../crates/wb-shift-core/src/modules/switch/execute.rs#L55) [HTTP 切号](../crates/wb-shift-server/src/api/handlers/accounts.rs#L307) [默认请求值](../crates/wb-shift-server/src/api/dto.rs#L53) [轮换执行](../crates/wb-shift-core/src/modules/rotate/cycle.rs#L7)
- Linux 的运行检测与关闭对整条命令行匹配。国内版模式 `workbuddy` 会命中 `workbuddy-shift` 服务名，也会命中 npm launcher 和平台二进制的命令行，能解释进入 WorkBuddy 关闭阶段后服务收到 SIGTERM。匹配还会覆盖国际版名称。Windows 的自我保护逻辑位于其平台分支。 [Linux 模式](../crates/wb-shift-core/src/modules/variant.rs#L409) [运行检测和关闭](../crates/wb-shift-core/src/modules/process/mod.rs#L395) [npm launcher](../npm/bin/workbuddy-shift.js#L10) [Windows 自我保护](../crates/wb-shift-core/src/modules/process/windows/self_guard.rs)
- CLI `switch --force` 调用 `codebuddy_cli::switch_active_account`。Linux CLI 的进程枚举会排除当前 PID，却缺少调用方祖先检查。若命中的活跃 CLI 是调用方祖先，关进程存在连带中断风险，具体信号链需要隔离实测。建议让身份不明或涉及当前调用链的关闭在写状态前拒绝。保留关进程后提交状态的顺序，避免活进程持有旧凭据而状态已指向新账号。 [CLI 入口](../crates/wb-shift-server/src/cli/switch.rs#L166) [进程枚举](../crates/wb-shift-core/src/modules/codebuddy_cli/switch.rs#L90) [状态写入顺序](../crates/wb-shift-core/src/modules/codebuddy_cli/switch.rs#L276)

## 原任务记录

| 编号 | 问题 | 要求 |
| --- | --- | --- |
| 1 | Windows 卡顿和大数据稳定性 | 跟踪 issue #80，降低资源占用，验证 Windows 8 GB、4 核、SSD 的完整大数据档。 |
| 2 | 账号总览有重复导航 | 移除普通点击和装饰箭头，保留 Ctrl/⌘ 与 Enter 的精准跳转。 |
| 3 | 会话资产列表在小屏和大屏被裁切 | 修复操作列和展开资产的路径展示，保留原有操作。 |
| 4 | Windows 存储扫描长时间加载 | 修复逐文件元数据读取开销，按截图的历史观测构造合成夹具对照。 |
| 5 | Linux 启动后切号过程导致服务退出 | 核验并修复进程误关，分别验证 WorkBuddy 切号、自动轮换和 CLI 强制切号。 |

Issue #80 的窗口症状需单独测量。仓库历史提交 `68277201` 已加主线程看门狗和多项缓存。旧有会话组基准默认覆盖 200/500 组，存储基准覆盖 20,301 个文件。测试规模、结果正确性与端到端范围以本轮执行后的报告为准。 [Issue #80](https://github.com/magicapple123/workbuddy-shift/issues/80) [会话组基准](../crates/wb-shift-core/src/modules/session_groups/tests/perf_r13.rs) [存储基准](../crates/wb-shift-core/src/modules/storage/tests/bench.rs)

## 可直接转发的执行提示词

```text
你是 WorkBuddy Shift 的执行 agent。请在仓库内一次完成下面五项任务，负责代码、回归、实机截图、未达标返工和最终报告。中途自主决定常规实现细节。确有无法解决的阻塞时先完成独立任务，最后附证据和推荐方案向用户提问。

【开工与并行】

- 先读 AGENTS.md、docs/ARCHITECTURE.md、docs/DEVELOPMENT.md、docs/companion.md、scripts/README.md。第 5 项另读 docs/cli.md。记录实时 HEAD、git status 和相关 diff。保留已有 WorkBuddy 项目同步等进行中改动，按文件分配负责人。使用局部补丁，避免回退、清理或覆盖现有工作。需要旧版本对照时使用独立工作目录或已有发布构建。遵守当前工作树和文件操作规则，交付以本地改动和报告为准。
- 先记录可复用的改前基线，再同时启动两条 P0 工作。可用最多三个子 agent。A 负责第 5 项 Linux 进程保护及 CLI/服务回归。B 负责第 4 项 storage core、存储基准及后续 P1 后端。C 负责第 3、2 项及 P1 前端。主 agent 负责第 1 项、共享契约与文档、集成和最终验收。C 可以在对应界面基线完成后开始，Linux 修复和 Windows 存储压测互不等待。共享文件由主 agent 协调后串行改，正式计时在同一台机器上顺序执行。
- 测试使用 WB_SHIFT_HOME 指向临时沙箱，并核实客户端目录、helper、缓存和探测范围也已隔离。测试记录和截图使用合成账号、会话、目录和日志。Linux 关进程验证在独立 VM 或已确认隔离的 PID 命名空间中执行，只对测试启动并核实身份的子进程发送信号。禁止对实际用户数据、服务和第三方进程做试验。保持两个宿主的对应契约、默认 Linux 回环监听与 Host/Origin 校验。本轮交付为本地改动与报告，提交、推送、PR 和发布仍按仓库授权规则执行。

【第 5 项 · P0 · 修复 issue #82 的 Linux 进程误关】

1. Issue https://github.com/magicapple123/workbuddy-shift/issues/82 报告 0.9.0 npm/pnpm 版在 Linux 终端或 systemd user 单元启动后出现 WorkBuddy 切换日志，随后服务收到 SIGTERM，端口关闭。v0.9.0 和当前代码中的日志都来自 crates/wb-shift-core/src/modules/switch/execute.rs，在 restart 分支调用 process::close_workbuddy。同一 core 下的 process/mod.rs 用 variant.rs 的 workbuddy / workbuddy-ai 模式搜索整条命令行，再关闭命中的进程。国内版会匹配 Shift 服务、平台二进制和 npm launcher，且可能把国际版识别为国内版。启动后实际请求来源仍待定位。rotate/cycle.rs 在配置缺失或未启用时返回 disabled，启用时只调用 CodeBuddy CLI 切换。把 /api/switch、/api/rotate/run 和 CLI switch 分开记录，按需以脱敏的入口和结果日志追溯来源，日志使用固定标签与计数。
2. Linux 的 is_workbuddy_running、close_workbuddy 和关闭后的存活校验共用按档位验证进程身份的逻辑。以可执行文件路径等证据核对已支持的默认安装、手动安装及有依据的实际进程形态。任意命令参数或目录里的同名字样都不能把无关进程纳入目标。筛掉 Shift 自身及 npm/pnpm launcher、调用方祖先和无关进程。关闭前完成目标预检，只对核实身份与归属的具体目标逐个优雅关闭，等候或升级前再次确认还是同一进程。处理 PID 复用、目标已退出和探测失败。涉及可能的目标且无法确认安全时返回可读错误。保留国内/国际互不影响、真正客户端的正常关开流程，以及 restart=false 的现有行为。
3. 独立审计 crates/wb-shift-core/src/modules/codebuddy_cli/switch.rs 和 crates/wb-shift-server/src/cli/switch.rs 的 --force 路径。原 CLI 的 dry-run 计数来自心跳登记，需用实际进程快照另行核对终止目标。force 只允许关闭已确认的 CodeBuddy CLI 进程，涉及调用方祖先或宿主时在任何信号以及状态写入前明确拒绝。独立终端可照常对安全目标切换。保留已有 dry-run、普通活跃会话拒绝、关闭后原子写状态、helper 验证和失败恢复语义。拒绝时账号、凭据、会话和 CLI state 内容保持一致，关闭计数反映实际结果。activeAccountId 继续在安全关闭后提交。复用已有切换互斥和锁顺序。只有证据表明仍存在独立的跨重启重试问题时，才评估持久化操作记录。
4. 先用注入的进程表和信号记录器覆盖误命中及拒绝，再用受控子进程测正常路径。覆盖仅 Shift 在跑、国内/国际并存、npm/pnpm 包装器、命令参数含同名、调用方位于 CLI 祖先树、目标退出与 PID 复用。实机测 Linux 裸二进制、npm/pnpm 入口、systemd user 单元反复启动。确认 429 夹具且轮换未启用时服务持续监听、状态无变化，显式轮换返回 disabled。正常显式切换期间及之后服务 PID 和端口仍在，CLI 拒绝时零信号和零业务写入，安全目标可完成真实切换。记录入口、PID/服务状态、HTTP 状态、退出码、状态文件比对及终端或 WebUI 截图。Windows/macOS 原有流程执行相关回归。若报告人现场的启动触发仍无法复现，在报告中单独注明。

【第 4 项 · P0 · 修复 Windows 存储扫描长时间加载】

1. 用户提供的历史观测为约 19 万文件时 GET /api/storage/scan 超过 10 分钟未返回，桌面 CPU 超过约 70%。样本包含约 22,000 个 projects 文件（约 6 GB）、13,000 个 file-history 文件、约 150,000 个受保护目录文件。13,074 个文件中，单次枚举约 0.29 秒，逐路径 symlink_metadata 40 秒只走约 10,500 项，DirEntry::metadata 约 0.28 秒。这些数据用于设计对照，报告另列本轮实测。
2. 对 crates/wb-shift-core/src/modules/storage/ 下的 roots.rs::usage_of、roots/index.rs::walk_index（含入口枚举）、sessions_scan.rs::project_index / asset_ids 改用 read_dir 的 DirEntry 元数据。根路径维持必要的无跟随检查，遍历时复用已取得的元数据。sessions.rs::entry 对同一存在资产一次获取根元数据，同时派生类型、体积和 mtime，子目录递归只统计其内容。保留 Windows FILE_ATTRIBUTE_REPARSE_POINT、symlink/junction 跳过规则、其它平台行为及清理前独立的路径和指纹校验。
3. 用小规模与约 13,074、190,000、1,000,000 项合成文件树，同机同盘、同 Defender 实时防护配置、同计时口径测改前改后。记录冷热缓存、确切文件和目录数、总字节、磁盘 I/O、CPU、内存和元数据调用次数。验证普通文件、目录、链接/重解析点、缺失与遍历中消失项、不可读目录。对照分类与资产的 count/bytes/mtime、状态和最终总计。约 190k 场景的工程目标为冷启动前台 scan 返回 ≤2 秒，受保护目录后台实际补算 ≤3 秒（用户截图中的改前观测约 4 分 25 秒）。按现有 protectedPending 语义分别计时，并验到最终完整结果。百万项用于规模和稳定性验收。稀疏数据只用于元数据扫描，日志解析测试使用实际有效的多 GB 合成内容。
4. P0 稳定后完成 P1 的真实扫描状态、等待耗时、超时/取消和重试。取消贯通前后端，后端遍历协作停止，迟到结果和半成品不得进入缓存。若新增进度/取消接口，保持既有调用兼容，core、Tauri、HTTP、前端 ROUTES/类型与契约测试一起更新。会话资产体积的有界持久化缓存按实测收益评估，须验证子文件原地改写、增删、改名、重启等失效行为。仅父目录 mtime 不足以证明缓存新鲜。不能保证正确时交付 P0 和扫描体验，附缓存评估结果。

【第 1 项 · issue #80 和全应用大数据压力验证】

- 在 Windows/Tauri 上分别测窗口消息循环、WebView 渲染、CPU、内存、I/O 和 IPC。重点核对 get_accounts 同步读取账号与审计、账号页每 60 秒重读、其它阻塞 command，以及预热与扫描并发。验证普通和最大化窗口的最小化、还原、关闭隐藏到托盘、托盘退出。外部结束进程仅用隔离测试实例单独验证。依据 trace 判断现象是否同因。
- 按数据定位优化账号卡片、总览、展开会话树和各项目会话组的重渲染、定时器和响应体体积。候选措施包括分离阻塞工作、合并重复请求、可见范围渲染、按需查询、有界缓存和任务并发限制。保留筛选、选择、深链定位、会话同步、统计、保活和后台任务的实际功能。禁用功能、漏计、隐藏慢操作或把测试数据规模做成产品硬上限均不合格。
- 用户确认的目标环境是 Windows、8 GB RAM、4 核、SSD。完整压力档至少为 1,000 个账号、100,000 条会话记录、1,000,000 个实际文件项和多 GB 日志。搭建可复现的快速 PR 档和显式运行的完整压力档。本轮要实际运行完整档，分别测单维和组合负载、冷/热、持续与并发、慢盘/坏行/大文件和失败后恢复。限制工具消耗并先核对盘空间。工程默认目标为普通交互 P95 ≤100ms、窗口控制 ≤250ms、无超过 5 秒的主线程停顿、最大档主进程与 WebView 子进程合计峰值 private bytes ≤1.5GB、预热后静置 5 分钟平均 CPU ≤2%。记录实际配置、各场景采样数、P50/P95/P99、峰值内存、CPU 与 I/O 及正确性断言。目标设备缺失时使用尽可能接近的运行环境并说明差距。以无崩溃、无 OOM、无数据缺失和完整交互功能为验收前提。

【第 3 项 · 存储管理 → 会话资产列表裁切】

在 src/pages/storage/session-list.tsx 修正列宽及内容溢出。大屏从表内看到完整状态、体积、工作目录和删除按钮。窄窗口把这些信息或操作换行、堆叠在会话信息下，操作全部可达，整页不横向溢出。长资产路径可以省略显示，提供能用鼠标和键盘查看完整路径的入口，并保留文件管理器定位。用长路径、含与不含文件、展开与收起、分组、客户端运行时禁用等状态回归，保留现有选择和清理确认语义。

【第 2 项 · 账号总览跳转】

在 src/pages/overview/overview-table.tsx 和页面装配中去掉整行和账号名称的普通鼠标单击跳转，移除行尾装饰箭头和整行可点击视觉样式。Ctrl 单击名称或 macOS 的 ⌘ 单击名称仍走 /?focus=<id>，切到正确档位、滚动并高亮对应账号。聚焦名称后按 Enter 执行同一跳转。更新提示、说明和受影响测试，保留其它账号页入口。验证普通点击、快捷键、键盘和定位高亮。

【实机验收、返工和最终报告】

- 每项完成后在对应真实宿主独立验证。Windows 应用截图包括改前改后和压力运行现场。存储 UI 至少检查 1280×800、1360×768、1920×1080、2560×1440 等效窗口和不同 Windows 缩放，记录实际视口与 DPI。Linux 第 5 项附实际 CLI、服务或 WebUI 截图及文本日志。截图用来展示可见行为，计时、资源占用和状态一致性用原始数据证明。输出到唯一 QA 目录，遵守项目文件规则。
- 运行 AGENTS.md 和 docs/DEVELOPMENT.md 对应的 fmt、clippy、core/server 测试、受影响前端的 pnpm test、lint、typecheck、build，以及路由、DTO、结构和其它适用门禁。分开列出 Linux 与 Windows 实测。证据缺失或指标不达标时继续诊断、修复并重跑对应场景及受影响回归。真实外部条件缺失时保留证据并完成其余任务，在最终报告列为未验证。
- 最终给出五项完成状态、关键改动和文件、设备/系统/构建、数据矩阵、改前改后原始指标、测试和门禁结果、返工记录、截图及数据路径、用户可照做的逐步验证与预期结果。明确剩余问题及证据。仅在已尝试合理方案仍需用户拍板时，报告末尾给出具体问题、影响、已尝试方案和推荐选项。
```

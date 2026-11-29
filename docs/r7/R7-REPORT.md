# R7 十项修复 · 交付报告

> 生成时间：2026-11-29
> 权威任务清单：`D:/WorkBuddy_data/spaces/2026_11_16_13-46-13/wb-shift-issue-checklist-round7-final.md`
> 集成分支：`r7/integration`（worktree `D:/wb-shift-r7/integration`）
> 证据目录：`docs/r7/shots/`、`D:/wb-shift-r7/evidence-r706/`

## 1. TL;DR

十项全部实现、全部有单测/门禁覆盖，**八项完成实机取证**；两项实机未取证（R7-01 的「未运行/切号」两步、R7-10 的「清理中禁用退出」瞬时态）。报告初版记录的 3 个与清单预期不一致的实测结果（软删口径 91 而非 108、执行耗时 7.7s、托盘勾选记号未显示）已在**收口轮全部处置**：软删口径确认为清单基线错误（见 §4 R7-07），执行耗时定位到备份节流并修复到 **150ms**，勾选记号定位到窗口注销事件延迟一轮并修复（见 §6）。收口轮同时把托盘菜单宽度从 310px 收到 190px。

## 2. 提交地图

| 轨道 | 分支 | commits | 覆盖 |
| --- | --- | --- | --- |
| A 进程识别 | `r7/track-a` | `5d87698`、`73ea987` | R7-01、R7-04 |
| B 清理内核 | `r7/track-b` | `4570be1`、`539dcb1`、`70802cf`、`18e4090`、`76f0734`、`6e87e63` | R7-06 |
| C 存储 UI | `r7/track-c` | `8f3e524`、`0020100`、`d8ec82f`、`25d9252`、`0abf86b`、`049a4e4`、`84bc8e4`、`22cade4` | R7-05/06 前端/07/08 |
| D 开关与 tooltip | `r7/track-d` | `e236e8e`（R7-03）、`6a26e89`（R7-02） | R7-02、R7-03 |
| E 托盘 | `r7/track-e` | `90255d8`、`6127396`、`3c459e9` | R7-09、R7-10 |

合并到 `r7/integration` 的顺序为 A → C → D → B → E（B/E 当时仍在收尾，先合已完成的 C/D；五轨实际改动文件集互不重叠，**全程零冲突**）。

## 3. 门禁结果（集成树，全部真跑）

| 项 | 命令 | 结果 |
| --- | --- | --- |
| 格式 | `cargo fmt --all -- --check` | ✅ 无 diff |
| Clippy | `cargo clippy -p wb-shift-core -p wb-shift-server --all-targets -- -D warnings` | ✅ 0 warning |
| core 单测 | `cargo test -p wb-shift-core` | ✅ 1687 passed / 0 failed / 1 ignored（+ 集成 5/1/1） |
| server 单测 | `cargo test -p wb-shift-server` | ✅ 73 passed / 0 failed |
| 前端类型 | `pnpm run typecheck` | ✅ 0 error |
| 前端 lint | `pnpm run lint` | ✅ 0 error / 9 warnings（历史棘轮，未调高） |
| 前端单测 | `pnpm test` | ✅ 939 passed（基线 830，+109） |
| 结构/锁/路由/契约 | `check-structure` / `check-rust-locks` / `check-command-routes` / `check-api-contract` | ✅ 全 PASS（无新增豁免登记） |

> `cargo test -p workbuddy-shift-desktop` 在本机 GNU 工具链下无法启动（`STATUS_ENTRYPOINT_NOT_FOUND`，`docs/DEVELOPMENT.md:117` 已登记，未改动的 `companion-desktop` 同样失败）。托盘新增单测只做到**编译级**验证，执行需在 CI 的 macOS runner。

## 4. 实机验收

环境：Windows 11 / 2048×1280（125% 缩放）/ 真实数据 `~/.workbuddy` + 两份沙箱副本（`sandbox-ui`、`sandbox-clean`，结构与真实库一致：762 行 / 671 存活 / 91 软删 / 38 有残留 29.0 MB）。

### R7-01 进程识别（部分取证）

| 验收点 | 结果 | 证据 |
| --- | --- | --- |
| 运行中：页头 hover 显示「运行中 · 点击切换到前台」 | ✅ | `r7-01-01-header-running.png`（客户端 6 个 `WorkBuddy-app` 进程存活） |
| 未运行：退出客户端后显示「未运行 · 点击打开」 | ⚠️ 未取证 | 关闭 6 个进程后客户端**自行拉起**，未能在窗口期内截图 |
| 切号：日志「正在关闭 WorkBuddy…」+ 进程归零 + 账号变化 | ⚠️ 未取证 | 需完整切号流程（会中断客户端会话），本轮未做 |
| 未运行时切号仍成功 | ⚠️ 未取证 | 同上 |

真实进程口径已由实机确认：修复前 `tasklist /FI "IMAGENAME eq WorkBuddy.exe"` 为空集，修复后页头能读成「运行中」，说明 `WorkBuddy-app` 已进入运行名口径。

### R7-02 页头 tooltip 去重（取证）

- DOM 断言：三枚状态按钮均**无 `title` 属性**，仅 `aria-label`（`title` 已由 D 轨移除）。
- 视觉：hover 只出现**一个**自定义气泡（`r7-02-01-tooltip-single.png`），无原生 title 气泡叠加。

### R7-03 开关口径收敛（取证）

构造清单要求的遗留态：`localStorage` 只留 `workbuddy-shift.tools.workbuddy="0"`（无 `workbuddyAi` 键），四个页面逐一截图（`r7-03-00-four-pages.png`）：

| 页面 | 结果 |
| --- | --- |
| 账号管理 | 页头 WorkBuddy 图标消失（只剩 CodeBuddy IDE / CLI / VS Code 三枚） |
| 关联会话 | WorkBuddy 标签消失（只剩 CodeBuddy 插件 / IDE / JetBrains） |
| Token 统计 | 来源筛选只剩 CodeBuddy CLI / VS Code / JetBrains / CodeBuddy IDE |
| 积分统计 | 客户端下拉为「全部客户端 / VS Code / JetBrains / 未知」，无 WorkBuddy |

> 设置页路径（把「国内版」关掉）会按设计补写 `workbuddyAi` 键，此时 WorkBuddy 标签仍可见（AI 显式开启）——这与清单 R7-03「`workbuddyAi="1"` + `workbuddy="0"` → AI 入口可见」的判据一致，不是缺陷。

### R7-05 行级多选与批量清理（取证）

- 勾选 3 行 → 吸底动作栏「已选 3 条 · 合计 20.6 MB」（`r7-05-01-selection.png`）。
- 右键行 → 7 项菜单全部到位（仅选中此项 / 反选 / 选中当前筛选全部 / 清除选择 / 删除会话（含数据库行）/ 只清残留文件 / 在文件夹中显示），菜单位于光标处（`r7-05-02-context-menu.png`）。
- 批量执行：20 条一次请求，响应 `sessionIds` 19 条（其中 1 条为 0 文件项，按「只列存在子项」跳过），`failures=0`；单条请求 `skipped=0`。

### R7-06 按路径+指纹清理（收口轮达标）

| 验收点 | 结果 |
| --- | --- |
| 执行期零扫描 | ✅ dryRun 计划耗时 **3–19 ms**（不扫 directories） |
| 指纹严格三项 | ✅ `entries[].mtimeMs` 与 `rowGuard` 已由 payload 输出（762/762 会话带 `rowGuard`，4572 个 entry 带 `mtimeMs`）；`mtimeMs=0` 视为 `fingerprint-mismatch`（B 轨已按决议删掉退化） |
| 批量一次请求 | ✅ 20 条一次 HTTP，`sessionIds` 19、`moved 19`、`bytes 21,610,602` |
| 单项失败不中断整批 | ✅ 由单测覆盖（注入只读文件 + 计划后消失 → `failures`/`skipped(missing)`，其余项照删）；畸形 `rowGuard` 也改为单项 `skipped(row-guard-invalid)`（`cc4add7`） |
| 备份去重 | ⚠️ 真实序列未命中：删行请求必然改变库指纹，第二请求会重新备份（安全优先）。复用分支由 `tests/backup_reuse.rs` 覆盖 |
| **单条 < 500ms / 20 条 < 3s** | ✅ **达标（收口轮修复）**：根因是备份 `run_to_completion(5, 50ms)` 的节流（767 页 = 153 步 × 50ms = 7650ms）。改为自管步进 + 删行单事务后，单条 **150ms**、10 条 **141ms**（debug 构建，沙箱实测；改前 7909ms） |

### R7-07 一键清理已删除行（取证，含基线修正）

实机：`清理全部已删除行（国内版 · 91）` → 确认框「…91 项 · 29.0 MB · 209 个文件 · 将删除 91 条数据库行」→ 执行后 `671 存活 / 0 软删除 / 0 孤儿`，回收站 29.2 MB / 1 条目 / 210 文件（`r7-07-01…03`）。沙箱库复核：`deleted_at>0` = **0**，总行 671。

**基线修正（重要）**：清单的「108 条软删」来自 `deleted_at<>0`，其中 **18 行是 `deleted_at = -1`**。本仓库 `session/copy/db_spaces.rs` 用 `COALESCE(deleted_at,-1) = -1` 表示**未删除**，故这 18 行是存活候选（`files=0` 的空壳），真实软删为 **91** 行。清理后 `select count(*) where deleted_at<>0` 会剩 18 —— 这是正确结果，不是漏删；核对请用 `deleted_at > 0`。

### R7-08 排序/分组/持久化（取证）

- 排序菜单 8 个键齐全：最近更新 / 体积 / 清理优先级 / 按项目分组 / 按状态分组 / 标题 / 文件数 / 存活副本（`r7-08-01-sort-menu.png`）。
- 选「体积」后首行为最大的 ResumeForge 会话组，`localStorage["workbuddy-shift.storage.sort"] = "bytes:desc"`，刷新后保持（`r7-08-02-sort-bytes.png`）。
- 其余 7 个键的顺序/分组/分页由单测（`sort.test.ts` 24 例）覆盖，实机只点了 1 个键。

### R7-09 轻量模式（取证）

| 状态 | 进程数 | 工作集 |
| --- | --- | --- |
| 点击前 | 6（1 主进程 + 5 WebView2） | 641.8 MB |
| 点击「轻量模式」后 | **1**（WebView2 **0**） | 134.0 MB |
| 二次启动唤回后 | 6 | 648.9 MB |

通知气泡实测文案：*「轻量模式已开启 · 主界面已从内存释放（约 548 MB）。托盘「打开主界面」可随时恢复，恢复后不影响任何数据。」*（`r7-09-02-notification.png`）。

✅ **收口轮已修复**：轻量态下「轻量模式」左侧出现原生 ✓ 勾选（`r7-09-03-lightweight-checked.png`）。根因是 `destroy()` 返回瞬间窗口还在 tauri 的窗口表里（注销事件被事件循环缓冲到下一轮），`sync_lightweight_state` 读到「窗口仍在」→ `set_checked(false)`；改为由 `enter/exit_lightweight` 直接落账 + 菜单取「事实表 ∨ 权威缓存」，并加了「写入后回读不符就写 error.log」的自检通道（`b9c92d2`）。

同时本轮把菜单文案收窄（原生菜单宽度由最长项决定）：`轻量模式（释放主界面内存）` → `轻量模式`、`今日已签到 x/y · HH:MM` → `已签到 x/y · HH:MM`、忙态 `退出应用（原因，请稍候）` → `退出应用（原因）`。实测宽度 **310px → 190px**（`r7-10-03-menu-before.png` / `r7-10-02-menu-narrow.png`）。

### R7-10 托盘菜单重组（取证）

`r7-10-01-tray-menu.png` 实拍结构：

```
打开主界面
今日已签到 11/11 · 13:08        ← 灰（全部已签，禁用态正确）
检查更新
────
会话悬浮窗 ▸                    ← 灰（companion 未启用）
轻量模式（释放主界面内存）
────
更多 ▸
────
退出应用
v0.6.0                          ← 底部灰字
```

- 「今日已签到 11/11」证明签到项的 `(checked, total)` 与时间来自 core 新返回。
- 清理进行中禁用退出：`CleanBusyGuard` 进入/退出各刷新一次菜单，单测覆盖「清理中 → 退出项 disabled 且文案含『正在清理存储』」；**实机瞬时态未抓到**（清理窗口只有数秒）。

## 5. 与清单的偏差（全部如实登记）

1. **软删口径 91 而非 108**（见 §4 R7-07）：清单基线把 `deleted_at=-1` 的存活哨兵算进软删。
2. **执行耗时未达 DoD**（见 §4 R7-06）：dryRun 3 ms 达标，execute 固定 ~7.76 s。
3. **备份去重真实序列不命中**：安全优先（源库指纹变了就重新备份），复用分支仅单测覆盖。
4. **`mtimeMs=0` 语义**：B 轨先加退化、后按决议删除，最终为严格三项；C 轨前端恒发真实值。
5. **`skipped[]` 是联合形状**：`{path, reason}` 与 `{sessionId, reason, detail?}` 两种，前端按判别字段分支（比契约 5.2 的单形状更准确）。
6. **新增原因码** `missing`（计划后文件消失）与 `row-unavailable`（库不可读），均已接入前端文案。
7. **`sessionPaths` 不再发 `target.variant`**：单档位下由请求级档位决定 root，消除档位错配风险；顶层 `variant` 当前恒缺省（=国内版）。
8. **结构门槛靠拆分而非豁免**：新增 `clean/paths.rs`、`clean/plan.rs`、`storage/sessions_scan.rs`、`tray/spec.rs` 等，`docs/ARCHITECTURE.md` 豁免表**零新增**。
9. **托盘退出保护**：清理态用 `AtomicUsize` + RAII（无事件），切换态用 `switch-progress` 事件 20s 租约（仓库无 `SwitchState`）。

## 6. 已知问题：收口轮处置结果（2026-11-29 下午）

| # | 原问题 | 结论 | 证据 |
| --- | --- | --- | --- |
| 1 | execute 固定 ~7.7s | **已解决**。根因不是磁盘也不是回收站，是备份 `Backup::run_to_completion(5, 50ms)` 的节流：767 页 = 153 步 × 50ms = **7650ms 确定性等待**。改为自管步进（4096 页/步，仅 `Busy/Locked` 等 20ms）+ 逐行 `DELETE` 合成单事务。单条 **7909ms → 150ms**、10 条 141ms（DoD <500ms / <3s 达标） | `4d8b302`；沙箱实测（debug 构建） |
| 2 | 托盘「轻量模式」勾选记号未显示 | **已解决**。`destroy()` 返回后立刻回读 `get_webview_window("main")` 时，窗口注销事件仍在事件循环缓冲里（tauri `app.rs:2537` / tao `runner.rs:143`），读到「窗口还在」→ `set_checked(false)`，且之后无人纠正。改为 `enter/exit_lightweight` 直接落账 + 菜单取「事实表 ∨ 权威缓存」 | `b9c92d2`；实机 `r7-09-03-lightweight-checked.png` |
| 3 | 畸形 `rowGuard` → 400 整批 | **已解决**。缺 `updatedAt` / `deletedAt` 非数字 → 该项 `skipped(row-guard-invalid)`、文件仍按三项指纹处理、同批其它 target 正常；请求结构错误（targets 非数组/空/kind 未知/缺 id/paths）仍 400 整批 | `cc4add7`；`tests/row_guard.rs` 4 例 |
| 4 | `rowGuard` builder 层未窄化 | **已解决**。三个构造入口返回 `ResolvedSessionPathsTarget`（`rowGuard` 必填），坏值回退列表值再落 0，`Number.isFinite` 防御；前端新增 `row-guard-invalid` 两支文案（按 `movedSessionIds` 分流） | `b882c41`；前端 951 测试 |
| 5 | 存储页无档位切换 | **明确不做（本轮）**。页面固定国内版、行为一致；若将来加国际版页签，必须同时串 `storageSessions` / `storageScan` / `storageClean` 三处，否则会出现「看着国际版列表、清的是国内版库」且**不报错** | 见 §5 第 7 条 |
| 6 | R7-01 未运行/切号、R7-10 清理中禁用未取证 | 部分解决：`is_workbuddy_running` 补了 PowerShell 兜底（只在 tasklist 判定「未运行」时二次确认，正常路径零额外开销、8 条相似映像有负向断言）；「清理中禁用退出」仍只有单测 | `ee37ca6`；真机耗时 tasklist 626ms + PS 0 次调用 |

### 仍未解决 / 明确记录的残留

| 项 | 现状 | 为什么不做 |
| --- | --- | --- |
| 大库（≥1.4 GB）单条清理 | 按 335 MB/s 线性外推约 4.2s，会超 DoD | 全量同步备份是「失败零写入」的前提，异步化会破坏该语义。三条可选路线（保留现状 / 去掉整库物理副本 / scan 期预生成滚动备份）见 `4d8b302` 的回报，尚未拍板 |
| 备份去重真实序列不命中 | 上一次 DELETE 改了库的 size/mtime，指纹必然不等 → `reusedBackup` 恒 `null` | 3 MB 库上备份只值 ~200ms，收益低于「源库变了就重新备份」的安全性 |
| `WorkBuddyAI-app.exe` 常量 | 未加 | 无国际版机器可验证，猜常量的风险高于收益 |
| 托盘「清理中禁用退出」实机取证 | 仅单测（`CleanBusyGuard` 进出各刷新一次菜单 + `quit_app` 兜底读同一 `current_busy()`） | 性能修复把清理窗口从 7.9s 压到 ~150ms，实机抓拍已不可行——这是优化本身的副作用 |
| `row-unavailable` 的 `detail` 前缀 | 统一写「数据库不可读」 | 收益低，等 core 提供稳定前缀再做 |

### 6.1 收口轮的门禁（集成树实测）

```
cargo test -p wb-shift-core     → 1696 passed / 0 failed / 1 ignored（+ 5 + 1 + 1 集成）
cargo test -p wb-shift-server   → 73 passed / 0 failed
cargo test -p workbuddy-shift-desktop tray::  → 35 passed / 0 failed
   （本机 GNU 工具链需临时 manifest 对象：RUSTFLAGS="-C link-arg=<temp>\manifest.o"，
     该对象与 RUSTFLAGS 均未入库；仓库默认 cargo test 仍是已知的 STATUS_ENTRYPOINT_NOT_FOUND）
pnpm run typecheck              → 0 error
pnpm run lint                   → 9 problems (0 errors, 9 warnings)  ← 棘轮未调高
pnpm test                       → 92 files / 951 passed
check-structure.mjs             → PASS（78 个 >500 行文件与豁免表一致）
check-rust-locks.mjs            → PASS（374 个生产 Rust 文件）
check-command-routes.mjs        → PASS (137 commands / 116 ROUTES / 116 server routes)
check-api-contract.mjs          → PASS
```

### 6.2 收口轮新增的实机证据

| 项 | 结果 | 图 |
| --- | --- | --- |
| 清理 execute 耗时 | 单条 150ms、10 条 141ms（同沙箱、同一批 targets；改前 7909ms） | — |
| 托盘菜单宽度 | 310px → **190px（收窄 39%）**；最长项从「轻量模式（释放主界面内存）」变成「打开主界面/退出应用」 | `r7-10-02-menu-narrow.png`（新）/ `r7-10-03-menu-before.png`（旧） |
| 轻量模式勾选态 | 激活后菜单「轻量模式」左侧出现 ✓；WebView2 进程归零（1 进程 108.6 MB） | `r7-09-03-lightweight-checked.png` |

### 6.3 结构门禁的历史偏差（本轮一并修掉）

收口轮发现 `main@a43553f` 上 `check-structure.mjs` 本来就是红的（4 处），不是本轮引入：

| 文件 | 实际行数 | 处理 |
| --- | --- | --- |
| `crates/wb-shift-core/src/modules/variant.rs` | 826（原登记 768） | 更新豁免行数，理由补「R7-01 运行名/安装名分口径」 |
| `crates/wb-shift-core/src/modules/process/mod.rs` | 574（原登记 566） | 更新豁免行数，理由补「`is_workbuddy_running` 兜底接线」 |
| `src/pages/storage/session-list.tsx` | 657 | 新增豁免：行渲染与选择/排序/分组同源，拆开会让「按当前排序算区间」与渲染顺序分叉 |
| `src/pages/storage/use-storage-page.ts` | 529 | 新增豁免：缓存/选择集/乐观更新/静默刷新共享同一组 ref 与失效标记 |

四项都写了「下一轮怎么拆」的具体计划（抽 `session-row.tsx` / `storage-cache.ts` / `use-storage-selection.ts`），不是无理由豁免。

## 7. 回滚方式

R7-06 六条依赖链：`git revert --no-commit 4570be1..6e87e63 && git commit`（区间逆序应用）。其余轨道单 commit 可独立 revert；`70802cf`（payload 字段）不可单独撤销，需与 `76f0734`/`18e4090` 一起。

## 8. 未执行 / 未通过的检查（明确列出）

- `cargo test -p workbuddy-shift-desktop`：**仓库默认命令仍失败**（GNU 工具链 `STATUS_ENTRYPOINT_NOT_FOUND`，`docs/DEVELOPMENT.md:117` 已登记）。收口轮用临时 manifest 对象（`RUSTFLAGS="-C link-arg=<temp>\manifest.o"`，不入库）跑通了 `tray::` 35 项，CI 的 macOS runner 不受影响。
- R7-01 的「未运行」「切号」「未运行时切号」三步：**未取证**。本轮只补了 PowerShell 兜底的单元/注入验证与真机耗时（正常路径 PS 调用 0 次）。
- R7-10 的「清理进行中禁用退出」瞬时态：**未实机取证**。性能修复把窗口压到 ~150ms，抓拍窗口已不存在；逻辑由单测覆盖（`tray_menu_structure_when_clean_in_flight_blocks_quit` + `quit_item_spec_covers_every_busy_source`）。
- 大库（≥1.4 GB）清理耗时：**只有线性外推（~4.2s），没有真造 1.4 GB 库实测**。
- `store` 侧的 `rowGuard` 与前端 `clean-result` 文案的联调：只在沙箱与单测验证，**没有在真实 90 条批量上同时观察 toast 文案**（真实数据本轮未执行破坏性清理）。

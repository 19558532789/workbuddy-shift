# R7 十项修复 · 交付报告

> 生成时间：2026-11-29
> 权威任务清单：`D:/WorkBuddy_data/spaces/2026_11_16_13-46-13/wb-shift-issue-checklist-round7-final.md`
> 集成分支：`r7/integration`（worktree `D:/wb-shift-r7/integration`）
> 证据目录：`docs/r7/shots/`、`D:/wb-shift-r7/evidence-r706/`

## 1. TL;DR

十项全部实现、全部有单测/门禁覆盖，**八项完成实机取证**；两项实机未取证（R7-01 的「未运行/切号」两步、R7-10 的「清理中禁用退出」瞬时态）。同时发现并如实记录 **3 个与清单预期不一致的实测结果**（软删口径 91 而非 108、执行耗时 7.7s 未达 <500ms、托盘勾选记号未显示），未做任何粉饰。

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

### R7-06 按路径+指纹清理（部分达标）

| 验收点 | 结果 |
| --- | --- |
| 执行期零扫描 | ✅ dryRun 计划耗时 **3 ms**（不扫 directories） |
| 指纹严格三项 | ✅ `entries[].mtimeMs` 与 `rowGuard` 已由 payload 输出（762/762 会话带 `rowGuard`，4572 个 entry 带 `mtimeMs`）；`mtimeMs=0` 视为 `fingerprint-mismatch`（B 轨已按决议删掉退化） |
| 批量一次请求 | ✅ 20 条一次 HTTP，`sessionIds` 19、`moved 19`、`bytes 21,610,602` |
| 单项失败不中断整批 | ✅ 由单测覆盖（注入只读文件 + 计划后消失 → `failures`/`skipped(missing)`，其余项照删） |
| 备份去重 | ⚠️ 真实序列未命中：删行请求必然改变库指纹，第二请求会重新备份（安全优先）。复用分支由 `tests/backup_reuse.rs` 覆盖 |
| **单条 < 500ms / 20 条 < 3s** | ❌ **未达标**：单条 7752 ms、20 条 7940 ms，且与数据量无关（dryRun 3ms vs execute 7760ms）⇒ 固定等待在 execute 路径（疑 `backup_db` 的 WAL 读锁等待 / 杀软扫描），下一轮需分段计时定位 |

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

⚠️ **待确认**：轻量态下托盘菜单的「轻量模式」项**未显示勾选记号**（菜单已重建、窗口确实已销毁）。可能是原生 `CheckMenuItem` 在 Windows 菜单中的渲染差异，或勾选态刷新时机问题——列入下一轮首查项。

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

## 6. 已知问题 / 下一轮

| # | 项 | 说明 |
| --- | --- | --- |
| 1 | execute 固定 ~7.7s | 分段计时定位 `backup_db` / `move_unit` / `delete_row`；可能需调 SQLite busy timeout 或改备份策略 |
| 2 | 托盘「轻量模式」勾选记号未显示 | 先确认原生菜单是否绘制 gutter 勾选，再查 `set_checked` 调用时机 |
| 3 | 畸形 `rowGuard` → 400 整批 | 当前无调用方可产生；下一轮改为单项 `skipped(row-guard-invalid)` |
| 4 | `rowGuard` builder 层未窄化 | 运行时恒有值，建议窄化返回类型 + `Number.isFinite` 兜底 |
| 5 | 存储页无档位切换 | 页面固定国内版；若加国际版页签，需同时串 `sessions` / `scan` / `clean` 三处 |
| 6 | R7-01 未运行/切号、R7-10 清理中禁用 | 实机未取证项，需一次完整切号 + 一次清理中途点托盘 |

## 7. 回滚方式

R7-06 六条依赖链：`git revert --no-commit 4570be1..6e87e63 && git commit`（区间逆序应用）。其余轨道单 commit 可独立 revert；`70802cf`（payload 字段）不可单独撤销，需与 `76f0734`/`18e4090` 一起。

## 8. 未执行 / 未通过的检查（明确列出）

- `cargo test -p workbuddy-shift-desktop`：本机 GNU 工具链无法加载测试二进制（不是用例失败），托盘单测仅编译级通过。
- R7-01 的「未运行」「切号」「未运行时切号」三步：未取证。
- R7-10 的「清理进行中禁用退出」瞬时态：未实机取证（单测覆盖）。
- 托盘菜单勾选记号：未显示，未确认为缺陷还是渲染差异。

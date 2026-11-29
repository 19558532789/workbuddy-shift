# R7 进度账本

> 唯一权威任务清单：`D:/WorkBuddy_data/spaces/2026_11_16_13-46-13/wb-shift-issue-checklist-round7-final.md`
> 本文件由主 agent 维护；各轨道子智能体只读，不直接写本文件（由主 agent 统一落账）。

## 当前阶段

P4 · 已知问题收口轮完成（2026-11-29 14:55），已合并 `main`。

### 收口轮（第二轮）处置

| 原已知问题 | 结论 | commit |
| --- | --- | --- |
| execute 固定 ~7.7s | 根因 = 备份节流 153×50ms；改自管步进 + 删行单事务，单条 **7909→150ms** | `4d8b302` |
| 畸形 rowGuard → 400 整批 | 改单项 `skipped(row-guard-invalid)`，文件仍按指纹处理 | `cc4add7` |
| rowGuard builder 未窄化 | 三入口返回 `ResolvedSessionPathsTarget` + `Number.isFinite` 防御 + 新原因码文案 | `b882c41` |
| 托盘勾选记号未显示 | 根因 = `destroy()` 后窗口注销事件延迟一轮；改直接落账 + 菜单取「事实 ∨ 缓存」 | `b9c92d2` |
| 托盘菜单过宽 | 文案收窄（三段），实测 **310px → 190px** | `6f0d324` + `a6697bf` |
| is_workbuddy_running 假阴性 | tasklist 空集时 PowerShell 兜底（正常路径 PS 调用 0 次） | `ee37ca6` |
| check-structure 4 处历史偏差 | 全部登记/更新到 `docs/ARCHITECTURE.md` 豁免表，门禁转绿 | 本轮 docs commit |

明确不做：存储页档位切换（若做需同时串 sessions/scan/clean）。保留记录：大库 1.4 GB 外推 ~4.2s、备份去重真实序列不命中、`WorkBuddyAI-app.exe` 常量无机器可验。

### 收口轮门禁（集成树实测）

| 项 | 结果 |
| --- | --- |
| `cargo test -p wb-shift-core` | ✅ 1696 passed / 1 ignored（+ 5/1/1） |
| `cargo test -p wb-shift-server` | ✅ 73 passed |
| `cargo test -p workbuddy-shift-desktop tray::` | ✅ 35 passed（临时 manifest 对象，未入库） |
| `pnpm run typecheck` / `lint` | ✅ 0 error / 9 warnings（棘轮未调高） |
| `pnpm test` | ✅ 951 passed（初版 939） |
| `check-structure` / `check-rust-locks` / `check-command-routes` / `check-api-contract` | ✅ 全 PASS |

### 第一轮（十项交付）门禁留档

| 项 | 结果 |
| --- | --- |
| `cargo test -p wb-shift-core` | 1687 passed / 1 ignored（+ 集成 5/1/1） |
| `cargo test -p wb-shift-server` | 73 passed |
| `pnpm run typecheck` / `lint` | 0 error / 9 warnings |
| `pnpm test` | 939 passed（基线 830） |

### 实机结论

- 已取证：R7-02、R7-03、R7-05、R7-06（含修复后耗时）、R7-07、R7-08、R7-09（含勾选态）、R7-10（含收窄后菜单）。
- 未取证：R7-01 的「未运行/切号」、R7-10 的「清理中禁用退出」瞬时态（窗口已从 7.9s 压到 150ms，抓拍不可行）。
- 详见 `docs/r7/R7-REPORT.md`。

## 恢复核对（2026-11-29 11:45 实测，与账本初版不一致处已修正）

| 项 | 账本初版记录 | 实际（恢复时） | 处理 |
| --- | --- | --- | --- |
| R7-01/R7-04（A） | in_progress，无 commit | 8 文件未提交改动，`cargo test --no-run` 通过 | 派 A 轨收尾+提交 |
| R7-06（B） | in_progress，无 commit | 5 文件 + 1 新测试文件未提交，可编译 | 派 B 轨收尾+提交 |
| R7-05/07/08（C） | in_progress，无 commit | 6 改 + 5 新增文件未提交 | 派 C 轨收尾+提交 |
| R7-03/R7-02（D） | in_progress，无 commit | **已提交 2 个 commit**（`e236e8e`、`6a26e89`），工作树干净 | 账本改正；待门禁复核 |
| R7-09/R7-10（E） | in_progress，无 commit | 仅 checkin 前置改动，**托盘本体未动** | 派 E 轨实现托盘 |

## 基线

### 改前基线 A（2026-11-28 首次开工实测，清单对齐值）

| 项 | 实测值 | 备注 |
| --- | --- | --- |
| 仓库 HEAD | `6d0b01f` fix(launcher): process 导入加平台条件… | `main`，工作树干净（仅 `docs/r7/` 未跟踪） |
| workbuddy.db | 3,141,632 B | `~/.workbuddy/workbuddy.db` |
| sessions 总行 | **755** | `select count(*) from sessions` |
| `deleted_at<>0` | **108** | 软删行 |
| 软删且无标题 | **54** | 与清单一致 |
| 全部无标题 | **56** | 与清单一致 |
| `~/.workbuddy/projects` 文件数 | **16,727** | 清单记录 16,711，已漂移 +16 |
| WorkBuddy 客户端进程 | `WorkBuddy-app` × 7 | 清单记录 6 个 |
| 本工具进程 | `workbuddy-shift-desktop` × 1 + WebView2 子孙 × 6 = **633 MB** 工作集 | 清单记录 548 MB |
| 注册表残留 | `HKCU\...\App Paths\WorkBuddy.exe` = `%TEMP%\workbuddy-shift-registry-probe-app-paths-47220\WorkBuddy.exe` | 满足 R7-04 删除条件 |

### 改前基线 B（2026-11-29 11:44 恢复时实测，**本轮对账以此为准**）

| 项 | 实测值 | 相对基线 A |
| --- | --- | --- |
| workbuddy.db | 3,141,632 B | 不变 |
| sessions 总行 | **762** | +7（用户正常使用漂移） |
| `deleted_at<>0` | **109** | +1 |
| 软删且无标题 | **55** | +1 |
| 全部无标题 | **57** | +1 |
| `~/.workbuddy/projects` 文件数 | **16,741** | +14 |
| 注册表备份 | `D:/wb-shift-r7/backup/app-paths-workbuddy.reg`（472 B，2026-11-29 11:45） | 新增 |

> 说明：真实数据会随用户使用漂移，报告中的「清理前/后」一律写**验证当时的实时值**，
> 并注明与清单 755/108 的差异来源。

## 任务状态

| ID | 轨道 | 状态 | worktree/branch | commit | 单测 | 实机 | 截图 | 备注 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| R7-01 | A | done（待实机） | `D:/wb-shift-r7/track-a` / `r7/track-a` | `5d87698` | ✅ 1681 | - | - | 进程识别；6 个消费方 0 行改动 |
| R7-04 | A | done（待实机） | 同上 | `73ea987` | ✅ 31（gate on） | - | - | 注册表隔离；本机残留键已清，备份在 backup/ |
| R7-06 | B | done（待实机） | `D:/wb-shift-r7/track-b` / `r7/track-b` | `76f0734` | ✅ 1681 core / 73 server | - | - | 指纹严格三项；备份去重；失败不中断 |
| R7-05 | C | done（待实机） | `D:/wb-shift-r7/track-c` / `r7/track-c` | `84bc8e4` | ✅ 926 | - | - | 行级多选/批量/右键/乐观更新 |
| R7-07 | C | done（待实机） | 同上 | 同上 | ✅ 同上 | - | - | 0 B 行入口/文案 |
| R7-08 | C | done（待实机） | 同上 | `0020100` | ✅ 同上 | - | - | 排序/分组/持久化 |
| R7-03 | D | done（待实机） | `D:/wb-shift-r7/track-d` / `r7/track-d` | `e236e8e` | ✅ 843→924 | - | - | 开关口径收敛 |
| R7-02 | D | done（待实机） | 同上 | `6a26e89` | ✅ 同上 | - | - | tooltip 去重 |
| R7-09 | E | done（待实机） | `D:/wb-shift-r7/track-e` / `r7/track-e` | `90255d8` | ✅ 编译级（本机 GNU 无法执行 desktop 测试） | - | - | 轻量模式状态机 |
| R7-10 | E | done（待实机） | 同上 | `3c459e9` | ✅ 同上 | - | - | 托盘菜单 + 清理中禁用退出 |

## 跨轨道契约（P0 冻结，2026-11-28；来源清单第 5 节）

### 5.1 清理请求：`storage_clean` / `POST /api/storage/clean` 的 `targets[]` 只增不改

```jsonc
{
  "kind": "sessionPaths",
  "id": "<sessionId>",
  "variant": "cn",
  "deleteRow": true,
  "rowGuard": { "updatedAt": 1795873544502, "deletedAt": 0 },
  "paths": [
    { "kind": "body", "path": "<绝对路径>", "bytes": 12345, "files": 1, "mtimeMs": 1795873544000 }
  ]
}
```

校验顺序：`ensure_within(root, path)` → 形状（6 类，`<id>` 必须等于 target.id）→ 指纹（bytes/files/mtimeMs）。
任一不满足 → 该项 `skipped`，不整批失败。

### 5.2 清理响应新增字段（旧字段语义不变）

```jsonc
{
  "dryRun": false,
  "sessionIds": ["<真正删掉行的 id>"],
  "movedSessionIds": ["<移动了文件的 id>"],
  "skipped": [{ "path": "...", "reason": "fingerprint-mismatch" }],
  "reusedBackup": "backups/storage/<stamp>/cn.db",
  "moved": 3, "deletedRows": 1, "bytes": 123456, "files": 4,
  "failures": [], "warnings": [], "labels": [], "note": null
}
```

### 5.3 `StorageSession` 新增 `rowGuard: { updatedAt: number; deletedAt: number }`（C 落地）

### 5.4 托盘菜单 id：保留 `open-main-window` / `checkin-all` / `lightweight-mode` / `quit-app`；
新增 `companion-toggle` / `companion-settings` / `more-data-dir` / `more-logs` / `more-diagnostics` / `open-github`

## 下一动作

1. A/B/C/E 四轨收尾并各自 commit（进行中）；
2. D 轨门禁复核（typecheck/lint/test）；
3. 按 A → B → C → D → E 合入 `D:/wb-shift-r7/integration`（`r7/integration`）；
4. 集成后统一构建 + 实机验收 + 截图；
5. 写 `docs/r7/R7-REPORT.md`，最后本地合并回 `main`（不 push）。

## 阻塞项

（无）

## 实机锁

（空）同一时间只允许一个验证者占用真机；超时 30 分钟自动释放。

## 已跑门禁

| 时间 | 命令 | 结果 |
| --- | --- | --- |
| 11:43 | `cargo test -p wb-shift-core --no-run`（track-a） | 通过（7.57s） |
| 11:44 | `cargo test -p wb-shift-core --no-run`（track-b） | 通过（1m11s） |

## Worktree 与历史说明

- 本轮：`r7/track-a`…`r7/track-e`（均从 `main@6d0b01f`），集成 `D:/wb-shift-r7/integration`（`r7/integration` 在 `6d0b01f`）。
- 旧 worktree `D:/wt-053` 原占用 `r7/integration` 且带未提交改动；为释放该分支名，仅把它的分支改为 `r7/legacy-wt053`（HEAD 不变、文件未动），`r7/integration` 重新用于本轮集成。

## 发布（2026-11-29）

- `v0.6.1` 已发布：tag 指向 `73a8314`，`build` run `46239024583` 9/9 绿，Release 20 个资产、`latest=true`。
- npm：`workbuddy-shift@0.6.1` + 5 个平台包已发布（`dist-tags.latest = 0.6.1`）。
- docker：run `46239024517` 绿（amd64 + arm64）。
- 发版验收：`release-smoke` run `46243788998` 7/7 绿，Release 正文结论 **PASS**（五形态安装/升级 0.6.0→0.6.1）。
- 远端分支只剩 `main`，多余分支 `r9/integration` 已删除（其独有提交为 0）。

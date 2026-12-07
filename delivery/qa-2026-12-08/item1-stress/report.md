# 第 1 项 · issue #80 与全应用大数据压力验证（部分达标，见结论）

## 环境与规模

- 设备：Dell G16 7630，i9-13900HX（24C/32T），31.7 GiB RAM，NVMe SSD 1TB，Windows 11 26200 中文版；屏幕 2048×1280。
- 构建：`pnpm exec tauri dev --config D:\wb-shift-qa\2026-12-08\tauri.qa.json`，debug，独立标识 `app.workbuddyshift.qa`，`WB_SHIFT_HOME=D:\wb-shift-qa\2026-12-08\item1-stress\home`（沙箱角标可见）。
- 合成数据：1,000 账号（500 国内/500 国际，均 `needs_relogin`，无真实凭据）；100,000 条 sessions；1,000,001 个文件（projects 100k、file-history 50k、traces 50k、binaries 800k，另有 marker）。
- 用户正式版 PID 53124 全程未动；本项只操作 QA 实例。

## 代码改动

| 文件 | 改动 |
| --- | --- |
| `src-tauri/src/commands/accounts.rs` | `get_accounts` 改 `async` + `spawn_blocking`；`get_status` 原本已 async。core 实测 78–144ms/1000 账号（去掉网络/窗口因素）。 |
| `src/stores/accounts.ts` | `fetchAll` 先 `await api.getAccounts()` 让账号落地，再 `await statusRun`；Windows tasklist/状态探测不再拖住整页。 |
| `src/pages/accounts/hooks/use-accounts-page.ts` | 首屏只补前 60 个非 `needsRelogin` 账号的积分；`needsRelogin` 跳过，避免 1000 个必失败请求占满 3 并发池；`fetchAll` 防叠加。 |
| `src/pages/accounts/index.tsx` | 60s `reconcileAccounts` 增加 `inFlight` 防叠加。 |
| `src/pages/accounts/components/accounts-grid.tsx` | 首屏 60 张、每次 +30，`content-visibility:auto`；`useProgressiveAccounts` 集中 Hook（修掉 early-return 前 Hook 条件调用的 lint error）；滚动批次再补积分。 |
| `src/lib/use-shared-clock.ts`、`src/components/account-card.tsx` | 80/60 张卡共享一个 1s 时钟，取代每卡各起 `setInterval`；`slow` 模式 60s，不需要时不订阅。 |

## 实测

| 指标 | 结果 | 判定 |
| --- | --- | --- |
| 进程启动 → 首屏 60 卡 | 5.0s（进程 `StartTime` 到 DOM 60 卡；cargo dev 构建时间不计入） | 可接受，未定硬指标 |
| `get_accounts` core（1000 账号，593KB accounts.json） | 78–144ms（App 日志） | 达到毫秒级；此前同步主线程会阻塞窗口 |
| 小 IPC `get_data_dir` / `get_dev_environment` | 11ms / 9ms | 正常 |
| 窗口最小化 | 35ms | ≤250ms |
| 窗口还原 | 115ms / 194ms（两次） | ≤250ms |
| 最大化 | 174ms，rect `-7,-7,2055,1239`（屏幕 2048×1280） | ≤250ms |
| 关闭 ✕ → 托盘 | `IsWindowVisible=false`，进程仍存活 | 通过 |
| 再次启动 exe 唤起主窗口 | 1,420ms 后可见 | 通过（等价“打开主界面”路径） |
| 托盘菜单“退出应用” | 未自动化点击（托盘菜单 UIA 未接） | **未验证** |
| 60 卡 DOM、1280×800 | `main.scrollWidth=clientWidth=1045` | 无横向溢出 |
| 5 分钟静置（干净重启后，无 CDP/无其它压测） | `idle2`: peak 919,830,528B / avg 7.65 CPU-s per 10s（3.19% 总机）；`idle3`（含 60s reconcile 与客户端路径探测）: **peak 1,346,719,744B ≈1.25GB / avg 16.65 CPU-s per 10s（6.94% 总机）** | private ≤1.5GB 通过；CPU ≤2% **未达** |

### 失败 / 未达标

1. **静置 CPU**：第一次 5 分钟 `18.32 CPU-s/10s`（7.63% 整机）；第二次干净重启 `7.65`（3.19%）；第三次完整 5 分钟 `16.65`（6.94%），三次均高于 ≤2%。主进程每个 10s 窗口消耗 8–20 CPU 秒（约 80–200% 单核），WebView2 子进程仅约 1.1 CPU 秒/10s；不是渲染问题。现场抓到 `get_status` 的 WorkBuddy 路径探测在客户端未运行时走 PowerShell 兜底，一次命令留下 5–8 个 `powershell.exe`（`Get-Process -Name WorkBuddy,WorkBuddy-app`），与 `client_path_probe.json` 每 10s 被 touch 吻合。**未定位到单一可归因热点，未修**。
2. **峰值 private bytes**：第一次 5 分钟 26 个进程合计峰值 **1,569,574,912 B ≈ 1.46 GiB**（按 1.5GB 目标略超 4.6%）；第二次干净重启 919,830,528B ≈877MB；第三次 1,346,719,744B ≈1.25GB。后两次 ≤1.5GB，**峰值内存按最大档预热后达标**（首轮超 4.6% 的记录保留）。
3. **1M+100k 的 app 内 `storage_scan`**：Tauri invoke 超过 90s 未返回（与第 4 项 1M 纯扫描 4.8s 的差异来自 100k sessions + app 后台 CPU/IO 争用）；**未达到第 4 项前台 ≤2s**，也未取得完整 app 内返回样本。第 4 项另有独立基准数据。
4. **Page.reload 后的 `get_accounts`**：开发态 reload 后，core 日志 100ms 内完成，但 JS `invoke` >20s 不 resolve（小命令 11ms 正常），页面停在“加载账号…”；冷启动（不 reload）正常。判断为 dev/HMR + 大 payload IPC 的 reload 态问题，未在打包版复验，**不作为通过证据**。

## 截图 / 原始数据

- `stress-accounts-1280-final.png`（60 卡、沙箱角标、1280×800、DPR 1）
- `window-maximized-real.png`（Win32 `ShowWindow(SW_MAXIMIZE)` 后 `PrintWindow`，物理 rect `-7,-7,2062,1246`；可见第 2 项 Ctrl 跳转后的目标卡片蓝色 ring）
- 早前 `window-maximized-1920.png` 的 CDP 视口仍为 1280×800，**不作为最大化截图**；以 `window-maximized-real.png` 与 rect 为准
- `idle-5min.csv` / `idle-summary.txt`（第一次采样）、`idle2-5min.csv` / `idle2-summary.txt`（干净重启）、`idle3-5min.csv` / `idle3-summary.txt`（完整 5 分钟，含 60s reconcile）
- `stress-tauri.log`、`home\.workbuddy-shift\error.log`、`ipc-compare.mjs`、`measure-ipc.mjs`

## 未验证

- 托盘菜单“退出应用”（需 UIA 点击通知区图标）。
- 打包 release 版的 1000 账号/1M 文件组合负载；本轮全部为 dev debug。
- 8GB/4C 目标硬件（本机更强，报告按“接近的可复现环境”处理）。
- 慢盘、坏行、大文件解析、失败恢复的组合压力（未在 5 分钟窗口内构造）。

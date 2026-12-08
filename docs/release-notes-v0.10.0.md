<!-- card:begin -->
**0.10.0**：稳定性与可用性轮。1.98 GB / 252,219 行会话同步不再 `0xc0000409` 崩溃：P0 全量覆盖 24.98 s、P1 只追加 26.8 MB/8.7 s；主线程 41 个非 async 命令全部移出，关闭窗口默认退出、可选收进托盘，忙态可强制退出；开发模式不再因 `target/` 扫描白屏；存储管理表格在宽窄容器间自动切六列/三列，操作列不再压住体积列。**数据格式向后兼容，可直接升级。**
<!-- card:end -->

# WorkBuddy Shift 0.10.0

发布日期：2026-12-08

这是一个**稳定性与可用性轮**：重点修掉大文件会话同步崩溃、桌面主线程被阻塞、开发模式白屏与存储表格错位四类问题。账号库、设置包、会话关联文件格式不变；Q1 新增的备份清单字段带 `serde(default)`，旧清单仍可恢复，**可直接从 0.9.0 覆盖升级**。

## 一、大文件会话同步：不再崩溃

- 1.98 GB / 252,219 行正文改为 ≥64 MB 流式摘要，不再整份 `read_to_string` + 整篇 parse；0.9.0 的 `0xc0000409` 崩溃路径已消除。
- FastForward 只把尾段 spool 到临时文件，目标文件只 seek 追加，不复制 1.95 GB 前缀。
- 实测（release，空闲机器）：
  - **P0 全量覆盖**：24.98 s、峰值 172.63 MB、写入 1,978,373,843 字节、无崩溃。
  - **P1 快进**：8.71 s、只追加 26,776,002 字节（目标+spool 约 53.6 MB）、峰值 160.43 MB。
- 写入三态 `Ours / PreSync / PartialAppend`：半截尾段必须核原始摘要前缀才认；恢复时截断到 `original_len` 再重放；`before-seek` / `mid-tail` / `after-sync-all` 三点真实 kill 测试通过。
- 预检：≥2 GB 拒绝；1–2 GB 需 `WB_SHIFT_SYNC_LARGE_CONFIRM=1`；可用内存 <1 GiB 拒绝。

> 已知限制：P1 峰值 160.43 MB，高于内部 100 MB 目标；功能、时间、写入量与崩溃安全均达标，该偏差已按接受记录。

## 二、桌面主线程与关闭行为

- 41 个非 async Tauri command 全部改为 `async` + `spawn_blocking`；仅保留 4 个微秒级纯内存 command（均带理由）。
- 关闭窗口默认**退出应用**；设置里可开启「关闭窗口时收进托盘」。
- 忙态关闭会二次确认，并提供始终可用的「强制退出」；`--quit` 可通过第二实例让已有实例直接退出。
- Windows 启动设置 `SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX)`，抑制系统 WER 弹窗。
- 主线程看门狗：卡顿 5 s 写日志，同段 ≥30 s 发一次托盘通知；只提示，不重启。

## 三、开发模式不再白屏

- Vite `server.watch.ignored` 扩到 8 项：`src-tauri`、`target`、`delivery`、`deliverables`、`dist`、`dist-embed`、`public/companion-demo`、`node_modules/.vite`。
- dev host 固定 `127.0.0.1`，`tauri.conf.json` 的 `devUrl` 对齐 `http://127.0.0.1:1420`。
- 干净 `pnpm tauri dev`：Vite 5.4–6.1 s 就绪，首屏 200 / 11,026 字节，侧栏/卡片/按钮正常渲染，HMR 正常。

## 四、存储管理表格布局

- 宽容器（≥64 rem）六列：勾选 / 会话 / 状态 / 工作目录 / 体积 / 操作；窄容器三列：勾选 / 会话 / 28 px 图标操作。
- 行结构改为「外层行 + 内层 summary grid + 明细块」；展开明细是外层直接子项，天然通栏。
- 修复操作列两个文字按钮横向溢出、压住「体积」列的问题：按钮改为竖排，行高 1368/1440/1920 三档均为 68.8 px。
- 长路径可展开查看完整目录；展开态明细左右各偏差 1 px。

## 五、升级说明

- 账号库、设置包、会话关联文件格式不变。
- 新增本机偏好 `desktop_preferences.json`（`{"closeToTray": false}`），不进设置包、不上云；首次启动默认关闭即退出。
- Q1 备份清单新增 `originalLen` / `originalRawDigest` / `expectedLen` / `preSyncLen`，旧清单缺字段仍走整写恢复。
- 建议升级后先跑一次「存储管理 → 扫描」，确认会话资产体积与回收站统计正常。

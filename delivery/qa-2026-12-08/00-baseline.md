# 2026-12-08 五项任务 · 开工基线

## 仓库

- 仓库：`D:\workbuddy-shift`
- HEAD：`2619901f25cb17122d01a4129e0fba0a638949e9`（`fix(rail): 顶部安全带兼容跨屏并同步几何测试`）
- upstream `origin/main`：`d5b3d07`（仅 README 致谢，HEAD 为其祖先）
- 工作树：27 个已跟踪文件修改（WorkBuddy 项目同步、session_link、diagnostics、会话组等）+ 18 个未跟踪新文件（`workbuddy_projects/`、项目同步 UI、delivery 交接文档）
- 约束：全部保留，不 reset / checkout / clean / 覆盖无关文件。五个任务涉及的文件在开工时均无未提交改动。

## 机器

- 设备：Dell G16 7630，Intel i9-13900HX（24 核 / 32 线程），物理内存 34,029,125,632 B（约 31.7 GiB），NVMe SSD 1 TB（D: 可用约 149 GiB）
- 系统：Windows 11 家庭版中文版 10.0.26200，x86_64
- Defender 实时防护：`Get-MpPreference` 的 `DisableRealtimeMonitoring = False`、`Get-MpComputerStatus` 的 `RealTimeProtectionEnabled = True`，即实时防护**开启**（本轮未改配置）。
- Rust 1.98.1 `x86_64-pc-windows-gnu`，cargo 1.98.1；Node 22.23.2；pnpm 12.21.0

## Linux 验证环境

- 云主机：Ubuntu 22.04.5 LTS，2 核，3.9 GiB 内存，`/home/user` 位于 10 T 挂载（可用约 10 T），Node 22 已装，Rust 需安装
- `https://github.com/magicapple123/workbuddy-shift.git` 可访问，浅克隆位于 `/home/user/wb-linux-check`（upstream `d5b3d07`）
- 仅在临时 `WB_SHIFT_HOME` 沙箱与测试子进程中验证，不接触真实用户数据与第三方进程

## QA 目录

- 根：`D:\workbuddy-shift\delivery\qa-2026-12-08\`
- 子目录：`item1-stress\`、`item2-overview\`、`item3-storage-ui\`、`item4-storage-scan\`、`item5-linux-process\`
- 合成夹具根：`D:\wb-shift-qa\2026-12-08\`（不自动删除；清理需先列清单并确认）

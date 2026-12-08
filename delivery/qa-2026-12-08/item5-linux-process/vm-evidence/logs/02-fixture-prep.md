# 第二段夹具准备状态（等待补丁期间）

## 目录隔离
- 基线副本：/home/user/wb-linux-check @ 2619901f（不改产品代码；dist/ 为 gitignore 占位夹具）
- 补丁副本：/home/user/wb-patched @ 2619901f（git clone 本地，独立工作副本；补丁只落这里）

## 假客户端（/bin/sleep 复制改名，绝对路径启动）
- fake/usr/bin/workbuddy（Cn 同名）
- fake/usr/bin/workbuddy-ai（Ai 同名）
- fake/alt/path/workbuddy（名字对、路径不同的变体）

## npm/pnpm 包装器形态
- fake-launcher/workbuddy-shift.js（仓库 npm/bin 真实脚本副本）
- fake-launcher/bin/workbuddy-shift-linux-x64（sleep 占位平台二进制）
- 启动：node fake-launcher/workbuddy-shift.js 3600；记录 pgrep -af workbuddy 命中情况作对照

## 模拟 CLI（fakecli/@tencent-ai/codebuddy-code/index.js）
- standalone：只 sleep，等待被观察/关闭
- ancestor：父进程 execFileSync 调 SHIFT_BIN switch SHIFT_TARGET --force，
  把子进程退出码/信号写 child-result.txt 后继续存活（判定零信号用）
- 二进制路径/目标走环境变量，避免污染自身 cmdline 触发自排除

## 429 夹具
- fake/stub/429-server.js：127.0.0.1:48099 恒返回 429 JSON，已自测 429。
- **卡点（证据缺口）**：产品代码没有按账号覆盖 base URL 的入口（domain 字段只用于档位兜底，
  oauth/limits 地址按档位硬编码），stub 无法接到真实账号请求链路上。
  可验证口径：轮换未启用时 run_rotate_cycle 在配置门控处直接返回 disabled（cycle.rs:14），
  不会发任何出站轮换请求；据此观察服务持续监听 + 状态文件 sha256 不变。真实上游 429 触发
  轮换决策的路径在本沙箱无法端到端复现。

## 取证脚本
- snap-files.sh <out>：WB_SHIFT_HOME 全量 sha256
- snap-procs.sh <out> [pid...]：ss -ltnp + ps + pgrep 对照
- respawn-loop.sh <bin> <port> <logdir>：每 3s 按记录 PID 检查、死则重启（模拟 systemd Restart=always）

## systemd 可用性
- `systemctl --user` 不可用：Failed to connect to bus: No such file or directory（容器无 user D-Bus）。
  替代：setsid 子 shell + respawn-loop.sh 反复拉起；差别：无 unit 依赖/日志/journald，仅模拟
  「进程退出后 3s 内被重新拉起」这一行为。

## 清理纪律
- 只按记录 PID kill；本环境已实测 `pkill -f <pattern>` 会把调用方 shell 一起 SIGTERM
  （wrapper bash 的 -c 脚本文本里含 pattern 字面量），与本次事故同型，禁止用于清理。

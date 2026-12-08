# v4 预热清单（2026-12-08，等 v4 URL）

## 副本布局

| 路径 | 状态 | 用途 |
| --- | --- | --- |
| `/home/user/wb-linux-check` | 基线 `2619901f`  pristine，全程未改 | 改前对照 |
| `/home/user/wb-patched` | v3 补丁已应用，保留作对照 | v3 实测证据对应源码 |
| `/home/user/wb-v4` | 干净基线 checkout `2619901f`，待打 v4 | v4 验证副本 |

> v4 应用前：`cd /home/user/wb-v4 && git reset --hard 2619901f && git clean -fd`；缺 `dist/` 时按既有口径补 gitignored 占位 `dist/index.html`（非产品改动）。

## 完整性校验（URL 一到先跑）

```
bash /home/user/wb-item5/scripts/check-patch-integrity.sh <v4.patch> <expected-md5> <expected-bytes> [expected-diff-count]
```

输出 bytes / md5 / diffs 实测 vs 预期；任一不符 EXIT=1，先停手回报。脚本已用 v3（86743 / `2eb5520a…39d79` / 13）自测 PASS。

## 夹具强化（#9 硬证据）

`fakecli/@tencent-ai/codebuddy-code/index.js`（非产品代码）：

- 启动即写 `pid.txt` / `ppid.txt` / `mode.txt` / `parent-before.txt`（pid/ppid/argv/时间戳）。
- `ancestor` 模式：`execFileSync` 拉起工具子进程，结束后写 `child-result.txt`（EXIT / SIGNAL / STDOUT / STDERR），再写 `parent-after.txt`（reason=child-exited）。
- 信号留痕：捕获 SIGTERM/SIGINT/SIGHUP 写 `parent-signal.txt`；SIGKILL 无法捕获，`parent-after.txt`/`child-result.txt` 缺失即旁证。
- `standalone` / `sibling`：只存活作目标，不拉子进程。
- 语法已 `node --check` 通过；旧 `pid.txt`/`child-result.txt` 契约与 `post-cli.sh` 兼容。

## v4 新增/更新脚本

| 脚本 | 场景 | 预期 |
| --- | --- | --- |
| `scripts/v4-ancestor-check.sh <bin> <tag>` | 祖先场景：node 父 = 直接目标 | 子进程 EXIT=5、父进程 ALIVE、`parent-after.txt` 存在、`parent-signal.txt` 缺失、文件哈希 diff 为空；归因点名 node 父 PID |
| `scripts/v4-sibling-guard.sh <bin> <tag>` | 对照守卫：bash 父，目标是兄弟 node（正常终端 --force） | EXIT=0、`closed=1`、兄弟目标 KILLED；**不得** exit 5 误拒（#8 回归守卫） |
| `scripts/check-patch-integrity.sh` | 补丁 md5/字节/文件数校验 | 见上 |

既有脚本沿用：`post-service.sh`（#1–#5）、`post-cli.sh`（#6/#7/#8）、`post-respawn.sh`（#10）、`repro-ancestor-refusal.sh`（bash 祖先不误拒复核）。

## v4 全矩阵重跑口径（不只跑 #9）

1. 校验完整性 → 应用 v4 到 `/home/user/wb-v4` → `cargo build -p wb-shift-server` EXIT=0；`cargo test -p wb-shift-core --no-run` 编过；`linux_proc` / `codebuddy_cli` / 全量单测真实跑数。
2. #1 服务 PID/端口/curl 三件套；#2 Cn 关闭 / Ai 隔离；#3 异路径变体二选一结论；#4 launcher + 子进程存活；#5 rotate disabled + 哈希不变。
3. #6 dry-run EXIT=0、`willClose`+`processSnapshot`、`selfTree=clear`；#7 活跃会话 EXIT=3；#8 安全目标 EXIT=0、`closed`=实际终止数、state.json 切目标、目标确实死。
4. #9 祖先：`v4-ancestor-check.sh`，重点核对祖先链**包含直接父进程**（R5 修复点）；#10 respawn 循环不自我终止。
5. 每步前后 sha256 + PID/端口快照；真实 `~/.workbuddy-shift` / `~/.codebuddy` / `~/.codebuddy-rotate` 状态记录。

## A 项归因结论（详见 `logs/leak-baseline/README.md`）

真实家目录空骨架 = **既有测试隔离缺口**，非 v3 运行时回归：基线与补丁二进制在沙箱 env 下 service/CLI 均不写真实家目录；骨架来自未带 `WB_SHIFT_HOME` 的 `cargo test`，基线 targeted tests 复现同一空 db（sha256 `d02d9fea…` 逐字节一致）。

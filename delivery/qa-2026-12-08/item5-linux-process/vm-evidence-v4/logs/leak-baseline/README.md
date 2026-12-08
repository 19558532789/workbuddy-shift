# A. 真实 `~/.workbuddy-shift` 空骨架归因（2026-12-08）

## 结论

**既有测试隔离缺口，不是 v3 补丁引入的产品运行时回归。**

- 产品运行时（service / CLI）在 `HOME=WB_SHIFT_HOME=<沙箱>` 下：基线二进制与 v3 补丁二进制**都不写真实家目录**（分阶段快照均 ABSENT）。
- 真实骨架来自 **`cargo test -p wb-shift-core` 未带 `WB_SHIFT_HOME` 隔离**：部分测试调用产品函数，其 fallback 日志 / 历史库 / 归属索引路径落到默认 `home_dir()`（真实家目录）。
- 基线 `2619901f` 跑同类 targeted tests **同样**在真实家目录生成空 `token_history.db`（sha256 `d02d9fea…`，与补丁轮一致）与空 `usage-origins.json`。

## 证据链

### 1. 基线二进制运行时不泄漏（fresh 沙箱 home-baseline-leak，端口 57951）

脚本 `scripts/leak-baseline-stage.sh` / `leak-baseline-cli.sh`；分阶段快照 `real-home-stages.txt`：

| 阶段 | 真实家目录 |
| --- | --- |
| pre-service | ABSENT |
| after-service（serve 起来） | ABSENT |
| after-helper（install-helper 200） | ABSENT |
| after-dryrun（CLI --dry-run EXIT=0） | ABSENT |
| after-force（CLI --force EXIT=0 closed=1，目标 17174 KILLED） | ABSENT |

### 2. v3 补丁二进制运行时同样不泄漏（fresh 沙箱 home-v3-leak，端口 57952）

脚本 `scripts/leak-stage.sh v3`；`logs/leak-v3/real-home-stages.txt`：pre-service / after-service / after-helper / after-dryrun / after-force 全部 ABSENT；另调 `GET /api/credits/stats` 后仍 ABSENT。

### 3. 全量 `cargo test` 复现泄漏（补丁树，无沙箱 env）

`logs/leak-baseline/15-core-test-repro.log`（EXIT=0）；产物 `16-test-leak-artifacts.txt`：

| 文件 | 说明 |
| --- | --- |
| `token_history.db`（40960 B，sha256 `d02d9fea…`） | token_stats 历史库，空 sessions 表 |
| `usage-origins.json`（`entries:{}` + `backfilledAt`） | usage_origin 归属索引一次性回填标记 |
| `error.log` | `session_groups` maintenance 修复记录：「账号 u1 在同一组内出现多条有效成员记录」 |
| `locks/error-log.lock` | 空锁 |
| `credit_usage_snapshots.json` | credit_usage 快照夹具账号 `acc-ok` |

### 4. 基线测试目标复现同一泄漏（对照）

`logs/leak-baseline/17-baseline-test-compile.log`：基线 `cargo test -p wb-shift-core --no-run` EXIT=0。
`18-baseline-targeted-tests.log`：`repair_session_links` 4 passed、`token_stats` 80 passed、`usage_origin` 21 passed，EXIT=0；真实家目录生成：

- `token_history.db` sha256 `d02d9fea0a2b4ada67af4568098b2ccda1764f725e66006419feebcb3d0de919`（与补丁轮空库**逐字节一致**）
- `usage-origins.json`（空 entries + backfilledAt）

## 写入组件与位置（源码）

- 历史库：`crates/wb-shift-core/src/modules/token_stats/history.rs:36-37` `history_path_at(home)`；`Recorder::open_at(home, …)`，`home` 缺省取 `config::home_dir()`。
- 归属索引：`crates/wb-shift-core/src/modules/usage_origin/mod.rs:77` `store_root()` → `config::store_dir()`；`backfill.rs:68` `backfill_once()`。
- 错误日志：`crates/wb-shift-core/src/modules/error_log.rs:27` `store_dir().join("error.log")`；记录点 `modules/storage/clean/plan.rs:232`（session_links 清理失败）。
- 快照：credit_usage 模块 `credit_usage_snapshots.json`。

这些模块**均不在 v3 补丁 13 文件清单内**；对应测试在基线 `session_groups/tests/maintenance.rs:1138` 等已存在。

## 建议（非 issue #82 范围，供代码 agent 评估）

测试基架统一在 setup 阶段注入临时家目录（设 `WB_SHIFT_HOME=tempdir()`），或上述模块的测试入口全部走注入式 `*_at(home)` 纯函数，避免测试进程回落到真实 `home_dir()`。本次验证未改任何产品代码；泄漏产物已移入本地 `.trash/`，真实家目录当前 ABSENT。

# 第 4 项 · Windows 存储扫描（P0 完成，性能目标未全部达到）

## 改动（P0）

| 文件 | 改动 |
| --- | --- |
| `crates/wb-shift-core/src/modules/storage/roots.rs` | `usage_of` 根路径保留一次 `symlink_metadata` 做无跟随检查；新增 `usage_of_meta`，复用 `DirEntry::metadata`；新增 `usage_and_mtime_of`，一次遍历同时得到体积与最新 mtime。 |
| `.../storage/roots/index.rs` | `children` 从 `Vec<PathBuf>` 改为携带 `Metadata`；`walk_index` 用 `entry.metadata()`，不再对每个路径二次 `symlink_metadata`。 |
| `.../storage/sessions_scan.rs` | `project_index` / `asset_ids` 全部改用 `read_dir` 的 `DirEntry` 元数据；保留 reparse point / symlink / junction 跳过规则。 |
| `.../storage/sessions.rs` | `entry` 对每个已有资产只读一次根元数据，派生类型、体积、mtime。 |
| `.../storage/tests/scan_bench.rs` | 新增手动基准（`#[ignore]`，需 `WB_SHIFT_SCAN_BENCH=1`），`MODE=build|measure`、`SCALE=13k|190k|1m`、`ROOT` 可配；每轮输出 `BENCH_JSON`、protectedPending 与 catalog/probe/sessions 分项。 |
| `.../storage/tests.rs` | `mod scan_bench;`。 |

未改清理前的独立路径/指纹校验；未改其它平台行为。

## 夹具（合成、同机同盘）

| 规模 | 实际文件 | 目录 | 总字节 | 说明 |
| --- | --- | --- | --- | --- |
| 13k | 13,074 | 101 | 6,693,888 | 100×130 + 74 顶层 |
| 190k | 190,001（含 DB） | 14,910 | 6,327,190,208 | projects 22,000 正文、file-history 13,000、受保护 150,000、快扫保留 5,000 |
| 1m | 1,000,000 | 201 | 128,000,000 | 200×5,000，文件名非 `.jsonl`，只测遍历规模 |

环境：Dell G16 7630 / i9-13900HX 24C32T / 31.7 GiB / NVMe SSD / Windows 11 26200 / Defender 实时防护 **开启**（`RealTimeProtectionEnabled=True`，未改配置）/ debug 构建（release 另测但受 I/O 争用影响，见下）。

## 实测（debug，Defender 开）

| 场景 | usage_ms | scan_ms | 分项 | 备注 |
| --- | --- | --- | --- | --- |
| 13k 改前 | 1,970（冷）/ 1,109–1,110（热） | 966（冷）/ 1,248–1,261（热） | catalog 1,239 / probe 21 | 基线 worktree `D:\wb-shift-baseline-2619901f` |
| 13k 改后 | 19（冷） | 64（冷） | catalog 46 / probe 16 / sessions 0 | 30–50× 提升 |
| 190k 改后 R0 | 2,174 | 9,150 | catalog 4,218 / sessions 9,068（total 13,320） | 冷启动 |
| 190k 改后 R1 | 2,425 | 11,328 | — | 热 |
| 190k 改后（含冷启动首扫口径） | usage 5,812（热） | **coldScanMs 316,614**（首扫，protectedPending=true）；最终 scan 26,905（R2）；R0 319,775 / R1 67,441 | cold 首扫 316.6s；`backgroundMs` 365–544；最终 catalog 5,565 / sessions 21,285（26,882） | OS 缓存冷、Defender 对 6.3GB 首次读取；三次连续扫描 319.8s → 67.4s → 26.9s，热后仍远高于 2s |
| 190k 改前 | >300,000 | >300,000 | — | 5 分钟上限内无第一轮结果，任务被停止；可证明旧实现远超 5 分钟 |
| 1m 改后（debug） | 679（热）/ 1,162（冷） | 4,770（热）/ 5,919（冷） | catalog 3,909 / probe 22 / sessions 1,059 | 1,000,000 文件完整计数、无 OOM、无错误 |

- 工程目标：190k 冷启动前台 scan ≤2s、受保护目录后台补算 ≤3s。本轮两种口径都记录：`coldScanMs=316.6s`（作废 protected 缓存后的首次 `scan_at`，`protectedPending=true`）与最终完整 `scanMs=26.9s`（热后第三轮）；**两种口径都未达到 ≤2s**。`background_ms=365–544ms` **达到 ≤3s**。1M 规模验收通过（4.77s 热 / 5.9s 冷，完整返回 1,000,000 文件、128,000,000 字节）。
- 190k 慢的构成是 `catalog` 与 `sessions` 两段逐目录/逐资产元数据读取；此外 6.3GB 夹具首次读盘时 Defender 实时防护对每个目录/文件打开都做扫描，OS 缓存冷时首扫 316s，三次连续扫描才降到 26.9s。这不是 DirEntry 改造回退，而是改造后剩余的必要元数据访问 + 首次读盘成本；在“同机同盘、Defender 开启、debug”约束下，2s 目标不可达。
- release 构建曾启动一轮 190k：R0 `usage 6.8s / scan 530s`，CPU 仅 149s、之后几乎不涨，判断为 1M 夹具新建后 Defender 扫描队列与磁盘 I/O 争用导致的异常样本，已主动停止；**未把该样本当作 release 结论**。

## 正确性

`scan_bench` 每轮断言：
- 分类/资产的文件数、字节、mtime 与夹具 marker 一致；
- `usage_of(client)` 字节 = marker bytes（曾发现一个 0 字节文件，已修正后重跑）；
- 最终总计 = 分类之和（受保护项语义）；
- `protectedPending` 在后台补算完成后转 false；
- 1m 无 panic / OOM。

## P1（未完成）

本轮未实现扫描进度、等待耗时、超时、取消/重试，也未做会话资产体积有界缓存。原因：P0 的 190k 前台 ≤2s 目标未达到，先把 P0 的真实瓶颈和夹具/基线固化；P1 需要新增 progress/cancel 契约（core + Tauri + HTTP + ROUTES/类型/契约测试），在目标未稳定前做会扩大回归面。缓存评估结论：**未证明正确性，不交付缓存**；仅父目录 mtime 无法覆盖子文件原地改写、增删/改名，需要逐资产指纹或版本号，本轮未实现。

## 原始数据

- `measure-13k-before.log`、`measure-190k-after.log`、`measure-190k-cold.log`（冷启动首扫 + 最终 R0–R2）、`measure-1m-after.log`、`measure-190k-release.log`（异常样本）、`build-1m.log`、`fill-1m.log`、`build-190k-v5.log`
- 夹具根 `D:\wb-shift-qa\2026-12-08\item4\fixtures\{13k,190k,1m}`
- 基准源码 `crates/wb-shift-core/src/modules/storage/tests/scan_bench.rs`

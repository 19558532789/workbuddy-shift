# 贡献指南

感谢你愿意改进 WorkBuddy Shift。这个仓库对**改动范围**和**验证**的要求比较严，先花两分钟读完这一页，能省掉一轮来回。

## 先讨论，再动手

- **修 Bug**：可以直接开 PR，但请在描述里写清复现步骤、期望行为与实际行为。
- **新功能 / 行为变更 / 稳定契约调整**：先开 Issue 说明场景与方案，方向确认后再写代码；否则容易做完发现不合适。

## 开工前

1. 读 [AGENTS.md](AGENTS.md) 第 0 节——它是人和 AI agent 的唯一入口，规定分层、契约与门禁。
2. 按改动范围补读 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)（分层与模块职责）与 [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md)（命令、CI、发版）。
3. `git status` 看现状：工作树里可能有别人未提交的改动，**不要** `reset` / `checkout` / `clean` 掉。

## 环境

- Node.js ≥ 20.19，pnpm（版本由 `package.json` 的 `packageManager` 固定，先 `corepack enable pnpm`）
- Rust 工具链（MSRV 以 CI 的 `msrv` job 为准）；跑桌面壳还需要 Tauri 对应平台的系统依赖
- 依赖只在仓库根安装：`pnpm install`

## 本地校验

前端：

```bash
pnpm run typecheck    # tsc strict
pnpm run lint         # warnings 上限 9，新增 warning 即失败
pnpm test             # vitest
```

Rust：

```bash
cargo fmt --all -- --check
cargo clippy -p wb-shift-core -p wb-shift-server -p workbuddy-shift-desktop \
  -p companion-core -p companion-runtime -p companion-desktop \
  --all-targets --no-deps -- -D warnings
cargo test -p wb-shift-core
cargo test -p wb-shift-server
```

仓库级契约：

```bash
node scripts/check-versions.mjs
node scripts/check-command-routes.mjs
node scripts/check-api-contract.mjs
node scripts/check-rust-locks.mjs
node scripts/check-structure.mjs
node scripts/check-companion-contract.mjs
```

CI 跑的是同一批检查，本地先过一遍能少一次红。

## 代码约定（摘要）

- **依赖方向单向**：`src-tauri` / `wb-shift-server` → `wb-shift-core`；core 里不得出现 `tauri::*` / `axum::*`。
- **新增能力顺序**：core 实现（含单测）→ 两个宿主做薄包装 → 前端 `src/lib/api` + `src/lib/types`。
- **三处同源**：命令名 = `ROUTES` key = HTTP 方法/路径，改名必须一起改（`check-command-routes.mjs` 会拦）。
- **不 panic**：生产路径不写 `unwrap()` / `expect()` / `panic!`；锁中毒走 `modules::locks::guard`。
- **文案中文**：注释与用户可见文案用中文；保留现有注释与行为，不做无关重构。
- 完整约束见 AGENTS.md 第 2–9 节。

## 提交与 PR

- 提交信息用 `feat:` / `fix:` / `docs:` / `refactor:` / `test:` / `chore:` 前缀，正文写清「为什么」。
- 一个 PR 只做一件事。涉及会话写入、备份、切号这类数据路径时，说明**失败时的行为**与回滚方式。
- PR 描述里列：动机、影响面、跑过哪些检查、**没跑**哪些及原因——没跑不要说成通过。

## 不要提交

- 真实账号数据：`auth.json`、令牌、账号库、诊断包原件
- `dist/`、`target/`、`node_modules/` 等构建产物
- 与本仓库无关的格式化改动

## 行为

讨论聚焦技术本身，对事不对人。维护者可以拒绝不符合上述约定的改动。

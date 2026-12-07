# item5 Linux 进程误关修复 · 传输包

- 基线 commit: 2619901f25cb17122d01a4129e0fba0a638949e9
- 来源: Windows 工作树 D:\workbuddy-shift（代码 agent 产出，未提交）
- item5.patch: 8 个已跟踪文件的 git diff（LF）
- new/: 5 个未跟踪新文件（LF, UTF-8 无 BOM）

## 已包含（item5 范围）
crates/wb-shift-core/src/modules/codebuddy_cli/mod.rs
crates/wb-shift-core/src/modules/codebuddy_cli/switch.rs
crates/wb-shift-core/src/modules/codebuddy_cli/tests/fixtures.rs
crates/wb-shift-core/src/modules/process/mod.rs
crates/wb-shift-core/src/modules/process/windows/mod.rs
crates/wb-shift-core/src/modules/variant.rs
crates/wb-shift-server/src/cli/mod.rs
crates/wb-shift-server/src/cli/switch.rs
+ process/linux_proc.rs, process/linux_proc_close.rs, process/linux_proc_io.rs
+ codebuddy_cli/linux_close.rs, codebuddy_cli/linux_proc.rs

## 刻意排除（其他任务的 WIP，不属于 item5）
workbuddy_projects、session_link、session_groups、diagnostics、storage、
overview/accounts/sessions 前端、Cargo.toml multipart、Cargo.lock 等。

## vm 落地步骤
1. cd <patched clone @ 2619901f>
2. git apply --check item5.patch && git apply item5.patch
3. cp -r new/* crates/... （按相对路径放置新文件）
4. cargo build -p wb-shift-server

# R9-10 页头三图标可点击 — 复验证据

复验日期：2026-11-28（E 轨 `/d/wb-shift-r9/E`，分支 `r9/track-E`）。
被验提交：`e05be04`（core launcher）、`6f8f982`（两宿主 + `POST /api/clients/open`）、
`5334800`（页头三图标）、`f4308ab`（tool-status 测试）。
复验收口的修复提交：`79d3ca0`（rustfmt），以及紧随其后的一笔「拆文件 + busy 改按图标 + 本目录证据」
（`git log --grep 'R9-10 复验' `）。

## 1. 采集方法

- **WebUI**：`pnpm run build` → 用**已构建**的二进制起服务
  `WB_SHIFT_HOME=<TEMP 沙箱> ./target/debug/workbuddy-shift.exe serve --no-open --port 57914`。
  沙箱 home 保证页面里没有任何真实账号（本页显示「暂无账号」），截图不可能带出邮箱 / 姓名 / token。
- **截图**：Chrome `--headless=new` + CDP（`Page.captureScreenshot` / `Input.dispatchMouseEvent`），
  无第三方依赖；主题用 `localStorage['workbuddy-shift.theme'] = light|dark` 切换（就是设置页外观卡写入的键）。
  脚本与自动生成的 `capture-report-r910.json` 一起留在本目录，便于重跑。
- **HTTP 直连**：`curl -H "Host: 127.0.0.1:57914" POST /api/clients/open`，验证 DTO 校验与错误信封。
- **进程 / 窗口计数**：`tasklist | grep -c WorkBuddy-app.exe`，
  窗口数用 `Get-Process WorkBuddy-app | ? MainWindowTitle`。

## 2. 截图与对应断言

| 文件 | 断言 |
| --- | --- |
| `header-light.png` / `header-dark.png` | 浅色 / 深色下页头右侧 **3 个 `button`**（WorkBuddy、CodeBuddy IDE、CodeBuddy CLI）；VS Code 插件仍是只读 `span`（本轮默认开关下只开了一枚只读标记，`capture-report-r910.json` 的 `readonlySpanGroups` 记为 1）。 |
| `tooltip-workbuddy.png` | tooltip 三态之一「WorkBuddy：未运行 · 点击打开 · 当前账号：…」。 |
| `tooltip-codebuddy-ide.png` | 未安装态文案「未检测到 CodeBuddy IDE · 点击重新检测」。 |
| `tooltip-codebuddy-cli.png` | 未安装态文案「未检测到 CodeBuddy CLI · 点击重新检测」。 |
| `after-click-cli-not-installed.png` | 点未安装的 CLI → 只重检，toast「未检测到 CodeBuddy CLI」；**没有**新开终端。 |
| `after-click-workbuddy.png` | 点已安装的 WorkBuddy → toast「正在打开 WorkBuddy」（HTTP 200 / `action=launched`）。 |
| `busy-current-only.png` + report 的 `openingState` | 打开中的 DOM 真值：WorkBuddy `disabled:true, dimmed:true`，IDE / CLI `disabled:false, dimmed:false` —— busy **只禁用当前图标**。 |
| `after-click-concurrent.png` + report 的 `concurrentToasts` | WorkBuddy 仍在打开时点 CLI：两个图标各自触发一次（两条 toast），不整块灰；截图里 CLI 的 tooltip 仍能弹出。 |

`capture-report-r910.json` 里还记了三个按钮的 `aria-label`、`disabled`（空闲态全为 `false`）、
尺寸（32×32）、打开中的 `openingState` 与并发点击的 `concurrentToasts`。

busy 语义（本轮改造）：`openingKinds` 是**集合**，每个图标 `disabled` 只由自己是否在集合里决定；
连点同一图标只发一次请求（`beginOpening` 返回 `null`），不同图标互不影响、可并发。
纯逻辑在 `src/pages/accounts/hooks/opening-kinds.ts`，单测 `opening-kinds.test.ts`（5 条）。

## 3. 实机四项

| 项 | 结果 |
| --- | --- |
| 运行中点击 → 进程数不变 | **通过**。`WorkBuddy-app.exe` 计数点击前后均为 8，重复点击仍为 8；带窗口的进程始终只有 1 个（PID 32416，窗口标题 `WorkBuddy`），**没有多开窗口 / 多开实例**。 |
| 未运行 → 启动 | **分支已走通但非「冷启动」**：本机 WorkBuddy 由启动器 `D:\WorkBuddy\WorkBuddy.exe` + `versions\5.12.1\WorkBuddy-app.exe` 组成，core 的 `CN_WINDOWS_IMAGES = ["WorkBuddy"]` 只匹配 `WorkBuddy.exe`，因此运行中的客户端被判为「未运行」，点击走的是 `Launch` 分支（`action=launched`），由启动器把已有实例拉到前台。**冷启动（进程数 0 → N）未实测**：关闭 WorkBuddy 会连带关掉本会话，见第 4 节。 |
| 未安装 → 只重检不启动 | **通过**。CodeBuddy IDE 与 CodeBuddy CLI 本机均未安装：HTTP 返回 400 + 可读错误（`未检测到 CodeBuddy CLI…` / `未找到 CodeBuddy CN 程序…`），未 spawn 任何进程；前端未安装分支只调 `refreshClientForKind`（`after-click-cli-not-installed.png`）。 |
| CLI → 新开终端可交互 | **未实测**：本机 `where codebuddy` 空（CLI 未安装），`/api/codebuddy-cli/status` 返回 `installed:false`、`binaryPath:null`（加法式字段正常）。终端 argv 由 `launcher` 单测覆盖三平台（macOS `osascript` 无 `-n`、Windows `cmd /c start "" cmd /k "<abs>"`、Linux 四个终端回退）。 |

**账号未被触碰**：全程没有关闭任何客户端，也没有发起切号；`/api/status` 的 `current` 在整个复验期间不变（沙箱 home 下为 `null`）。未关闭 Shift，未改凭据。

## 4. 未执行项与原因

- **冷启动 / 关闭后重开**：本机唯一的 WorkBuddy 正在运行，且**本会话就跑在它里面**，关闭即终止会话，
  属不可执行项；启动分支本身已被本轮点击反复走到（`action=launched`），未新增实例。
- **CLI 终端交互**：机器上未安装 `codebuddy`，无法实机验证；只用单测覆盖 argv。
- **桌面壳（Tauri）通道**：本轮用 WebUI 走同一 HTTP 命令（`invoke` 与 `fetch` 共用 `ROUTES.open_client`，
  单测 + `check-command-routes.mjs` 保证三者同源）。

## 5. 安全

截图全部来自 `WB_SHIFT_HOME` 沙箱（页面显示「暂无账号」），不含 token、完整邮箱、真实姓名；
报告中出现的路径只有客户端安装路径，不含用户目录内容。

## 6. 已知问题（本轮不改，留给后续立项）

**`WorkBuddy-app.exe` 不在 `CN_WINDOWS_IMAGES` 里，运行中的 WorkBuddy 被判为「未运行」。**

- 现象：本机 WorkBuddy 由启动器 `D:\WorkBuddy\WorkBuddy.exe` + `versions\5.12.1\WorkBuddy-app.exe`
  组成，实际在跑的是后者；`Variant::windows_image_names()` 只列 `WorkBuddy`
  （`crates/wb-shift-core/src/modules/variant.rs` 的 `CN_WINDOWS_IMAGES`），因此
  `process::is_workbuddy_running()` 返回 `false`，页头图标常显「未运行 · 点击打开」。
- 影响面：R9-10 的「运行中只聚焦」分支在这台机器上走不到，点击实际走启动分支（由启动器把已有
  实例拉到前台，**未多开**：进程数 8→8、带窗口实例恒为 1）；同时切号流程的「关进程 → 等退出」
  也依赖同一份镜像名判定，属于同一处根因。
- 为什么不本轮改：改镜像名会同时改变切号 / 关闭路径的「什么算运行中」判据，超出 R9-10 范围，
  需要独立一轮带实机验证（关闭、切号、多窗口三种场景）后单独提交。

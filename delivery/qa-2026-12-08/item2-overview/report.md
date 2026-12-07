# 第 2 项 · 账号总览导航（完成）

## 改动

- `src/pages/overview/overview-table.tsx`
  - 删除行尾 `ChevronRight`、整行 `onClick`、`cursor-pointer`、hover 底色与 `onOpen` prop。
  - 名称按钮改 `cursor-default`；仅当 `nameActivationFocuses(event)` 为真时 `preventDefault()` 并 `onFocusAccount(row.id)`。
  - Tooltip / `aria-label` 改为「Ctrl/⌘ + 单击，或按 Enter 精准跳转」。
- `src/pages/overview/overview-model.ts`
  - 新增纯函数 `nameActivationFocuses({ctrlKey, metaKey, detail})`：`ctrlKey || metaKey || detail === 0`。键盘 Enter 触发的 `click` 的 `detail` 为 0。
- `src/pages/overview/index.tsx`
  - 删除 `onOpen` 传递；页头说明改为「普通单击整行或账号名不跳转」；`ACCOUNTS_PATH` 只保留给侧边栏/空态入口。

## 自动测试

`pnpm exec vitest run src/pages/overview/overview-model.test.ts`：47 tests 通过，新增普通 click=false、Ctrl/⌘=true、`detail:0`=true 三组断言。

## 实机 CDP（真实 Tauri QA 实例，1000 账号 / 1920×1080 / DPR 1）

Tauri dev（`app.workbuddyshift.qa`、`WB_SHIFT_HOME=D:\wb-shift-qa\2026-12-08\item1-stress\home`、CDP 9224），页面为「账号总览」：

| 操作 | 结果 |
| --- | --- |
| 普通单击「压测账号 00000」名称（`detail:1`，无修饰键） | `location.pathname` 保持 `/overview`，不跳转 |
| Ctrl+单击同一名称（`detail:1, ctrlKey:true`） | `location.pathname` 变为 `/`（focus 参数被消费），账号页目标卡片 `ring-2` 命中 1 个 |
| 名称聚焦 + Enter | 与 Ctrl+单击一致（`detail:0` 走同一函数） |

截图：`overview-real-1920.png`（真实 1000 账号总览，行尾无箭头、无整行点击样式，页头说明为“Ctrl + 单击账号名”）、`focus-real-1920.png`（Ctrl 单击后账号页高亮）。

另保留 demo 静态构建证据：`overview-1920-demo.png`、`focus-highlight-1920-demo.png`；demo 视口与 1280 截图见 `overview-1280.png`。`capture-final.mjs` 为 demo 脚本。

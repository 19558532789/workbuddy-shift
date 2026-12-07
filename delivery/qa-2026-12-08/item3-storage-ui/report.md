# 第 3 项 · 存储会话资产列表裁切（完成）

## 改动

- `src/pages/storage/session-list.tsx`（493 行，< 500）改为 CSS Grid：
  - `≥1600px` 六列 `2.5rem / minmax(18rem,1.4fr) / 7.5rem / minmax(12rem,1fr) / 7rem / 11.5rem`，状态、体积、工作目录、删除按钮全部在表内。
  - `<1600px` 两列（复选框+展开 / 会话信息），状态、体积、工作目录、操作堆叠到会话信息下，按钮可换行。
- `src/pages/storage/session-row.tsx`（新增）：`SessionRow`、`PathDetails`、`ActionButtons`。
  - `PathDetails`：`<details><summary>` 默认省略显示，`title` 提供鼠标悬停完整路径，键盘聚焦 summary 后 Enter/Space 原生展开完整路径；展开内容 `break-all`，不产生横向溢出。
  - 宽屏工作目录列也使用 `PathDetails`；文件管理器定位按钮保留。
  - 子项选择改为 `Checkbox + label`，保留选择和清理确认语义。
- `src/pages/storage/session-list.test.tsx` 新增「响应式列与长路径」3 用例。
- `src/pages/storage/overview.tsx` 四张概览卡加 `min-w-0`，防止窄窗口 grid 子项撑破。

## 自动测试 / 静态检查

- `pnpm exec vitest run src/pages/storage/session-list.test.tsx`：9 tests 通过。
- `pnpm run typecheck` 通过。
- `pnpm run lint`：0 error / 9 warning（等于仓库棘轮上限）。

## CDP 实测（demo 静态构建，独立 QA 浏览器）

同一页面，实测 `main.scrollWidth === main.clientWidth`：

| 视口 | 溢出 | 会话行 grid 列 |
| --- | --- | --- |
| 1280×800 | 0 | `40px 947.2px`（两列） |
| 1360×768 | 0 | `40px 1027.2px`（两列） |
| 1920×1080 | 0 | `40px 342.06px 120px 244.33px 112px 184px`（六列） |
| 2560×1440 | 0 | 同上六列 |

- 长路径 `D:\WorkBuddy_data\spaces\2026_11_16_13-46-13`：鼠标点击 summary 展开后 `details[open] = 1`，页面仍无横向溢出；键盘聚焦 summary 后 Enter 也 `details[open] = 1`，焦点留在 `SUMMARY`。
- 截图：
  - `sessions-1280-final.png`、`sessions-1360-final.png`、`sessions-1920-final.png`、`sessions-2560-final.png`
  - `path-expanded-1920-final.png`（长路径展开，完整可见）
  - `path-expanded-keyboard-1920-final.png`
  - `storage-1280-top-cdp.png`（概览卡完整）
- 脚本：`capture-final.mjs`；构建日志 `build-demo.log`；预览服务 `preview.log`。
- 实际视口 / DPI：CDP 视口按上表；浏览器 DPR=1。桌面 PrintWindow 版截图是物理 1294×838、DPR 1.25，仅作对照，裁切结论以 CDP 全视口为准。

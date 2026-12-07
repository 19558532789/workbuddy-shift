@echo off
set WB_SHIFT_HOME=D:\wb-shift-qa\2026-12-08\item1-stress\home
set WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9224
cd /d D:\workbuddy-shift
pnpm exec tauri dev --config D:\wb-shift-qa\2026-12-08\tauri.qa.json > "D:\workbuddy-shift\delivery\qa-2026-12-08\item1-stress\stress-tauri.log" 2>&1

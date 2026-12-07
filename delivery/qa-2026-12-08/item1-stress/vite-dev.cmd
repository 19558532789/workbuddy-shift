@echo off
cd /d D:\workbuddy-shift
pnpm exec vite --config vite.qa.config.mjs > "D:\workbuddy-shift\delivery\qa-2026-12-08\item1-stress\vite-dev.log" 2>&1

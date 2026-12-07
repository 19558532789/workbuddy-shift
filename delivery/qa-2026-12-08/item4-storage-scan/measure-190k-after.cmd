@echo off
set WB_SHIFT_SCAN_BENCH=1
set WB_SHIFT_SCAN_BENCH_MODE=measure
set WB_SHIFT_SCAN_BENCH_SCALE=190k
set WB_SHIFT_SCAN_BENCH_ROOT=D:\wb-shift-qa\2026-12-08\item4\fixtures
"D:\workbuddy-shift\target\debug\deps\wb_shift_core-86cbeef99d04fb1f.exe" modules::storage::tests::scan_bench::storage_scan_scale_bench --ignored --nocapture > "D:\workbuddy-shift\delivery\qa-2026-12-08\item4-storage-scan\measure-190k-after.log" 2>&1

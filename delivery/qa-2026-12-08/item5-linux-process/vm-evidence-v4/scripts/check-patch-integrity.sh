#!/bin/bash
# 补丁完整性校验：字节数 / MD5 / diff 文件数。任一不符即 EXIT=1。
# 用法: check-patch-integrity.sh <patch-file> <expected-md5> <expected-bytes> [expected-diff-count]
set -u
PATCH="${1:?patch file}"
EXP_MD5="${2:?expected md5 (hex, case-insensitive)}"
EXP_BYTES="${3:?expected bytes}"
EXP_DIFF="${4:-}"

fail=0
if [ ! -f "$PATCH" ]; then echo "FAIL: 文件不存在 $PATCH"; exit 1; fi

BYTES=$(stat -c %s "$PATCH")
MD5=$(md5sum "$PATCH" | awk '{print $1}' | tr 'A-F' 'a-f')
DIFF=$(grep -c '^diff --git' "$PATCH" || true)

echo "patch=$PATCH"
echo "bytes:  actual=$BYTES expected=$EXP_BYTES"
echo "md5:    actual=$MD5 expected=$(echo "$EXP_MD5" | tr 'A-F' 'a-f')"
echo "diffs:  actual=$DIFF${EXP_DIFF:+ expected=$EXP_DIFF}"

[ "$BYTES" = "$EXP_BYTES" ] || { echo "FAIL: 字节数不符"; fail=1; }
[ "$MD5" = "$(echo "$EXP_MD5" | tr 'A-F' 'a-f')" ] || { echo "FAIL: MD5 不符"; fail=1; }
if [ -n "$EXP_DIFF" ]; then [ "$DIFF" = "$EXP_DIFF" ] || { echo "FAIL: diff 文件数不符"; fail=1; }; fi

if [ "$fail" -eq 0 ]; then echo "PASS: 完整性一致"; else echo "FAIL: 完整性校验未通过"; fi
exit "$fail"

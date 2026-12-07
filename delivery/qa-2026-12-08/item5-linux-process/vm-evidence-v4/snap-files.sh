#!/bin/bash
# 快照 WB_SHIFT_HOME 下全部文件 sha256；用法: snap-files.sh <输出文件>
source /home/user/wb-item5/env.sh
OUT="${1:?usage: snap-files.sh <out>}"
{
  echo "# snap-files $(date -Iseconds) WB_SHIFT_HOME=$WB_SHIFT_HOME"
  find "$WB_SHIFT_HOME" -type f -print0 2>/dev/null | sort -z | xargs -0 sha256sum 2>/dev/null
} > "$OUT"

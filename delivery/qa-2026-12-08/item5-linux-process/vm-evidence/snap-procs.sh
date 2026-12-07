#!/bin/bash
# 快照进程/端口；用法: snap-procs.sh <输出文件> [pid...]
OUT="${1:?usage: snap-procs.sh <out> [pid...]}"
shift || true
{
  echo "# snap-procs $(date -Iseconds)"
  echo "## ss -ltnp"
  ss -ltnp 2>/dev/null
  echo "## recorded pids"
  for P in "$@"; do
    [ -n "$P" ] && ps -o pid,ppid,etime,stat,args -p "$P" 2>/dev/null || echo "PID $P GONE"
  done
  echo "## pgrep workbuddy"
  pgrep -af workbuddy || echo "(none)"
  echo "## pgrep codebuddy-code"
  pgrep -af "codebuddy-code" || echo "(none)"
} > "$OUT"

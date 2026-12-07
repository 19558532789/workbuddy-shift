#!/bin/bash
# 替代 systemd Restart=always：每 3s 检查记录 PID，不在则重启服务。
# 用法: respawn-loop.sh <bin> <port> <logdir>
source /home/user/wb-item5/env.sh
BIN="$1"; PORT="$2"; LOGDIR="$3"
mkdir -p "$LOGDIR"
while true; do
  CUR=""
  [ -f "$LOGDIR/pid.txt" ] && CUR=$(cat "$LOGDIR/pid.txt")
  if [ -z "$CUR" ] || ! kill -0 "$CUR" 2>/dev/null; then
    setsid nohup "$BIN" serve --port "$PORT" --no-open > "$LOGDIR/stdout.log" 2>> "$LOGDIR/stderr.log" < /dev/null &
    NEW=$!
    echo "$NEW" > "$LOGDIR/pid.txt"
    echo "$(date -Iseconds) respawned pid=$NEW" >> "$LOGDIR/respawn.log"
  fi
  sleep 3
done

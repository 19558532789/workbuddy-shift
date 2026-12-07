#!/bin/bash
# 基线二进制真实家目录归因：分阶段快照真实 ~/.workbuddy-shift。
set -u
SB=/home/user/wb-item5/home-baseline-leak
BIN=/home/user/wb-linux-check/target/debug/workbuddy-shift
PORT=57951
L=/home/user/wb-item5/logs/leak-baseline
export HOME="$SB" WB_SHIFT_HOME="$SB"
snap_real() {
  local tag="$1"
  { echo "# real home snap [$tag] $(date -Iseconds) HOME=$HOME";
    if [ -d /home/user/.workbuddy-shift ]; then
      find /home/user/.workbuddy-shift -type f -printf '%TY-%Tm-%Td %TH:%TM:%TS  %p\n' | sort
      find /home/user/.workbuddy-shift -type f -exec sha256sum {} \;
    else echo "(ABSENT)"; fi
  } >> "$L/real-home-stages.txt"
}
snap_real pre-service
setsid nohup "$BIN" serve --port "$PORT" --no-open > "$L/baseline-stdout.log" 2> "$L/baseline-stderr.log" < /dev/null &
echo $! > "$L/baseline-service.pid"
sleep 3
SV=$(cat "$L/baseline-service.pid")
echo "service pid=$SV"
ps -o pid,ppid,etime,stat,args -p "$SV" || echo "SERVICE DEAD"
ss -ltnp | grep "$PORT" || echo "PORT CLOSED"
snap_real after-service
curl -s -X POST -H "Host: 127.0.0.1:$PORT" -H "Content-Type: application/json" -d '{}' \
  -w "\nhelper HTTP=%{http_code}\n" "http://127.0.0.1:$PORT/api/codebuddy-cli/install-helper" | tee "$L/helper.txt"
snap_real after-helper

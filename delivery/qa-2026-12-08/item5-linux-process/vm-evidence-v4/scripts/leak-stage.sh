#!/bin/bash
# 通用分阶段真实家目录归因脚本：用法 leak-stage.sh <bin> <sandbox> <port> <tag>
set -u
BIN="${1:?bin}"; SB="${2:?sandbox}"; PORT="${3:?port}"; TAG="${4:?tag}"
L=/home/user/wb-item5/logs/leak-$TAG
mkdir -p "$L" "$SB/.workbuddy-shift/backups" "$SB/.codebuddy/sessions" "$SB/.codebuddy-rotate"
export HOME="$SB" WB_SHIFT_HOME="$SB"
cat > "$SB/.workbuddy-shift/accounts.json" <<'JSON'
[
  { "id":"acc-cn-a","uid":"100001","email":"cn-a@example.com","nickname":"a","variant":"cn","domain":"cn.example.com","access_token":"fake-a","refresh_token":"fake-ra" },
  { "id":"acc-cn-b","uid":"100002","email":"cn-b@example.com","nickname":"b","variant":"cn","domain":"cn.example.com","access_token":"fake-b","refresh_token":"fake-rb" }
]
JSON
snap_real() {
  local tag="$1"
  { echo "# real home snap [$tag] $(date -Iseconds) HOME=$HOME";
    if [ -d /home/user/.workbuddy-shift ]; then
      find /home/user/.workbuddy-shift -type f -printf '%TY-%Tm-%Td %TH:%TM:%TS  %p\n' | sort
      find /home/user/.workbuddy-shift -type f -exec sha256sum {} \;
    else echo "(ABSENT)"; fi
  } >> "$L/real-home-stages.txt"
}
: > "$L/real-home-stages.txt"
snap_real pre-service
setsid nohup "$BIN" serve --port "$PORT" --no-open > "$L/stdout.log" 2> "$L/stderr.log" < /dev/null &
echo $! > "$L/service.pid"; sleep 3
SV=$(cat "$L/service.pid"); echo "service pid=$SV"
ps -o pid,ppid,etime,stat,args -p "$SV" || echo "SERVICE DEAD"
ss -ltnp | grep "$PORT" || echo "PORT CLOSED"
snap_real after-service
curl -s -X POST -H "Host: 127.0.0.1:$PORT" -H "Content-Type: application/json" -d '{}' \
  -w "\nhelper HTTP=%{http_code}\n" "http://127.0.0.1:$PORT/api/codebuddy-cli/install-helper" | tee "$L/helper.txt"
snap_real after-helper
"$BIN" switch acc-cn-b --dry-run > "$L/dryrun.json" 2> "$L/dryrun.stderr"; echo "dryrun EXIT=$?"
snap_real after-dryrun
DIR=/home/user/wb-item5/fakecli
rm -f "$DIR"/pid.txt
setsid node "$DIR/@tencent-ai/codebuddy-code/index.js" standalone < /dev/null > "$DIR/node-$TAG.log" 2>&1 &
sleep 1; P=$(cat "$DIR/pid.txt"); echo "fake cli pid=$P"
NOW=$(node -e "console.log(Date.now())")
cat > "$SB/.codebuddy/sessions/$P.json" <<JSON
{ "pid": $P, "lastHeartbeat": $NOW, "startedAt": $NOW, "cwd": "/home/user/wb-item5" }
JSON
"$BIN" switch acc-cn-b --force > "$L/force.json" 2> "$L/force.stderr"; echo "force EXIT=$?"
cat "$L/force.json"; echo
sleep 1
ps -o pid,etime,args -p "$P" >/dev/null 2>&1 && echo "fake cli $P ALIVE" || echo "fake cli $P KILLED"
snap_real after-force

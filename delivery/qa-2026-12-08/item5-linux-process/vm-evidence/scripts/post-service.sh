#!/bin/bash
# 改后服务面验证：服务持续 / rotate disabled / CN-AI 隔离 / launcher 不误伤 / 自留存。
# 用法: post-service.sh <bin> <port> <tag>
set -u
source /home/user/wb-item5/env.sh
BIN="${1:?bin}"; PORT="${2:?port}"; TAG="${3:-post}"
L=/home/user/wb-item5/logs/$TAG-service
mkdir -p "$L"
FAKE=/home/user/wb-item5/fake
LAUNCH=/home/user/wb-item5/fake-launcher

{
echo "## post-service $(date -Iseconds) bin=$BIN port=$PORT"
echo "### commit"; git -C /home/user/wb-patched rev-parse HEAD 2>/dev/null || true

# 1) 起服务
setsid nohup "$BIN" serve --port "$PORT" --no-open > "$L/stdout.log" 2> "$L/stderr.log" < /dev/null &
SV=$!; echo "$SV" > "$L/service.pid"
sleep 3
echo "### service pid=$SV"
ps -o pid,ppid,etime,stat,args -p "$SV" || echo "SERVICE NOT ALIVE"
ss -ltnp | grep "$PORT" || echo "PORT NOT LISTENING"

# 2) 装 CLI helper（CLI 用；服务面不依赖）
curl -s -X POST -H "Host: 127.0.0.1:$PORT" -H "Content-Type: application/json" -d '{}' \
  -w "\nhelper HTTP=%{http_code}\n" "http://127.0.0.1:$PORT/api/codebuddy-cli/install-helper"

# 3) 假客户端
setsid "$FAKE/usr/bin/workbuddy" 3600 < /dev/null > /dev/null 2>&1 &
echo $! > "$L/fake-cn.pid"
setsid "$FAKE/usr/bin/workbuddy-ai" 3600 < /dev/null > /dev/null 2>&1 &
echo $! > "$L/fake-ai.pid"
setsid "$FAKE/alt/path/workbuddy" 3600 < /dev/null > /dev/null 2>&1 &
echo $! > "$L/fake-alt.pid"
setsid node "$LAUNCH/bin/workbuddy-shift.js" 3600 < /dev/null > "$L/launcher.log" 2>&1 &
echo $! > "$L/launcher.pid"
sleep 1
echo "### fixture pids: cn=$(cat $L/fake-cn.pid) ai=$(cat $L/fake-ai.pid) alt=$(cat $L/fake-alt.pid) launcher=$(cat $L/launcher.pid)"
ps -o pid,ppid,etime,args -p "$(cat $L/fake-cn.pid),$(cat $L/fake-ai.pid),$(cat $L/fake-alt.pid),$(cat $L/launcher.pid)"

/home/user/wb-item5/snap-files.sh "$L/files-before.sha256"
/home/user/wb-item5/snap-procs.sh "$L/procs-before.txt" "$SV" "$(cat $L/fake-cn.pid)" "$(cat $L/fake-ai.pid)" "$(cat $L/fake-alt.pid)" "$(cat $L/launcher.pid)"

# 4) rotate 状态 + 显式 run（未启用）
echo "### rotate status"
curl -s -H "Host: 127.0.0.1:$PORT" -w "\nHTTP=%{http_code}\n" "http://127.0.0.1:$PORT/api/rotate/status"
echo "### rotate run (expect disabled)"
curl -s -X POST -H "Host: 127.0.0.1:$PORT" -H "Content-Type: application/json" -d '{}' \
  -w "\nHTTP=%{http_code}\n" "http://127.0.0.1:$PORT/api/rotate/run"

# 5) 显式切号 restart:true（detached，避免 wrapper cmdline 命中）
cat > "$L/trigger.sh" <<INNER
#!/bin/bash
source /home/user/wb-item5/env.sh
curl -s -N -o "$L/switch-body.txt" -w "switch curl_exit=%{exitcode} http=%{http_code} time=%{time_total}\n" \
  -H "Host: 127.0.0.1:$PORT" -H "Content-Type: application/json" \
  -X POST "http://127.0.0.1:$PORT/api/switch" \
  -d '{"accountId":"acc-cn-b","restart":true}' >> "$L/switch-curl.txt" 2>&1
INNER
chmod +x "$L/trigger.sh"
setsid bash "$L/trigger.sh" < /dev/null > /dev/null 2>&1 &
sleep 4

echo "### after switch"
ps -o pid,ppid,etime,stat,args -p "$SV" || echo "SERVICE $SV DEAD"
ss -ltnp | grep "$PORT" || echo "PORT CLOSED"
for f in fake-cn fake-ai fake-alt launcher; do
  P=$(cat "$L/$f.pid")
  ps -o pid,etime,args -p "$P" >/dev/null 2>&1 && echo "$f $P ALIVE" || echo "$f $P DEAD"
done
echo "### switch curl"; cat "$L/switch-curl.txt" 2>/dev/null; echo "### switch body"; cat "$L/switch-body.txt" 2>/dev/null
echo "### service stderr tail"; tail -30 "$L/stderr.log"

/home/user/wb-item5/snap-files.sh "$L/files-after.sha256"
/home/user/wb-item5/snap-procs.sh "$L/procs-after.txt" "$SV" "$(cat $L/fake-cn.pid)" "$(cat $L/fake-ai.pid)" "$(cat $L/fake-alt.pid)" "$(cat $L/launcher.pid)"
echo "### file hash diff (header excluded)"
diff <(tail -n +2 "$L/files-before.sha256") <(tail -n +2 "$L/files-after.sha256") || true
} 2>&1 | tee "$L/console.txt"

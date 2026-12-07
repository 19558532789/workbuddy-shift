#!/bin/bash
# 改后：setsid + 3s 拉起循环模拟 systemd Restart=always；切号期间/之后服务不再自我终止。
# 用法: post-respawn.sh <bin> <port> <tag>
set -u
source /home/user/wb-item5/env.sh
BIN="${1:?bin}"; PORT="${2:?port}"; TAG="${3:-post}"
L=/home/user/wb-item5/logs/$TAG-respawn
mkdir -p "$L"

{
echo "## post-respawn $(date -Iseconds) bin=$BIN port=$PORT"
echo "## systemctl --user: $(systemctl --user status 2>&1 | head -1)"
setsid bash /home/user/wb-item5/respawn-loop.sh "$BIN" "$PORT" "$L" < /dev/null > /dev/null 2>&1 &
LOOP=$!; echo "$LOOP" > "$L/loop.pid"
sleep 5
SV=$(cat "$L/pid.txt" 2>/dev/null)
echo "loop pid=$LOOP service pid=$SV"
ps -o pid,ppid,etime,args -p "$SV" || echo "service not up"
ss -ltnp | grep "$PORT" || echo "port not listening"

echo "### trigger switch restart:true"
cat > "$L/trigger.sh" <<INNER
#!/bin/bash
source /home/user/wb-item5/env.sh
curl -s -N -o "$L/switch-body.txt" -w "switch curl_exit=%{exitcode} http=%{http_code}\n" \
  -H "Host: 127.0.0.1:$PORT" -H "Content-Type: application/json" \
  -X POST "http://127.0.0.1:$PORT/api/switch" \
  -d '{"accountId":"acc-cn-b","restart":true}' >> "$L/switch-curl.txt" 2>&1
INNER
chmod +x "$L/trigger.sh"
setsid bash "$L/trigger.sh" < /dev/null > /dev/null 2>&1 &
sleep 6
SV2=$(cat "$L/pid.txt" 2>/dev/null)
echo "### after switch: recorded pid=$SV2"
ps -o pid,ppid,etime,stat,args -p "$SV2" || echo "service DEAD"
ss -ltnp | grep "$PORT" || echo "port CLOSED"
echo "### respawn log"; cat "$L/respawn.log" 2>/dev/null || echo "(no respawn entries = service never died)"
echo "### switch curl"; cat "$L/switch-curl.txt" 2>/dev/null
echo "### service stderr tail"; tail -20 "$L/stderr.log"
} 2>&1 | tee "$L/console.txt"

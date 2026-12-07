#!/bin/bash
# 改前基线：POST /api/switch restart:true 观察服务是否被自身关闭分支 SIGTERM
source /home/user/wb-item5/env.sh
PORT=57921
OUT=/home/user/wb-item5/logs/baseline-serve/switch-e2e.txt
PIDFILE=/home/user/wb-item5/logs/baseline-serve/pid.txt
SID=$(sed 's/SERVICE_PID=//' "$PIDFILE")
{
  echo "## trigger $(date -Iseconds)"
  echo "recorded service pid=$SID"
  echo "--- before: pid alive? ---"
  ps -o pid,ppid,stat,args -p "$SID" || echo "PID $SID NOT ALREADY GONE"
  echo "--- before: ss port ---"
  ss -ltnp | grep "$PORT" || echo "PORT NOT LISTENING"
  echo "--- POST /api/switch ---"
  curl -s -N -o /tmp/switch-body.txt -w "curl_exit=%{exitcode} http=%{http_code} time=%{time_total}\n" \
    -H "Host: 127.0.0.1:$PORT" -H "Content-Type: application/json" \
    -X POST "http://127.0.0.1:$PORT/api/switch" \
    -d '{"accountId":"acc-cn-b","restart":true}'
  echo "--- switch body ---"
  cat /tmp/switch-body.txt 2>/dev/null; echo
  sleep 2
  echo "--- after 2s: pid alive? ---"
  ps -o pid,ppid,stat,args -p "$SID" || echo "PID $SID GONE AFTER SWITCH"
  echo "--- after: ss port ---"
  ss -ltnp | grep "$PORT" || echo "PORT CLOSED AFTER SWITCH"
  echo "--- after: reconnect probe ---"
  curl -s -o /tmp/reprobe.txt -w "reprobe curl_exit=%{exitcode} http=%{http_code}\n" \
    -H "Host: 127.0.0.1:$PORT" "http://127.0.0.1:$PORT/api/accounts" || echo "RECONNECT FAILED"
  echo "--- service stderr tail ---"
  tail -30 /home/user/wb-item5/logs/baseline-serve/stderr.log
  echo "--- service stdout tail ---"
  tail -30 /home/user/wb-item5/logs/baseline-serve/stdout.log
} >> "$OUT" 2>&1

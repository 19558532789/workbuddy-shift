#!/bin/bash
source /home/user/wb-item5/env.sh
export SHIFT_BIN=/home/user/wb-linux-check/target/debug/workbuddy-shift
export SHIFT_TARGET=acc-cn-b
DIR=/home/user/wb-item5/fakecli
rm -f "$DIR"/pid.txt "$DIR"/mode.txt "$DIR"/child-result.txt "$DIR"/standalone-exited.txt
OUT=/home/user/wb-item5/logs/cli-baseline-ancestor.txt
{
  echo "## ancestor baseline (fixture v2) $(date -Iseconds) bin=$SHIFT_BIN"
  setsid node "$DIR/@tencent-ai/codebuddy-code/index.js" ancestor < /dev/null > "$DIR/node-stdout.log" 2> "$DIR/node-stderr.log" &
  sleep 2
  if [ -f "$DIR/pid.txt" ]; then P=$(cat "$DIR/pid.txt"); else P="?"; fi
  echo "fake-cli pid=$P"
  echo "--- tree t+2s ---"
  ps -o pid,ppid,stat,args -p "$P" 2>/dev/null || echo "PARENT GONE ALREADY"
  echo "--- wait up to 20s ---"
  for i in $(seq 1 20); do
    [ -f "$DIR/child-result.txt" ] && break
    kill -0 "$P" 2>/dev/null || { echo "parent died at t+${i}s"; break; }
    sleep 1
  done
  echo "--- after ---"
  ps -o pid,ppid,stat,args -p "$P" 2>/dev/null || echo "PARENT ($P) DEAD"
  echo "--- child-result.txt ---"
  cat "$DIR/child-result.txt" 2>/dev/null || echo "(no child-result.txt: parent killed before recording)"
  echo "--- node stderr ---"; cat "$DIR/node-stderr.log" 2>/dev/null
  echo "--- shift binary alive? ---"
  pgrep -af "target/debug/workbuddy-shift" || echo "no shift binary"
  echo "--- state.json ---"; cat /home/user/wb-item5/home/.codebuddy-rotate/state.json 2>/dev/null
} >> "$OUT" 2>&1

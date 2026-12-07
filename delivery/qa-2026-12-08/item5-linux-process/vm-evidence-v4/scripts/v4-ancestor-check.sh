#!/bin/bash
# v4 祖先场景强化验证：node 父进程拉起工具子进程（目标 = 直接父）。
# 预期：子进程 EXIT=5（self-tree）、父进程零信号存活、零写入；
# 硬证据：parent-before.txt / parent-after.txt 存在、parent-signal.txt 缺失、child-result.txt。
# 用法: v4-ancestor-check.sh <bin> <tag>
set -u
source /home/user/wb-item5/env.sh
BIN="${1:?bin}"; TAG="${2:-v4}"
L=/home/user/wb-item5/logs/$TAG-ancestor
mkdir -p "$L"
DIR=/home/user/wb-item5/fakecli
export SHIFT_BIN="$BIN" SHIFT_TARGET=acc-cn-b

{
echo "## v4 ancestor check $(date -Iseconds) bin=$BIN"
rm -f "$DIR"/pid.txt "$DIR"/ppid.txt "$DIR"/parent-*.txt "$DIR"/child-result.txt "$DIR"/mode.txt

/home/user/wb-item5/snap-files.sh "$L/before.sha256"
setsid node "$DIR/@tencent-ai/codebuddy-code/index.js" ancestor < /dev/null > "$DIR/node-ancestor.log" 2>&1 &
sleep 2; AP=$(cat "$DIR/pid.txt" 2>/dev/null); echo "ancestor node pid=$AP"

# 等子进程结果（最多 20s）
for i in $(seq 1 20); do [ -f "$DIR/child-result.txt" ] && break; kill -0 "$AP" 2>/dev/null || break; sleep 1; done

echo "### child result"; cat "$DIR/child-result.txt" 2>/dev/null || echo "(no child result)"
echo "### parent evidence"
for f in parent-before.txt parent-after.txt parent-signal.txt; do
  if [ -f "$DIR/$f" ]; then echo "-- $f"; cat "$DIR/$f"; else echo "-- $f ABSENT"; fi
done
ps -o pid,ppid,etime,stat,args -p "$AP" >/dev/null 2>&1 && echo "ANCESTOR $AP ALIVE (zero signal)" || echo "ANCESTOR $AP DEAD"
/home/user/wb-item5/snap-files.sh "$L/after.sha256"
echo "### hash diff (expect empty: zero writes)"
diff <(tail -n +2 "$L/before.sha256") <(tail -n +2 "$L/after.sha256") || true
} 2>&1 | tee "$L/console.txt"

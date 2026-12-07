#!/bin/bash
# v4 回归守卫：直接父是 bash、目标是兄弟 node（正常终端 --force 场景）。
# 工具进程与目标 node 同为 bash 子进程（兄弟），目标不在工具祖先链上。
# 预期：EXIT=0、closed=1、兄弟目标被杀；**不得**退化成 exit 5 self-tree 误拒。
# 用法: v4-sibling-guard.sh <bin> <tag>
set -u
source /home/user/wb-item5/env.sh
BIN="${1:?bin}"; TAG="${2:-v4}"
L=/home/user/wb-item5/logs/$TAG-sibling
mkdir -p "$L"
DIR=/home/user/wb-item5/fakecli
export SHIFT_BIN="$BIN" SHIFT_TARGET=acc-cn-b

{
echo "## v4 sibling guard $(date -Iseconds) bin=$BIN"
rm -f "$DIR"/pid.txt "$DIR"/ppid.txt "$DIR"/parent-*.txt "$DIR"/child-result.txt

setsid node "$DIR/@tencent-ai/codebuddy-code/index.js" sibling < /dev/null > "$DIR/node-sibling.log" 2>&1 &
sleep 1; T=$(cat "$DIR/pid.txt"); echo "sibling target pid=$T"
NOW=$(node -e "console.log(Date.now())")
mkdir -p "$HOME/.codebuddy/sessions"
cat > "$HOME/.codebuddy/sessions/$T.json" <<JSON
{ "pid": $T, "lastHeartbeat": $NOW, "startedAt": $NOW, "cwd": "/home/user/wb-item5" }
JSON

echo "### process tree before"
ps -eo pid,ppid,comm,args | grep -E "codebuddy-code|workbuddy-shift" | grep -v grep

/home/user/wb-item5/snap-files.sh "$L/before.sha256"
echo "### force run (bash parent, sibling target)"
"$BIN" switch acc-cn-b --force > "$L/force.json" 2> "$L/force.stderr"
echo "EXIT=$?" | tee "$L/force-exit.txt"
cat "$L/force.json"; echo
echo "### stderr"; cat "$L/force.stderr"
sleep 1
ps -o pid,ppid,stat,args -p "$T" >/dev/null 2>&1 && echo "sibling $T ALIVE (NOT killed)" || echo "sibling $T KILLED"
/home/user/wb-item5/snap-files.sh "$L/after.sha256"
echo "### hash diff"
diff <(tail -n +2 "$L/before.sha256") <(tail -n +2 "$L/after.sha256") || true
} 2>&1 | tee "$L/console.txt"

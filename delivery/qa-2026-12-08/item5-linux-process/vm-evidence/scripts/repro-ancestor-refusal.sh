#!/bin/bash
# 专项复现：终端/bash 父进程下 `--force` 是否被祖先守卫误拒（issue #82 Linux 回归）。
# 用法: repro-ancestor-refusal.sh <bin> <tag>
set -u
source /home/user/wb-item5/env.sh
BIN="${1:?bin}"; TAG="${2:-repro}"
L=/home/user/wb-item5/logs/$TAG-ancestor-repro
mkdir -p "$L"
DIR=/home/user/wb-item5/fakecli
export SHIFT_BIN="$BIN" SHIFT_TARGET=acc-cn-b

{
echo "## repro $(date -Iseconds) bin=$BIN"

# 1) 合成 CLI 会话
rm -f "$DIR"/pid.txt "$DIR"/child-result.txt
setsid node "$DIR/@tencent-ai/codebuddy-code/index.js" standalone < /dev/null > "$DIR/node-repro.log" 2>&1 &
sleep 1; P=$(cat "$DIR/pid.txt"); echo "fake cli pid=$P"
NOW=$(node -e "console.log(Date.now())")
mkdir -p "$HOME/.codebuddy/sessions"
cat > "$HOME/.codebuddy/sessions/$P.json" <<JSON
{ "pid": $P, "lastHeartbeat": $NOW, "startedAt": $NOW, "cwd": "/home/user/wb-item5" }
JSON

# 2) 进程树快照（含本 shell 祖先链）
echo "### ps tree before"
ps -eo pid,ppid,comm,args | grep -E "codebuddy-code|workbuddy-shift|bash" | grep -v grep

# 3) 记录 --force 前哈希
/home/user/wb-item5/snap-files.sh "$L/before.sha256"

# 4) --force（经 bash 父进程拉起，模拟终端切号）
echo "### force run"
"$BIN" switch acc-cn-b --force > "$L/force.json" 2> "$L/force.stderr"
echo "EXIT=$?" | tee "$L/force-exit.txt"
cat "$L/force.json"; echo
echo "### stderr"; cat "$L/force.stderr"

# 5) 目标存活 + 写入核对
sleep 1
ps -o pid,ppid,comm,args -p "$P" >/dev/null 2>&1 && echo "fake cli $P ALIVE (not killed)" || echo "fake cli $P DEAD"
/home/user/wb-item5/snap-files.sh "$L/after.sha256"
echo "### hash diff"
diff <(tail -n +2 "$L/before.sha256") <(tail -n +2 "$L/after.sha256") || true
} 2>&1 | tee "$L/console.txt"

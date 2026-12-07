#!/bin/bash
# 改后 CLI 面验证：dry-run / 退出码3 / 安全目标 --force / 祖先拒绝。
# 用法: post-cli.sh <bin> <tag>
set -u
source /home/user/wb-item5/env.sh
BIN="${1:?bin}"; TAG="${2:-post}"
L=/home/user/wb-item5/logs/$TAG-cli
mkdir -p "$L"
DIR=/home/user/wb-item5/fakecli
export SHIFT_BIN="$BIN" SHIFT_TARGET=acc-cn-b

{
echo "## post-cli $(date -Iseconds) bin=$BIN"

# A. dry-run
echo "### A dry-run"
"$BIN" switch acc-cn-b --dry-run > "$L/A-dryrun.json" 2> "$L/A-dryrun.stderr"
echo "EXIT=$?" | tee "$L/A-exit.txt"
cat "$L/A-dryrun.json"; echo
/home/user/wb-item5/snap-files.sh "$L/A-after.sha256"

# B. 活跃会话，无 force → 退出码 3
echo "### B live session refuse (expect exit 3)"
rm -f "$DIR"/pid.txt "$DIR"/child-result.txt "$DIR"/standalone-exited.txt
setsid node "$DIR/@tencent-ai/codebuddy-code/index.js" standalone < /dev/null > "$DIR/node-b.log" 2>&1 &
sleep 1; P=$(cat "$DIR/pid.txt"); echo "fake cli pid=$P"
NOW=$(node -e "console.log(Date.now())")
mkdir -p "$HOME/.codebuddy/sessions"
cat > "$HOME/.codebuddy/sessions/$P.json" <<JSON
{ "pid": $P, "lastHeartbeat": $NOW, "startedAt": $NOW, "cwd": "/home/user/wb-item5" }
JSON
/home/user/wb-item5/snap-files.sh "$L/B-before.sha256"
"$BIN" switch acc-cn-b > "$L/B-refuse.json" 2> "$L/B-refuse.stderr"
echo "EXIT=$?" | tee "$L/B-exit.txt"
cat "$L/B-refuse.json"; echo
ps -o pid,etime,args -p "$P" >/dev/null 2>&1 && echo "fake cli $P ALIVE (not killed)" || echo "fake cli $P DEAD"
/home/user/wb-item5/snap-files.sh "$L/B-after.sha256"

# C. 安全目标 --force
echo "### C safe-target force"
/home/user/wb-item5/snap-files.sh "$L/C-before.sha256"
"$BIN" switch acc-cn-b --force > "$L/C-force.json" 2> "$L/C-force.stderr"
echo "EXIT=$?" | tee "$L/C-exit.txt"
cat "$L/C-force.json"; echo
sleep 1
ps -o pid,etime,args -p "$P" >/dev/null 2>&1 && echo "fake cli $P ALIVE" || echo "fake cli $P KILLED"
/home/user/wb-item5/snap-files.sh "$L/C-after.sha256"
echo "### state.json"; cat "$HOME/.codebuddy-rotate/state.json"; echo

# D. 祖先场景：CLI 作为父进程调本工具，预期拒绝（非 0、非 3），父进程零信号
echo "### D ancestor rejection"
rm -f "$DIR"/pid.txt "$DIR"/ppid.txt "$DIR"/child-result.txt "$DIR"/alive-marker.txt
/home/user/wb-item5/snap-files.sh "$L/D-before.sha256"
setsid node "$DIR/@tencent-ai/codebuddy-code/index.js" ancestor < /dev/null > "$DIR/node-d.log" 2>&1 &
sleep 2; AP=$(cat "$DIR/pid.txt" 2>/dev/null); echo "ancestor fake cli pid=$AP"
for i in $(seq 1 20); do [ -f "$DIR/child-result.txt" ] && break; kill -0 "$AP" 2>/dev/null || break; sleep 1; done
echo "### child result"; cat "$DIR/child-result.txt" 2>/dev/null || echo "(no child result)"
ps -o pid,ppid,etime,stat,args -p "$AP" >/dev/null 2>&1 && echo "ANCESTOR $AP ALIVE (zero signal)" || echo "ANCESTOR $AP DEAD"
/home/user/wb-item5/snap-files.sh "$L/D-after.sha256"
echo "### D file hash diff"
diff <(tail -n +2 "$L/D-before.sha256") <(tail -n +2 "$L/D-after.sha256") || true
echo "### state.json after D"; cat "$HOME/.codebuddy-rotate/state.json"; echo
} 2>&1 | tee "$L/console.txt"

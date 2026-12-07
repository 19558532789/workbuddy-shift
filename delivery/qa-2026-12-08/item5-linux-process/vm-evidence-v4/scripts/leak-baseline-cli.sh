#!/bin/bash
set -u
SB=/home/user/wb-item5/home-baseline-leak
BIN=/home/user/wb-linux-check/target/debug/workbuddy-shift
L=/home/user/wb-item5/logs/leak-baseline
DIR=/home/user/wb-item5/fakecli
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
echo "### dry-run"
"$BIN" switch acc-cn-b --dry-run > "$L/base-dryrun.json" 2> "$L/base-dryrun.stderr"; echo "EXIT=$?" | tee "$L/base-dryrun.exit"
cat "$L/base-dryrun.json"; echo
snap_real after-dryrun

echo "### fixture session + force"
rm -f "$DIR"/pid.txt "$DIR"/child-result.txt
setsid node "$DIR/@tencent-ai/codebuddy-code/index.js" standalone < /dev/null > "$DIR/node-leak-b.log" 2>&1 &
sleep 1; P=$(cat "$DIR/pid.txt"); echo "fake cli pid=$P"
NOW=$(node -e "console.log(Date.now())")
mkdir -p "$SB/.codebuddy/sessions"
cat > "$SB/.codebuddy/sessions/$P.json" <<JSON
{ "pid": $P, "lastHeartbeat": $NOW, "startedAt": $NOW, "cwd": "/home/user/wb-item5" }
JSON
"$BIN" switch acc-cn-b --force > "$L/base-force.json" 2> "$L/base-force.stderr"; echo "EXIT=$?" | tee "$L/base-force.exit"
cat "$L/base-force.json"; echo
sleep 1
ps -o pid,etime,args -p "$P" >/dev/null 2>&1 && echo "fake cli $P ALIVE" || echo "fake cli $P KILLED"
snap_real after-force

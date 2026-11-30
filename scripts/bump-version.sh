#!/bin/bash
# 统一 bump 版本：usage: sh scripts/bump-version.sh 0.1.5
#
# 版本单一来源是根 Cargo.toml 的 [workspace.package] version：本脚本只改这一处，
# 再同步各 Node 包 / Tauri 配置 / Cargo.lock 里 workspace 成员的 version。
# 完成后调用 scripts/check-versions.mjs 复核（不一致会直接失败）。
set -e

# 用法与版本号格式校验：纯字符串检查，不读写任何文件，因此放在依赖检查之前
# （缺 perl 的机器上，不带参数运行仍应先看到用法提示）。
V=$1
if [ -z "$V" ]; then
  echo "用法: sh scripts/bump-version.sh <新版本，如 0.1.5>"
  exit 1
fi
if ! printf '%s' "$V" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)?$'; then
  echo "bump-version: 版本号不合法：$V（期望形如 0.1.5）" >&2
  exit 1
fi

# 前置依赖检查：必须早于**任何会改动工作树的动作**。
# 下面的改写全是原地覆盖、不是事务：缺命令时 `set -e` 只会让脚本停在半路，
# 留下一半新一半旧的版本号（`git status` 里混着无关改动，排查代价很高）。
# 因此缺依赖一律在第一次写文件之前以可读信息退出，工作树一个字节都不动。
# grep / awk / sed / tr 属于 POSIX 基础工具（能跑 sh 就一定有），不单独检查。

# ---------------------------------------------------------------------------
# 依赖探测：不只看「找得到」，还要看「跑得起来」
# ---------------------------------------------------------------------------
# `command -v` 只证明 PATH 里有这个名字，证明不了进程能起来。实测 PortableGit 的
# perl5.X.Y.exe 就是这种形态：文件在、`command -v perl` 通过，一执行就报
# `error while loading shared libraries: msys-perl5_XX.dll: cannot open shared object file`
# 然后退出。旧实现放行后脚本一路跑到逐文件原地改写才被 `set -e` 打断，正是「一半新
# 一半旧」的来源。所以探测必须真跑一次版本开关。
#
# 三种结果分开报，因为修法完全不同（换 PATH 治不了缺 DLL）：
#   0 = 能跑
#   1 = 找到了，但一执行就失败（启动即崩：缺 DLL / 被信号打死）
#   2 = `-v` 与 `--version` 都退出非 0，无法确认它可用
#
# 结果写全局变量而不是用返回值携带输出：`x=$(false)` 在 `set -e` 下会直接终止脚本，
# 探测失败会退化成「静默中止」，反而更难排查。
BUMP_PROBE_RC=0
BUMP_PROBE_OUTPUT=""
BUMP_PROBE_FIRST_LINE=""

# 探测输出压成首行：报错要能定位，但不能把整段 perl 帮助刷满终端。
first_line_of() {
  printf '%s\n' "$1" | sed -n '1p'
}

# 输出里是否带「加载器 / 运行时根本没起来」的特征。
# 真实症状见上方 PortableGit 例；Windows 缺依赖库的另一种文案是
# `STATUS_ENTRYPOINT_NOT_FOUND`（procedure entry point ... could not be located
# in the dynamic link library ...）。这些与「不支持 -v」必须区分：后者进程正常
# 启动，只是把参数当非法参数拒绝。
probe_looks_like_loader_failure() {
  case "$1" in
    *"error while loading shared libraries"*) return 0 ;;
    *"cannot open shared object file"*) return 0 ;;
    *.[Dd][Ll][Ll]*) return 0 ;;
    *"Entry Point Not Found"*) return 0 ;;
    *"procedure entry point"*) return 0 ;;
    *"dynamic link library"*) return 0 ;;
  esac
  return 1
}

# 探测一个**已解析出绝对路径**的命令：先 `-v`（POSIX 惯例，perl / node 都支持），
# 不支持再回退 `--version`。退出码恒为 0，结论看 BUMP_PROBE_RC。
probe_cmd() {
  _probe_name=$1
  if BUMP_PROBE_OUTPUT=$("$_probe_name" -v 2>&1); then
    BUMP_PROBE_RC=0
    return 0
  else
    _probe_rc_short=$?
  fi
  if BUMP_PROBE_OUTPUT=$("$_probe_name" --version 2>&1); then
    BUMP_PROBE_RC=0
    return 0
  else
    _probe_rc_long=$?
  fi
  BUMP_PROBE_FIRST_LINE=$(first_line_of "$BUMP_PROBE_OUTPUT")
  # 被信号打死（退出码 >= 128）说明进程起来后崩了，不是参数问题。
  if [ "$_probe_rc_short" -ge 128 ] || [ "$_probe_rc_long" -ge 128 ]; then
    BUMP_PROBE_RC=1
    return 0
  fi
  if probe_looks_like_loader_failure "$BUMP_PROBE_OUTPUT"; then
    BUMP_PROBE_RC=1
    return 0
  fi
  BUMP_PROBE_RC=2
  return 0
}

require_cmd() {
  _cmd=$1
  _why=$2
  _howto=$3
  if ! command -v "$_cmd" >/dev/null 2>&1; then
    printf 'bump-version: 缺少必需命令 %s，脚本已中止；工作树未做任何修改。\n' "$_cmd" >&2
    printf '\n  为什么需要它：\n%s\n' "$_why" >&2
    printf '\n  怎么补：\n%s\n' "$_howto" >&2
    printf '\n  验证：%s -v 能打印版本号就说明已就绪。\n' "$_cmd" >&2
    exit 1
  fi

  # 找到之后必须证明它能跑：命令名交给 shell 解析可能又走一次 PATH 查找，
  # 直接用 `command -v` 的解析结果，报错信息里也能带上具体路径。
  _cmd_path=$(command -v "$_cmd")
  probe_cmd "$_cmd_path"

  case "$BUMP_PROBE_RC" in
    0)
      return 0
      ;;
    1)
      printf 'bump-version: 已找到 %s（%s），但它一执行就失败，脚本已中止；工作树未做任何修改。\n' \
        "$_cmd" "$_cmd_path" >&2
      printf '\n  实际报错（首行）：\n    %s\n' "${BUMP_PROBE_FIRST_LINE:-（没有输出）}" >&2
      if probe_looks_like_loader_failure "$BUMP_PROBE_OUTPUT"; then
        printf '\n  这是「缺 DLL / 共享库」的典型症状：可执行文件在，但加载器找不到它依赖的库。\n' >&2
        printf '  往 PATH 里加目录治不了这种故障，要换一个自带运行时的完整安装（见下）。\n' >&2
      fi
      printf '\n  为什么需要它：\n%s\n' "$_why" >&2
      printf '\n  怎么补：\n%s\n' "$_howto" >&2
      printf '\n  验证：%s -v 能打印版本号就说明已就绪。\n' "$_cmd" >&2
      exit 1
      ;;
    *)
      printf 'bump-version: 已找到 %s（%s），但 `-v` 与 `--version` 都退出非 0，无法确认它可用，脚本已中止；工作树未做任何修改。\n' \
        "$_cmd" "$_cmd_path" >&2
      printf '\n  实际输出（首行）：\n    %s\n' "${BUMP_PROBE_FIRST_LINE:-（没有输出）}" >&2
      printf '\n  为什么需要它：\n%s\n' "$_why" >&2
      printf '\n  怎么补：\n%s\n' "$_howto" >&2
      printf '\n  验证：%s -v 能打印版本号就说明已就绪。\n' "$_cmd" >&2
      exit 1
      ;;
  esac
}

require_cmd perl '    bump-version.sh 用 perl 做「只改命中位置那一处」的原地改写：Cargo.toml 的
    [workspace.package] version、package.json / tauri.conf.json 的顶层 "version"、
    Cargo.lock 里 workspace 成员的 [[package]] 段。sed 无法可靠地限定在某个表格内，
    所以没有等价的替代实现。' '    Git Bash / Git for Windows：Git 自带的 perl 在 <Git 安装目录>/usr/bin，默认不在 PATH 上。
      ls "/c/Program Files/Git/usr/bin/perl.exe"         # 先确认文件真的在
      export PATH="/c/Program Files/Git/usr/bin:$PATH"   # 写进 ~/.bashrc 可持久生效
      perl -v                                            # 能打印版本号才算修好
    便携版 / 裁剪版 Git（实测 WorkBuddy 内置的 PortableGit）：该目录里只有 perl5.X.Y.exe，
    既没有 perl.exe，也可能缺它依赖的 msys-perl5_XX.dll —— 这种加 PATH 也只会拿到
    「error while loading shared libraries」，直接装一个独立 perl：
      winget install StrawberryPerl.StrawberryPerl       # 装完新开一个终端再试
    macOS / Linux：perl 一般随系统提供；缺失时 brew install perl / sudo apt install perl'

require_cmd node '    脚本末尾用 node 跑 scripts/check-versions.mjs 复核所有版本来源是否一致
    （6 个 crate、package.json、tauri.conf.json、npm 平台包、Cargo.lock）。
    这一步在文件已经改完之后才执行，所以必须在动手之前就确认 node 可用。' '    安装 Node.js ≥ 20.19（根 package.json 的 engines 字段）：
      winget install OpenJS.NodeJS.LTS   # Windows
      brew install node                  # macOS
    或使用 corepack / 版本管理器；装完确认 node -v 不低于 20.19。'

cd "$(dirname "$0")/.." || exit 1

# ---------------------------------------------------------------------------
# 回滚快照：动手之前先存一份「动手前的状态」
# ---------------------------------------------------------------------------
# 依赖探测过了也挡不住中途失败（磁盘满、perl 在某个文件上出错、末尾复核不通过）。
# 原地改写到一半失败就会留下「一半新一半旧」，而工作树里可能还有用户自己的 WIP——
# 直接 `git checkout -- .` 会把 WIP 一起丢掉。所以第一次写文件前先把当前 diff 存成
# 快照补丁，失败后「先 checkout 丢掉半成品，再把快照 apply 回来」即可精确复原。
#
# 注意方向：补丁是**动手前**的状态快照，复原要用正向 `git apply`；反向 `-R` 会去撤销
# 用户原有的 WIP，正好把事情弄反。**故意不要求工作树干净**（带 WIP 发版是允许的能力）。
BUMP_WRITES_STARTED=0
BUMP_PATCH=""

bump_patch_begin() {
  BUMP_WRITES_STARTED=1
  # 文件名带 PID：同一秒里重跑一次不会覆盖上一份回滚键（那等于把撤销点弄丢了）。
  _patch="bump-version-$(date +%Y%m%d-%H%M%S)-$$.patch"
  if ! git diff >"$_patch" 2>/dev/null; then
    # 连 git diff 都拿不到（不是 git 工作树 / git 不可用）：不阻塞发版，只是没有回滚键。
    rm -f "$_patch"
    printf 'bump-version: 警告：无法生成回滚补丁（git diff 失败），失败后只能靠版本控制手工还原。\n' >&2
    return 0
  fi
  if [ -s "$_patch" ]; then
    BUMP_PATCH=$_patch
    printf 'bump-version: 已把动手前的工作树差异保存为快照补丁：\n  %s/%s\n' "$PWD" "$BUMP_PATCH"
    printf '              本次 bump 若失败，按提示 `git checkout -- .` 再 `git apply %s` 即可复原。\n' \
      "$BUMP_PATCH"
  else
    rm -f "$_patch"
    printf 'bump-version: 动手前工作树是干净的，本次 bump 若失败可用 `git checkout -- .` 还原。\n'
  fi
  return 0
}

bump_patch_done() {
  if [ -n "$BUMP_PATCH" ] && [ -f "$BUMP_PATCH" ]; then
    rm -f "$BUMP_PATCH"
  fi
  BUMP_PATCH=""
}

# 失败出口统一在这里给回滚提示：脚本里每条失败路径都是 `set -e` 直接退出，
# 逐个 `exit` 点补提示既啰嗦又容易漏，用 EXIT 陷阱收口最稳。
bump_fail_hint() {
  _rc=$?
  if [ "$_rc" -eq 0 ]; then
    return 0
  fi
  if [ "$BUMP_WRITES_STARTED" -eq 0 ]; then
    printf '\nbump-version: 本次 bump 中止（退出码 %s），停在第一次写文件之前，工作树未被修改。\n' \
      "$_rc" >&2
    return 0
  fi
  printf '\nbump-version: 本次 bump 失败（退出码 %s），工作树可能停在「一半新一半旧」。\n' "$_rc" >&2
  if [ -n "$BUMP_PATCH" ] && [ -f "$BUMP_PATCH" ]; then
    printf '  回滚到动手前的状态（两行都要执行，顺序不能换）：\n' >&2
    printf '    git checkout -- .        # 丢掉本次 bump 的半成品\n' >&2
    printf '    git apply %s   # 把动手前就有的 WIP 原样放回\n' "$BUMP_PATCH" >&2
    printf '  快照补丁是「动手前」的状态，所以要正向 apply；反向 -R 会误删你原有的 WIP。\n' >&2
    printf '  补丁保留在原处，确认不再需要后再手动删除。\n' >&2
  else
    printf '  回滚：git checkout -- .  （动手前工作树是干净的，没有需要保留的 WIP）\n' >&2
  fi
}
trap bump_fail_hint EXIT

bump_patch_begin

# 1) 单一版本源：根 Cargo.toml 的 [workspace.package] version（只改该段里的 version 行）
perl -0pi -e 's/(\[workspace\.package\]\r?\n[ \t]*version[ \t]*=[ \t]*")[^"]*(")/${1}'"$V"'${2}/' Cargo.toml
SOURCE_VERSION=$(grep -A6 '^\[workspace\.package\]' Cargo.toml | grep -m1 '^version' | sed 's/.*"\(.*\)"/\1/' | tr -d '\r')
if [ "$SOURCE_VERSION" != "$V" ]; then
  echo "bump-version: 更新 Cargo.toml 的 [workspace.package] version 失败（当前 $SOURCE_VERSION）" >&2
  exit 1
fi

# 2) Node 包与 Tauri 配置里的顶层 version 字段
for f in package.json src-tauri/tauri.conf.json npm/package.json companion-ui/package.json; do
  perl -pi -e 's/^([ \t]*"version"[ \t]*:[ \t]*")[^"]*(")/${1}'"$V"'${2}/' "$f"
done
for f in npm/platform/*/package.json; do
  perl -pi -e 's/^([ \t]*"version"[ \t]*:[ \t]*")[^"]*(")/${1}'"$V"'${2}/' "$f"
done
# 主包 optionalDependencies 引用平台包的版本（key 一定是 workbuddy-shift-<platform>-<arch>）
perl -pi -e 's/("workbuddy-shift-[a-z0-9-]+"[ \t]*:[ \t]*")[^"]*(")/${1}'"$V"'${2}/g' npm/package.json

# 3) Cargo.lock：每个 workspace 成员一条 [[package]] version，必须一起升，
#    否则 --locked 构建会认为 lock 与 manifest 不一致。成员名从根 Cargo.toml 的
#    [workspace] members 推导（不依赖 cargo / 联网）。
WORKSPACE_MEMBER_DIRS=$(awk '
  /^\[workspace\]/ { in_ws = 1; next }
  in_ws && /^\[/ { in_ws = 0 }
  in_ws && /^[ \t]*members[ \t]*=[ \t]*\[/ { in_members = 1 }
  in_members { print }
  in_members && /\]/ { in_members = 0 }
' Cargo.toml | grep -o '"[^"]*"' | tr -d '"')
WORKSPACE_MEMBERS=""
for member_dir in $WORKSPACE_MEMBER_DIRS; do
  member_name=$(awk '/^\[package\]/{in_pkg=1; next} in_pkg && /^\[/{in_pkg=0} in_pkg' "$member_dir/Cargo.toml" \
    | grep -m1 '^name[ \t]*=' | sed 's/.*"\(.*\)".*/\1/' | tr -d '\r')
  if [ -z "$member_name" ]; then
    echo "bump-version: 无法从 $member_dir/Cargo.toml 读取 package.name" >&2
    exit 1
  fi
  WORKSPACE_MEMBERS="$WORKSPACE_MEMBERS $member_name"
done
if [ -z "$WORKSPACE_MEMBERS" ]; then
  echo "bump-version: 无法从 Cargo.toml 的 [workspace] members 推导 workspace 包名" >&2
  exit 1
fi

for member_name in $WORKSPACE_MEMBERS; do
  perl -0pi -e "s/(\[\[package\]\]\r?\nname = \"$member_name\"\r?\nversion = \")[^\"]*(\")/\${1}$V\${2}/g" Cargo.lock
done

# 4) 复核：所有版本来源一致（含 Cargo.lock 里的 workspace 成员）
node scripts/check-versions.mjs
# 复核通过之后补丁才是多余的：它是失败时的「撤销键」，成功时留着只会污染工作树。
bump_patch_done
echo "所有版本已同步为 $V（单一来源：Cargo.toml [workspace.package] version）"

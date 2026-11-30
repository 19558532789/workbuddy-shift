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
require_cmd() {
  _cmd=$1
  _why=$2
  _howto=$3
  if command -v "$_cmd" >/dev/null 2>&1; then
    return 0
  fi
  printf 'bump-version: 缺少必需命令 %s，脚本已中止；工作树未做任何修改。\n' "$_cmd" >&2
  printf '\n  为什么需要它：\n%s\n' "$_why" >&2
  printf '\n  怎么补：\n%s\n' "$_howto" >&2
  printf '\n  验证：%s -v 能打印版本号就说明已就绪。\n' "$_cmd" >&2
  exit 1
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
echo "所有版本已同步为 $V（单一来源：Cargo.toml [workspace.package] version）"

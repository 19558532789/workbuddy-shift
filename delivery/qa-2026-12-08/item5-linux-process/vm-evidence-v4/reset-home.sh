#!/bin/bash
# 复位沙箱 HOME：旧目录移入本地废纸篓，重建骨架（夹具账号，无真实数据）。
set -e
source /home/user/wb-item5/env.sh
HOME_DIR=/home/user/wb-item5/home
if [ -d "$HOME_DIR" ]; then
  TRASH=/home/user/wb-item5/.trash/home-$(date +%Y%m%d-%H%M%S)-$$
  mkdir -p "$TRASH"
  mv "$HOME_DIR" "$TRASH/"
  echo "old home -> $TRASH/"
fi
mkdir -p "$HOME_DIR/.workbuddy-shift/backups" "$HOME_DIR/.codebuddy/sessions" \
         "$HOME_DIR/.codebuddy-rotate" "$HOME_DIR/.local/share/CodeBuddyExtension"
cat > "$HOME_DIR/.workbuddy-shift/accounts.json" <<'JSON'
[
  {
    "id": "acc-cn-a", "uid": "100001", "email": "cn-a@example.com",
    "nickname": "synthetic-cn-a", "note": "sandbox fixture A",
    "variant": "cn", "domain": "cn.example.com",
    "access_token": "fake-token-cn-a", "refresh_token": "fake-refresh-cn-a"
  },
  {
    "id": "acc-cn-b", "uid": "100002", "email": "cn-b@example.com",
    "nickname": "synthetic-cn-b", "note": "sandbox fixture B",
    "variant": "cn", "domain": "cn.example.com",
    "access_token": "fake-token-cn-b", "refresh_token": "fake-refresh-cn-b"
  }
]
JSON
echo "home skeleton reset at $HOME_DIR"

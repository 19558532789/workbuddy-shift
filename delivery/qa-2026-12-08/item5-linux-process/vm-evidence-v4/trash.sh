#!/bin/bash
# 本地废纸篓等价物：移动到 .trash/<timestamp>/，禁止 rm -rf 删用户/夹具数据。
TARGET="${1:?usage: trash.sh <path>}"
TRASH=/home/user/wb-item5/.trash/$(date +%Y%m%d-%H%M%S)-$$
mkdir -p "$TRASH"
mv "$TARGET" "$TRASH/" && echo "moved $TARGET -> $TRASH/"

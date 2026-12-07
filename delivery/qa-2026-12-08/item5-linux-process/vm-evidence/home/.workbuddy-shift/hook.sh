#!/bin/sh
payload=$(cat)
printf '%s\n' "$payload" >> '/home/user/wb-item5/home/.workbuddy-shift/hook-events.jsonl'
printf '{}'

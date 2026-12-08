#!/bin/bash
source /home/user/wb-item5/env.sh
curl -s -N -o "/home/user/wb-item5/logs/post-respawn/switch-body.txt" -w "switch curl_exit=%{exitcode} http=%{http_code}\n"   -H "Host: 127.0.0.1:57934" -H "Content-Type: application/json"   -X POST "http://127.0.0.1:57934/api/switch"   -d '{"accountId":"acc-cn-b","restart":true}' >> "/home/user/wb-item5/logs/post-respawn/switch-curl.txt" 2>&1

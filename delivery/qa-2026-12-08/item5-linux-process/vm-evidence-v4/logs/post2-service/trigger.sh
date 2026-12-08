#!/bin/bash
source /home/user/wb-item5/env.sh
curl -s -N -o "/home/user/wb-item5/logs/post2-service/switch-body.txt" -w "switch curl_exit=%{exitcode} http=%{http_code} time=%{time_total}\n"   -H "Host: 127.0.0.1:57932" -H "Content-Type: application/json"   -X POST "http://127.0.0.1:57932/api/switch"   -d '{"accountId":"acc-cn-b","restart":true}' >> "/home/user/wb-item5/logs/post2-service/switch-curl.txt" 2>&1

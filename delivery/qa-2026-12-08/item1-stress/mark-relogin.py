import json
p = r'D:\wb-shift-qa\2026-12-08\item1-stress\home\.workbuddy-shift\accounts.json'
with open(p, encoding='utf-8') as f:
    data = json.load(f)
for account in data:
    account['needs_relogin'] = True
    account['needsRelogin'] = True
    account['needs_relogin_reason'] = '压测夹具：无真实凭据，跳过积分查询'
with open(p, 'w', encoding='utf-8') as f:
    json.dump(data, f, ensure_ascii=False, indent=2)
print('updated', len(data))

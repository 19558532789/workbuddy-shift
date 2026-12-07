import json, os, sqlite3, sys, time
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor

ROOT = Path(r"D:\wb-shift-qa\2026-12-08\item1-stress\home")
CLIENT = ROOT / ".workbuddy"
STORE = ROOT / ".workbuddy-shift"
ACCOUNTS = 1000
SESSIONS = 100000

now = int(time.time() * 1000)
accounts = []
for i in range(ACCOUNTS):
    accounts.append({
        "id": f"stress-{i:05d}",
        "uid": f"stress-uid-{i:05d}",
        "email": f"stress-{i:05d}@example.com",
        "nickname": f"压测账号 {i:05d}",
        "variant": "cn" if i % 2 == 0 else "ai",
        "expiresAt": now + 30 * 86400000,
        "refreshExpiresAt": now + 60 * 86400000,
        "refreshedAt": now - 3600000,
        "createdAt": now - 90 * 86400000,
        "lastUsedAt": now - (i % 48) * 3600000,
        "lastUsedClient": "workbuddy" if i % 3 else "codebuddy-ide",
        "needsRelogin": i % 97 == 0,
        "needsReloginReason": "压测夹具：刷新令牌已失效" if i % 97 == 0 else None,
    })
STORE.mkdir(parents=True, exist_ok=True)
(STORE / "accounts.json").write_text(json.dumps(accounts, ensure_ascii=False, indent=2), encoding="utf-8")
print(f"accounts={len(accounts)}", flush=True)

CLIENT.mkdir(parents=True, exist_ok=True)
db = CLIENT / "workbuddy.db"
if db.exists():
    db.unlink()
conn = sqlite3.connect(db)
conn.execute("""CREATE TABLE sessions (
    id TEXT PRIMARY KEY, cwd TEXT, user_id TEXT, title TEXT, custom_title TEXT,
    created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
    deleted_at INTEGER, is_playground INTEGER NOT NULL DEFAULT 0
)""")
conn.execute("CREATE INDEX idx_sessions_user ON sessions(user_id)")
rows = []
for i in range(SESSIONS):
    pid = f"p{i // 200:03d}-{i % 200:03d}"
    rows.append((pid, "D:/stress/proj", "stress-uid-00000", f"压测会话 {i}", None, 1700000000 + i, 1700000000 + i, None, 0))
conn.executemany("INSERT INTO sessions VALUES (?,?,?,?,?,?,?,?,?)", rows)
conn.commit()
conn.close()
print(f"sessions={SESSIONS}", flush=True)

# File tree: 100k project jsonl + 50k file-history + 50k traces + 800k binaries = 1,000,000.
def make_files(args):
    root, sub, per, size = args
    base = Path(root)
    d = base
    d.mkdir(parents=True, exist_ok=True)
    ext = ".jsonl" if "projects" in root else ".bin"
    for j in range(per):
        p = d / f"{sub}-{j:04d}{ext}"
        with open(p, "wb") as f:
            if size:
                f.write(b"x" * size)
    return per

def plan():
    jobs = []
    for g in range(500):
        jobs.append((str(CLIENT / "projects" / f"d{g:04d}"), f"p{g:03d}", 200, 512))
    for g in range(500):
        jobs.append((str(CLIENT / "file-history" / f"h{g:04d}"), f"h{g:03d}", 100, 256))
    for g in range(500):
        jobs.append((str(CLIENT / "traces" / f"t{g:04d}"), f"t{g:03d}", 100, 256))
    for g in range(800):
        jobs.append((str(CLIENT / "binaries" / f"b{g:04d}"), f"b{g:03d}", 1000, 0))
    return jobs

start = time.time()
with ThreadPoolExecutor(max_workers=12) as ex:
    done = 0
    for n in ex.map(make_files, plan(), chunksize=4):
        done += n
print(f"files={done} elapsed_s={time.time()-start:.1f}", flush=True)
(ROOT / "fixture.txt").write_text("item1 stress fixture 1000 accounts / 100000 sessions / 1000000 files", encoding="utf-8")


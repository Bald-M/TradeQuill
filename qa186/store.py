import sys, sqlite3, os, json, datetime as dt
from pathlib import Path
root = Path(os.environ["APPDATA"]) / "com.tradequill.desktop"
db = root / "tradequill.sqlite3"
assert os.environ.get("GITHUB_ACTIONS") == 'true' and os.environ.get('RUNNER_ENVIRONMENT') == 'github-hosted'
assert db.is_file()
today = dt.date.today()
action = sys.argv[1]
with sqlite3.connect(db, timeout=5) as c:
    version = c.execute("PRAGMA user_version").fetchone()[0]
    if action in ("seed", "legacy-seed"):
        assert c.execute("select count(*) from customers").fetchone()[0] == 0
        c.execute("insert into customers(name) values('QA186')")
        if action == "seed":
            for offset, tag in [(0,'TODAY'), (-1,'OVERDUE')]:
                c.execute("insert into follow_up_tasks(customer_id,due_at,content) values(1,?,?)",
                          ((today+dt.timedelta(days=offset)).isoformat()+'T09:00','QA186-'+tag))
    if action == "fail-record":
        c.execute("CREATE TRIGGER qa186_fail BEFORE INSERT ON reminder_deliveries BEGIN SELECT RAISE(ABORT,'QA186 record failure'); END")
    if action == "fix-record":
        c.execute("DROP TRIGGER qa186_fail")
    if action == "clear":
        c.execute("delete from reminder_deliveries")
    if action in ("upgrade","retained"):
        assert c.execute("select count(*) from customers where name='QA186'").fetchone()[0] == 1
    sent = [row[0] for row in c.execute("select local_date from reminder_deliveries order by local_date")]
    markers = c.execute("SELECT count(*) FROM customers WHERE name='QA186'").fetchone()[0]
    print(json.dumps(dict(schema=version,action=action,day=today.isoformat(),deliveries=sent,synthetic_customers=markers)))
    if action=="legacy-seed": assert version == (15 if os.environ["QA_PHASE"]=="stable" else 13) and markers==1
    if action in ("new","upgrade"): assert version == 16
    if action == "unsent": assert not sent
    if action == "sent": assert sent == [today.isoformat()]
    if action == "early":
        assert dt.datetime.now().hour < 9 and sent == [(today-dt.timedelta(days=1)).isoformat()]
        assert c.execute("select count(*) from follow_up_tasks where completed=0 and due_at<?", (today.isoformat()+"T00:00",)).fetchone()[0]==2
    if action == "next": assert sent == [(today-dt.timedelta(days=1)).isoformat(), today.isoformat()]
    assert c.execute("PRAGMA quick_check").fetchone()[0] == "ok"

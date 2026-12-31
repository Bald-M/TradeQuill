use super::*;
use std::fs;
use std::path::Path;

const UID: &str = "019401ab-19ef-7249-8223-000000000001";
const LOG: &str = "019401ab-19ef-7249-8223-000000000002";

fn legacy(dir: &Path, token: &str) {
    let db = Connection::open(dir.join("agent-access.sqlite3")).unwrap();
    db.execute_batch(include_str!("../schema_v1.sql")).unwrap();
    db.execute(
        "INSERT INTO ops_agents (id,name,client,platform,permission,status,token_ref,token_hash,
            version,updated_by,updated_at,created_at)
         VALUES (?1,'Legacy','codex','windows','read','active','agent-'||?1,?2,4,
                 'local-user','2026-09-02T00:00:00Z','2026-09-01T00:00:00Z')",
        [UID, &sha256_hex(token)],
    )
    .unwrap();
    db.execute(
        "INSERT INTO ops_audit_log VALUES (?1,'2026-09-03T00:00:00Z',?2,'rules_get','ok',NULL,27)",
        [LOG, UID],
    )
    .unwrap();
}

#[tokio::test]
async fn old_registration_authenticates_over_mcp_and_can_be_reset_and_disabled() {
    let _serial = crate::storage::TEST_DATA_GATE.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let token = uuid::Uuid::now_v7().to_string();
    legacy(dir.path(), &token);
    let keys = MemoryStore::default();
    keys.set(&format!("agent-{UID}"), &token).unwrap();
    let (runtime, port) = running(dir.path()).await;
    let db = store::open(dir.path()).unwrap();
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        5
    );
    let audit = store::recent_audit(&db, 1).unwrap();
    assert_eq!(audit[0].agent_name.as_deref(), Some("Legacy"));
    assert_eq!(audit[0].duration_ms, 27);
    assert_eq!(version(&db, UID), 4);
    let mut rpc = Rpc::new(port, Some(&token));
    rpc.initialize().await;
    let (status, response) = rpc.whoami().await;
    assert_eq!(status, 200);
    let identity: Value =
        serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(identity["name"], "Legacy");
    assert_eq!(identity["client"], "codex");
    assert_eq!(rpc.tool("rules_get", json!({})).await["ok"], true);
    assert_eq!(version(&db, UID), 4);
    let reset = registry::reset_token(&db, &keys, runtime.index(), UID).unwrap();
    assert_eq!(reset.agent.id, UID);
    assert!(registry::get_token(&keys, UID).unwrap().as_deref() == Some(&reset.token));
    assert_eq!(tools_list_status(port, &token).await, 401);
    let mut new_rpc = Rpc::new(port, Some(&reset.token));
    new_rpc.initialize().await;
    assert_eq!(new_rpc.whoami().await.0, 200);
    registry::set_status(&db, runtime.index(), UID, AgentStatus::Disabled).unwrap();
    assert_eq!(new_rpc.whoami().await.0, 403);
    runtime.stop().await;
}

#[test]
fn simultaneous_opens_leave_one_separate_verified_v1_snapshot_and_preserve_ids() {
    let dir = tempfile::tempdir().unwrap();
    let token = uuid::Uuid::now_v7().to_string();
    legacy(dir.path(), &token);
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| {
                barrier.wait();
                let db = store::open(dir.path()).unwrap();
                assert_eq!(store::list_agents(&db).unwrap()[0].id, UID);
            });
        }
    });
    let db = store::open(dir.path()).unwrap();
    for (table, uid) in [("ops_agents", UID), ("ops_audit_log", LOG)] {
        let sql = format!("SELECT id,uid FROM {table}");
        assert_eq!(
            db.query_row(&sql, [], |r| Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?
            )))
            .unwrap(),
            (1, uid.into())
        );
        let valid = db.query_row(
            r#"SELECT instr(sql,'AUTOINCREMENT')>0 AND
                EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name='id' AND pk=1 AND type='INTEGER')
                AND EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name='uid' AND type='TEXT' AND "notnull")
                AND EXISTS (SELECT 1 FROM pragma_index_list(?1) i WHERE i."unique" AND NOT i.partial
                    AND (SELECT group_concat(name) FROM pragma_index_info(i.name))='uid')
                AND NOT EXISTS (SELECT 1 FROM pragma_foreign_key_list(?1))
                FROM sqlite_schema WHERE type='table' AND name=?1"#,
            [table],
            |r| r.get::<_, bool>(0),
        ).unwrap();
        assert!(valid, "{table}");
    }
    assert!(db
        .prepare(
            "SELECT 1 FROM pragma_index_list('ops_audit_log') i JOIN pragma_index_info(i.name) c
         WHERE NOT i.partial AND c.seqno=0 AND c.name='agent_id'"
        )
        .unwrap()
        .exists([])
        .unwrap());
    let backups = dir.path().join("agent-access-backups");
    let files = fs::read_dir(&backups)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(files.len(), 1);
    let backup = Connection::open(files[0].path()).unwrap();
    assert_eq!(
        backup
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    for (conn, key) in [(&backup, "id"), (&db, "uid")] {
        let sql = format!("SELECT 1 FROM ops_agents a JOIN ops_audit_log l ON l.agent_id=a.{key}
            WHERE a.{key}=?1 AND l.{key}=?2 AND a.token_ref='agent-'||?1 AND a.token_hash=?3 AND a.version=4");
        assert!(conn
            .prepare(&sql)
            .unwrap()
            .exists([UID, LOG, &sha256_hex(&token)])
            .unwrap());
    }
    assert!(!dir.path().join("safety-backups").exists());
}

#[test]
fn unrecognized_negative_schema_cannot_bypass_the_backup() {
    let dir = tempfile::tempdir().unwrap();
    legacy(dir.path(), "fixture");
    let path = dir.path().join("agent-access.sqlite3");
    Connection::open(&path)
        .unwrap()
        .pragma_update(None, "user_version", -1)
        .unwrap();
    let before = fs::read(&path).unwrap();
    assert!(store::open(dir.path()).is_err());
    assert!(fs::read(&path).unwrap() == before);
}

#[test]
fn blocked_backup_or_late_copy_error_preserves_original_bytes_and_allows_retry() {
    for conflict in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        legacy(dir.path(), "fixture");
        let path = dir.path().join("agent-access.sqlite3");
        let backups = dir.path().join("agent-access-backups");
        if conflict {
            // Fail after copying rows, when the new audit index is created.
            Connection::open(&path)
                .unwrap()
                .execute("CREATE TABLE ops_audit_log_agent(blocker TEXT)", [])
                .unwrap();
        } else {
            fs::write(&backups, "blocked").unwrap();
        }
        let before = fs::read(&path).unwrap();
        for _ in 0..2 {
            let error = store::open(dir.path()).unwrap_err();
            assert!(!error.contains("ops_") && !error.contains("CREATE TABLE"));
            assert_eq!(fs::read(&path).unwrap(), before);
        }
        if conflict {
            assert_eq!(fs::read_dir(&backups).unwrap().count(), 0);
            Connection::open(&path)
                .unwrap()
                .execute("DROP TABLE ops_audit_log_agent", [])
                .unwrap();
        } else {
            fs::remove_file(&backups).unwrap();
        }
        let db = store::open(dir.path()).unwrap();
        assert_eq!(store::list_agents(&db).unwrap()[0].id, UID);
        assert_eq!(version(&db, UID), 4);
        assert_eq!(fs::read_dir(&backups).unwrap().count(), 1);
    }
}

#[test]
fn interrupted_source_upgrade_preserves_v2_and_reopens_with_paid_access_off() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("agent-access.sqlite3");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(include_str!("../schema_v1.sql")).unwrap();
    db.execute_batch(include_str!("../schema_v2.sql")).unwrap();
    db.pragma_update(None, "user_version", 2).unwrap();
    store::insert_agent(&db, &row("test")).unwrap();
    db.execute("CREATE TABLE source_requests(blocker TEXT)", [])
        .unwrap();
    drop(db);
    assert!(store::open(dir.path()).is_err());
    let db = Connection::open(&path).unwrap();
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert!(db.prepare("SELECT * FROM source_policy").is_err());
    db.execute("DROP TABLE source_requests", []).unwrap();
    drop(db);
    let db = store::open(dir.path()).unwrap();
    assert!(!db
        .query_row("SELECT enabled FROM source_policy", [], |r| r
            .get::<_, bool>(0))
        .unwrap());
    assert_eq!(store::list_agents(&db).unwrap()[0].id, "test");
    drop(db);
    assert!(store::open(dir.path()).is_ok());
}

/// schema 3 的本机记录：一个停用的外部 Agent、一条审计、已启用的来源授权和一笔来源预留。
fn v3(dir: &Path) -> Connection {
    let db = Connection::open(dir.join("agent-access.sqlite3")).unwrap();
    for sql in [
        include_str!("../schema_v1.sql"),
        include_str!("../schema_v2.sql"),
        include_str!("../schema_v3.sql"),
    ] {
        db.execute_batch(sql).unwrap();
    }
    db.execute_batch(&format!(
        "INSERT INTO ops_agents
           VALUES (7,'{UID}','Legacy','codex','windows','read-submit','disabled','agent-{UID}','fixture-hash',
                   '2026-12-01T00:00:00Z',4,'local-user','2026-12-02T00:00:00Z','2026-09-01T00:00:00Z',0);
         INSERT INTO ops_audit_log VALUES (3,'{LOG}','2026-12-01T00:00:00Z','{UID}','rules_get','ok',NULL,27);
         INSERT INTO source_policy(device_uid,enabled,daily_limit,monthly_limit,last_remaining,last_receipt_at,revision,updated_at)
           VALUES ('device',1,4,20,900,'2026-12-01T00:00:00Z',5,'2026-12-01T00:00:00Z');
         INSERT INTO source_requests(agent_id,usage_hash,task_hash,query_hash,tool,started_at,local_date,estimated_units)
           VALUES ('{UID}','usage','task','query','asin_detail','2026-12-01T00:00:00Z','2026-12-01',2);
         PRAGMA user_version = 3;"
    ))
    .unwrap();
    db
}

/// 逐列导出，用来核对升级前后的每个值。
fn rows(db: &Connection, table: &str) -> Vec<String> {
    let mut stmt = db
        .prepare(&format!("SELECT * FROM {table} ORDER BY id"))
        .unwrap();
    let columns = stmt.column_count();
    let rows = stmt
        .query_map([], |r| {
            (0..columns)
                .map(|i| Ok(format!("{:?}", r.get_ref(i)?)))
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .unwrap();
    rows.map(|row| row.unwrap().join("|")).collect()
}

const V3_TABLES: [&str; 4] = [
    "ops_agents",
    "ops_audit_log",
    "source_policy",
    "source_requests",
];

fn snapshot(db: &Connection) -> Vec<Vec<String>> {
    V3_TABLES.iter().map(|table| rows(db, table)).collect()
}

fn user_version(db: &Connection) -> i64 {
    db.pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

#[test]
fn v3_upgrade_keeps_agents_audit_and_source_ledger_and_can_be_rolled_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("agent-access.sqlite3");
    let backups = dir.path().join("agent-access-backups");
    let before = snapshot(&v3(dir.path()));
    let db = store::open(dir.path()).unwrap();
    assert_eq!(user_version(&db), 5);
    assert_eq!(snapshot(&db), before);
    // 升级只建表，不替用户设上限，也不登记任何请求。
    let policy: (Option<i64>, i64) = db
        .query_row(
            "SELECT monthly_cap_micros,revision FROM model_policy WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(policy, (None, 1));
    assert!(rows(&db, "model_requests").is_empty());
    for sql in [
        "UPDATE ops_audit_log SET tool='x'",
        "DELETE FROM ops_audit_log",
        "INSERT OR REPLACE INTO ops_audit_log SELECT * FROM ops_audit_log",
    ] {
        assert!(db.execute(sql, []).is_err(), "{sql}");
    }
    // 重建后的自增主键不复用旧编号。
    store::insert_agent(&db, &row("next")).unwrap();
    assert_eq!(rows(&db, "ops_agents").len(), 2);
    assert!(rows(&db, "ops_agents")[1].starts_with("Integer(8)|"));
    drop(db);
    assert_eq!(snapshot(&store::open(dir.path()).unwrap())[0].len(), 2);

    // 换回升级前的快照即可用旧版本打开，再升级一次结果相同。
    let copies = fs::read_dir(&backups)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(copies.len(), 1);
    assert!(copies[0]
        .file_name()
        .to_str()
        .unwrap()
        .starts_with("agent-access-v3-"));
    let copy = Connection::open(copies[0].path()).unwrap();
    assert_eq!(user_version(&copy), 3);
    assert_eq!(snapshot(&copy), before);
    drop(copy);
    fs::copy(copies[0].path(), &path).unwrap();
    let db = store::open(dir.path()).unwrap();
    assert_eq!(user_version(&db), 5);
    assert_eq!(snapshot(&db), before);
}

#[test]
fn failed_v4_upgrade_keeps_the_original_v3_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("agent-access.sqlite3");
    let db = v3(dir.path());
    let before = snapshot(&db);
    // 重建 ops_agents 之后才失败，确认前面的改动一并回滚。
    db.execute("CREATE TABLE model_requests(blocker TEXT)", [])
        .unwrap();
    drop(db);
    let bytes = fs::read(&path).unwrap();
    for _ in 0..2 {
        let error = store::open(dir.path()).unwrap_err();
        assert!(!error.contains("model_") && !error.contains("CREATE TABLE"));
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    assert_eq!(
        fs::read_dir(dir.path().join("agent-access-backups"))
            .unwrap()
            .count(),
        0
    );
    let db = Connection::open(&path).unwrap();
    assert_eq!(user_version(&db), 3);
    assert_eq!(snapshot(&db), before);
    assert!(db.prepare("SELECT 1 FROM model_policy").is_err());
    db.execute("DROP TABLE model_requests", []).unwrap();
    drop(db);
    let db = store::open(dir.path()).unwrap();
    assert_eq!(user_version(&db), 5);
    assert_eq!(snapshot(&db), before);
}

/// schema 4 的本机记录：在 [`v3`] 的基础上登记了内置 Agent、每月上限和两次模型请求。
fn v4(dir: &Path) -> Connection {
    let db = v3(dir);
    db.execute_batch(include_str!("../schema_v4.sql")).unwrap();
    db.execute_batch(
        "INSERT INTO ops_agents(uid,name,client,platform,permission,status,token_ref,token_hash,
             updated_by,updated_at,created_at)
           VALUES ('builtin-uid','内置 Agent','builtin','windows','read-submit','active','builtin','none',
                   'local-user','2026-12-03T00:00:00Z','2026-12-03T00:00:00Z');
         INSERT INTO model_policy VALUES (1,2500000,3,'2026-12-03T00:00:00Z');
         INSERT INTO model_requests(uid,purpose,reference,provider,model,started_at,local_date,
             estimated_micros,charged_micros,input_tokens,output_tokens,input_price,output_price,status)
           VALUES ('request-1','chat','reply','deepseek','sample-chat','2026-12-03T00:00:00Z',
                   '2026-12-03',900,120,10,20,'0.5','2','settled'),
                  ('request-2','test',NULL,'deepseek','sample-chat','2026-12-03T00:00:00Z',
                   '2026-12-03',900,NULL,NULL,NULL,'0.5','2','unknown');
         PRAGMA user_version = 4;",
    )
    .unwrap();
    db
}

fn v4_snapshot(db: &Connection) -> Vec<Vec<String>> {
    let mut tables = snapshot(db);
    tables.extend(["model_policy", "model_requests"].map(|table| rows(db, table)));
    tables
}

#[test]
fn v4_upgrade_adds_the_job_table_and_can_be_rolled_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("agent-access.sqlite3");
    let before = v4_snapshot(&v4(dir.path()));
    let db = store::open(dir.path()).unwrap();
    assert_eq!(user_version(&db), 5);
    assert_eq!(v4_snapshot(&db), before);
    assert!(rows(&db, "agent_jobs").is_empty());
    let add = "INSERT INTO agent_jobs(uid,agent_id,kind,task_id,lease_id,provider,model,status,started_at)
         VALUES ('job','builtin-uid','task','task','lease','deepseek','sample-chat',?1,'2026-12-04T00:00:00Z')";
    assert!(db.execute(add, ["done"]).is_err());
    db.execute(add, ["running"]).unwrap();
    let saved = rows(&db, "agent_jobs");
    drop(db);
    // 再次打开不重建，也不改动已有的运行记录。
    for _ in 0..2 {
        let db = store::open(dir.path()).unwrap();
        assert_eq!(user_version(&db), 5);
        assert_eq!(rows(&db, "agent_jobs"), saved);
        assert_eq!(v4_snapshot(&db), before);
    }

    // 换回升级前的快照即可用旧版本打开，再升级一次结果相同。
    let copies = fs::read_dir(dir.path().join("agent-access-backups"))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(copies.len(), 1);
    let name = copies[0].file_name().into_string().unwrap();
    assert!(name.starts_with("agent-access-v4-"), "{name}");
    let copy = Connection::open(copies[0].path()).unwrap();
    assert_eq!(user_version(&copy), 4);
    assert_eq!(v4_snapshot(&copy), before);
    assert!(copy.prepare("SELECT 1 FROM agent_jobs").is_err());
    drop(copy);
    fs::copy(copies[0].path(), &path).unwrap();
    let db = store::open(dir.path()).unwrap();
    assert_eq!(user_version(&db), 5);
    assert_eq!(v4_snapshot(&db), before);
    assert!(rows(&db, "agent_jobs").is_empty());
}

#[test]
fn failed_v5_upgrade_keeps_the_original_v4_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("agent-access.sqlite3");
    let db = v4(dir.path());
    let before = v4_snapshot(&db);
    // 表已建好、建索引时才失败，确认新表一并回滚。
    db.execute("CREATE TABLE agent_jobs_task(blocker TEXT)", [])
        .unwrap();
    drop(db);
    let bytes = fs::read(&path).unwrap();
    for _ in 0..2 {
        let error = store::open(dir.path()).unwrap_err();
        assert!(!error.contains("agent_jobs") && !error.contains("CREATE"));
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    let backups = dir.path().join("agent-access-backups");
    assert_eq!(fs::read_dir(&backups).unwrap().count(), 0);
    let db = Connection::open(&path).unwrap();
    assert_eq!(user_version(&db), 4);
    assert_eq!(v4_snapshot(&db), before);
    assert!(db.prepare("SELECT 1 FROM agent_jobs").is_err());
    db.execute("DROP TABLE agent_jobs_task", []).unwrap();
    drop(db);
    let db = store::open(dir.path()).unwrap();
    assert_eq!(user_version(&db), 5);
    assert_eq!(v4_snapshot(&db), before);
}

/// 从 v0.2.0 直接升级会一次经过 4 和 5。最后一步失败时，4 的改动也要回滚。
#[test]
fn a_v3_file_is_untouched_when_the_v5_step_fails() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("agent-access.sqlite3");
    let db = v3(dir.path());
    let before = snapshot(&db);
    db.execute("CREATE TABLE agent_jobs_task(blocker TEXT)", [])
        .unwrap();
    drop(db);
    let bytes = fs::read(&path).unwrap();
    assert!(store::open(dir.path()).is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let db = Connection::open(&path).unwrap();
    assert_eq!(user_version(&db), 3);
    assert_eq!(snapshot(&db), before);
    for table in ["model_policy", "agent_jobs"] {
        assert!(db.prepare(&format!("SELECT 1 FROM {table}")).is_err());
    }
}

#[test]
fn a_new_install_and_every_upgrade_end_with_the_same_structure() {
    let schema = |prepare: fn(&Path)| {
        let dir = tempfile::tempdir().unwrap();
        prepare(dir.path());
        let db = store::open(dir.path()).unwrap();
        assert_eq!(user_version(&db), 5);
        let mut stmt = db
            .prepare("SELECT type,name,sql FROM sqlite_schema ORDER BY type,name")
            .unwrap();
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        });
        rows.unwrap().collect::<Result<Vec<_>, _>>().unwrap()
    };
    let new = schema(|_| {});
    assert!(new.iter().any(|(_, name, _)| name == "agent_jobs"));
    assert_eq!(schema(|dir| drop(v3(dir))), new);
    assert_eq!(schema(|dir| drop(v4(dir))), new);
}

/// 运行记录按本项目的建表规则：自增主键、唯一业务编号、无物理外键，关联字段和任务编号有索引。
#[test]
fn the_job_table_follows_the_key_and_relation_rules() {
    let dir = tempfile::tempdir().unwrap();
    let db = store::open(dir.path()).unwrap();
    let valid: bool = db
        .query_row(
            r#"SELECT instr(sql,'AUTOINCREMENT')>0
                AND EXISTS (SELECT 1 FROM pragma_table_info('agent_jobs') WHERE name='id' AND pk=1)
                AND EXISTS (SELECT 1 FROM pragma_index_list('agent_jobs') i WHERE i."unique"
                    AND (SELECT group_concat(name) FROM pragma_index_info(i.name))='uid')
                AND NOT EXISTS (SELECT 1 FROM pragma_foreign_key_list('agent_jobs'))
               FROM sqlite_schema WHERE type='table' AND name='agent_jobs'"#,
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(valid);
    for column in ["agent_id", "task_id"] {
        let indexed = db
            .prepare(
                "SELECT 1 FROM pragma_index_list('agent_jobs') i JOIN pragma_index_info(i.name) c
                 WHERE NOT i.partial AND c.seqno=0 AND c.name=?1",
            )
            .unwrap()
            .exists([column])
            .unwrap();
        assert!(indexed, "{column}");
    }
    let relation = ("agent_jobs", "agent_id", "ops_agents", "uid");
    assert!(crate::storage::AGENT_RELATIONS.contains(&(5, relation)));
}

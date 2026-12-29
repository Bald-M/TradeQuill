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
        3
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

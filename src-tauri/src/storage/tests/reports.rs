//! schema 25：选品报告、评审、排雷清单与定款（#68）。
use super::{
    conversations::chat_workspace,
    schema_23::{flows, released_workspace, upgrade},
    *,
};
use crate::ai::chat;

fn insert_report(db: &Connection, uid: &str, candidate: &str) {
    db.execute(
        "INSERT INTO ops_reports(uid,candidate_id,report_no,round,template_version,origin,ship_on,
                                 content,content_hash,updated_by,updated_at)
         VALUES(?1,?2,1,1,1,'manual','2026-12-20','{}',?3,'human:local','2026-12-31T00:00:00.000Z')",
        [uid, candidate, &"0".repeat(64)],
    )
    .unwrap();
}

fn number(db: &Connection, sql: &str) -> i64 {
    db.query_row(sql, [], |row| row.get(0)).unwrap()
}

const CANDIDATE: &str = "SELECT uid FROM ops_candidates LIMIT 1";
const REPORT_TABLES: &str =
    "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name IN
     ('ops_reports','ops_report_reviews','ops_report_decisions','ops_vetting_items','ops_finalizations')";

#[test]
fn report_tables_are_added_atomically_and_survive_restarts() {
    let _serial = gate_serial();
    let root = released_workspace();
    let path = root.0.join(DATABASE);
    let db = Connection::open(&path).unwrap();
    // 最后一张表冲突，前面建好的四张表也要一起回滚。
    db.execute_batch("CREATE TABLE ops_finalizations(blocker TEXT);")
        .unwrap();
    let before = fs::read(&path).unwrap();
    let message = initialize(root.0.clone()).err().expect("late conflict");
    assert!(message.contains("重试") && !message.contains("ops_finalizations"));
    assert!(fs::read(&path).unwrap() == before);
    assert_eq!(number(&db, REPORT_TABLES), 1);

    db.execute_batch("DROP TABLE ops_finalizations;").unwrap();
    let kept = number(&db, "SELECT count(*) FROM ops_metrics");
    let candidate: String = db.query_row(CANDIDATE, [], |row| row.get(0)).unwrap();
    for start in 0..2 {
        assert_eq!(
            initialize(root.0.clone()).unwrap().schema_version,
            SCHEMA_VERSION
        );
        if start == 0 {
            insert_report(&db, "report", &candidate);
        }
        assert_eq!(number(&db, REPORT_TABLES), 5);
        assert_eq!(number(&db, "SELECT count(*) FROM ops_reports"), 1);
        assert_eq!(number(&db, "SELECT count(*) FROM ops_metrics"), kept);
    }

    // 旧版本的升级前备份仍能恢复，并补上新表。
    let directory = root.0.join(backup::SAFETY_BACKUPS);
    let archives = folder_listing(&directory);
    assert_eq!(archives.len(), 1);
    let target = TempData::new();
    initialize(target.0.clone()).unwrap();
    let runtime = restore::RestoreRuntime::default();
    let prepared = runtime
        .prepare_restore(&target.0, &directory.join(&archives[0]))
        .unwrap();
    assert_eq!(prepared.backup.schema_version, 21);
    runtime.confirm_restore(&target.0, &prepared.token).unwrap();
    let restored = Connection::open(target.0.join(DATABASE)).unwrap();
    assert_eq!(number(&restored, REPORT_TABLES), 5);
    assert_eq!(number(&restored, "SELECT count(*) FROM ops_metrics"), kept);
    assert_eq!(number(&restored, "PRAGMA user_version"), SCHEMA_VERSION);
}

#[test]
fn flows_products_and_chats_are_kept_when_report_tables_are_added() {
    let _serial = gate_serial();
    let (root, store) = chat_workspace();
    let before = flows(&root);
    assert_eq!(before["pendingEvents"], 1);
    let target = upgrade(root, 24, "ops_finalizations");
    assert_eq!(flows(&target), before);
    let mut db = open(target.0.clone()).unwrap();
    // 升级前没处理完的事件接着处理，编码映射仍按日期查得到。
    let recovery = amazon_ops::workflow::recover(&mut db).unwrap();
    assert_eq!((recovery.processed, recovery.remaining), (1, 0));
    for (day, asin) in [("2026-03-31", None), ("2026-04-01", Some("B0TEST0001"))] {
        let day = day.parse().unwrap();
        let found = amazon_ops::products::resolve_store_sku(&db, &store, "SAMPLE-1", day).unwrap();
        let found = serde_json::to_value(found.unwrap()).unwrap();
        assert_eq!(found["code"]["asin"].as_str(), asin);
    }
    // 对话仍附带原来的候选，附到任务的副本也读得到。
    let session = chat::list_sessions(&db).unwrap();
    let session = session.iter().find(|s| s.task_id.is_some()).unwrap();
    assert_eq!(session.candidate_asin.as_deref(), Some("B0TEST0001"));
    let reply = chat::messages(&db, session.id).unwrap().remove(1);
    assert_eq!((reply.citations.len(), reply.tools.len()), (1, 2));
    let task = session.task_id.clone().unwrap();
    let attached = amazon_ops::conversations::list(&mut db, &task, 1).unwrap();
    assert_eq!(attached.total, 1);

    let candidate: String = db.query_row(CANDIDATE, [], |row| row.get(0)).unwrap();
    insert_report(&db, "report", &candidate);
    drop(db);
    let db = open(target.0.clone()).unwrap();
    assert_eq!(number(&db, "SELECT count(*) FROM ops_reports"), 1);
}

#[test]
fn report_links_are_registered_and_checked_only_from_their_own_version() {
    let root = TempData::new();
    let db = open(root.0.clone()).unwrap();
    let mut columns = db
        .prepare(
            "SELECT t.name, c.name FROM sqlite_schema t, pragma_table_info(t.name) c
             WHERE t.type='table' AND c.name GLOB '*_id' AND t.name IN
             ('ops_reports','ops_report_reviews','ops_report_decisions','ops_vetting_items',
              'ops_finalizations')",
        )
        .unwrap();
    let columns: Vec<(String, String)> = columns
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(columns.len(), 10);
    for (table, column) in &columns {
        assert!(
            relations::for_version(SCHEMA_VERSION)
                .any(|(child, name, _, _)| child == table && name == column),
            "{table}.{column}"
        );
    }

    relations::check(&db, SCHEMA_VERSION).unwrap();
    insert_report(&db, "orphan", "missing");
    let message = relations::check(&db, SCHEMA_VERSION)
        .unwrap_err()
        .to_string();
    assert!(!message.contains("ops_reports"), "{message}");
    for version in [21, 23, 24] {
        relations::check(&db, version).unwrap();
    }
}

#[test]
fn saved_reports_cannot_be_changed_or_replaced() {
    let root = TempData::new();
    let db = open(root.0.clone()).unwrap();
    insert_report(&db, "report", "candidate");
    for sql in [
        "UPDATE ops_reports SET content='[]'",
        "UPDATE ops_reports SET deleted=1",
        "DELETE FROM ops_reports",
        "INSERT OR REPLACE INTO ops_reports SELECT * FROM ops_reports",
        "INSERT OR REPLACE INTO ops_reports(uid,candidate_id,report_no,round,template_version,
            origin,ship_on,content,content_hash,updated_by,updated_at)
         SELECT 'other',candidate_id,report_no,round,template_version,origin,ship_on,'[]',
                content_hash,updated_by,updated_at FROM ops_reports",
    ] {
        assert!(db.execute(sql, []).is_err(), "{sql}");
    }
    assert_eq!(
        db.query_row("SELECT uid || content FROM ops_reports", [], |row| row
            .get::<_, String>(
            0
        ))
        .unwrap(),
        "report{}"
    );
}

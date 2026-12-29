use super::*;

#[test]
fn business_tables_have_autoincrement_ids_and_only_indexed_logical_links() {
    let root = TempData::new();
    let db = open(root.0.clone()).unwrap();
    let enabled: bool = db
        .pragma_query_value(None, "foreign_keys", |r| r.get(0))
        .unwrap();
    assert!(!enabled);
    let mut tables = db
        .prepare(
            "SELECT t.name, instr(t.sql,'AUTOINCREMENT') > 0,
                    EXISTS(SELECT 1 FROM pragma_table_info(t.name)
                           WHERE pk=1 AND name='id' AND type='INTEGER'),
                    EXISTS(SELECT 1 FROM pragma_foreign_key_list(t.name))
             FROM sqlite_schema t WHERE t.type='table'
               AND t.name NOT GLOB 'sqlite_*' AND t.name NOT GLOB 'ops_*'",
        )
        .unwrap();
    let mut rows = tables.query([]).unwrap();
    let mut checked = 0;
    while let Some(row) = rows.next().unwrap() {
        let table: String = row.get(0).unwrap();
        assert!(
            row.get::<_, bool>(1).unwrap(),
            "{table} has no autoincrement"
        );
        assert!(
            row.get::<_, bool>(2).unwrap(),
            "{table} has no integer id key"
        );
        assert!(!row.get::<_, bool>(3).unwrap(), "{table} has a foreign key");
        checked += 1;
    }
    assert_eq!(checked, 32);
    for (table, column, _, _) in relations::for_version(SCHEMA_VERSION) {
        if !table.starts_with("ops_") {
            let indexed = db
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM pragma_index_list(?1) i
                     JOIN pragma_index_info(i.name) c
                     WHERE i.partial=0 AND c.seqno=0 AND c.name=?2)",
                    [table, column],
                    |row| row.get::<_, bool>(0),
                )
                .unwrap();
            assert!(indexed, "{table}.{column}");
        }
    }
}

/// Build the old tables with their real keys, without opening a current workspace first.
pub(super) fn legacy_workspace(version: i64) -> TempData {
    assert!(matches!(version, 2 | 5 | 15..=19));
    let root = TempData::new();
    fs::create_dir_all(&root.0).unwrap();
    let mut db = Connection::open(root.0.join(DATABASE)).unwrap();
    let tx = db.transaction().unwrap();
    tx.execute_batch(include_str!("../fixtures/schema_v2.sql"))
        .unwrap();
    if version >= 5 {
        tx.execute_batch(include_str!("../fixtures/catalog_schema3.sql"))
            .unwrap();
        tx.execute_batch(include_str!("../commerce/schema.sql"))
            .unwrap();
        crate::catalog::content::migrate(&tx).unwrap();
    }
    if version >= 15 {
        crate::catalog::answers::migrate(&tx).unwrap();
        crate::catalog::competitors::migrate(&tx).unwrap();
        crate::leads::migrate(&tx).unwrap();
        crate::leads::evaluation::migrate(&tx).unwrap();
        crate::leads::evaluation::migrate_briefs(&tx).unwrap();
        crate::catalog::competitors::search::migrate(&tx).unwrap();
        amazon_ops::migrate(&tx).unwrap();
        crate::catalog::competitors::pages::migrate(&tx).unwrap();
        crate::leads::migrate_without_search_results(&tx).unwrap();
        crate::catalog::competitors::search::migrate_without_results(&tx).unwrap();
        crate::ai::chat::migrate(&tx).unwrap();
        tx.execute_batch(include_str!("../fixtures/business_v15.sql"))
            .unwrap();
    }
    if version >= 16 {
        amazon_ops::migrate_board(&tx).unwrap();
    }
    if version >= 17 {
        amazon_ops::migrate_rates(&tx).unwrap();
    }
    if version >= 18 {
        amazon_ops::migrate_shortlist(&tx).unwrap();
    }
    if version == 19 {
        tx.execute_batch(include_str!("../schema_19.sql")).unwrap();
    }
    tx.pragma_update(None, "user_version", version).unwrap();
    tx.commit().unwrap();
    root
}

#[test]
fn failed_business_rebuild_preserves_original_file_and_retries() {
    let root = legacy_workspace(18);
    let path = root.0.join(DATABASE);
    let db = Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE chat_messages_v19(blocker TEXT);")
        .unwrap();
    let before = fs::read(&path).unwrap();
    let message = initialize(root.0.clone()).err().expect("rebuild conflict");
    assert!(!message.contains("chat_messages_v19") && !message.contains("CREATE TABLE"));
    assert!(message.contains("升级") && message.contains("重试"));
    assert_eq!(fs::read(&path).unwrap(), before);
    db.execute_batch("DROP TABLE chat_messages_v19;").unwrap();
    assert_eq!(
        initialize(root.0.clone()).unwrap().schema_version,
        SCHEMA_VERSION
    );
    assert_eq!(
        db.query_row("SELECT id FROM chat_messages", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        112
    );
}

#[test]
fn upgrading_keeps_issued_ids_even_when_the_highest_record_was_deleted() {
    let root = legacy_workspace(18);
    let db = Connection::open(root.0.join(DATABASE)).unwrap();
    db.execute_batch(
        "INSERT INTO inquiries SELECT 400,customer_id,received_on,content,source,country,
                products_json,stage,created_at,updated_at FROM inquiries WHERE id=21;
         DELETE FROM inquiries WHERE id=400;
         DELETE FROM chat_messages;",
    )
    .unwrap();
    initialize(root.0.clone()).unwrap();
    db.execute_batch(
        "INSERT INTO inquiries(customer_id,received_on,content,source,country,products_json,stage)
            VALUES(11,'2026-10-07','Next','','US','[]','new');",
    )
    .unwrap();
    assert_eq!(db.last_insert_rowid(), 401);
    db.execute_batch(
        "INSERT INTO chat_messages(session_id,role,content,status,created_at)
         VALUES(111,'user','Next','complete','2026-10-07T00:00:00Z');",
    )
    .unwrap();
    assert_eq!(db.last_insert_rowid(), 113);
    db.execute_batch(
        "DELETE FROM knowledge_content_pages; DELETE FROM knowledge_versions;
         DELETE FROM knowledge_contents;
         INSERT INTO knowledge_contents(fingerprint) VALUES('new');",
    )
    .unwrap();
    assert_eq!(db.last_insert_rowid(), 94);
}

/// Compare every stored value using the old column names. New surrogate keys and
/// SQLite's extra sequence rows do not exist in the source database.
pub(in crate::storage) fn assert_preserved(before: &Path, after: &Path) {
    let db = Connection::open(after).unwrap();
    db.execute("ATTACH DATABASE ?1 AS old", [before.to_str().unwrap()])
        .unwrap();
    // Schema 20 migrates ops separately. Its original UUID fields are checked in schema_20.
    let tables = db
        .prepare(
            "SELECT name FROM old.sqlite_schema WHERE type='table'
             AND name NOT GLOB 'sqlite_*' AND name NOT GLOB 'ops_*'",
        )
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    for table in tables {
        let fields = db
            .prepare(&format!("SELECT * FROM old.{table}"))
            .unwrap()
            .column_names()
            .join(",");
        let rows = |schema: &str| {
            let mut query = db
                .prepare(&format!(
                    "SELECT {fields} FROM {schema}.{table} ORDER BY {fields}"
                ))
                .unwrap();
            let width = query.column_count();
            query
                .query_map([], |row| {
                    (0..width)
                        .map(|i| row.get::<_, rusqlite::types::Value>(i))
                        .collect::<rusqlite::Result<Vec<_>>>()
                })
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap()
        };
        assert_eq!(rows("old"), rows("main"), "{table}");
    }
    for sql in [
        "SELECT name,seq FROM old.sqlite_sequence WHERE name NOT GLOB 'ops_*'
         EXCEPT SELECT name,seq FROM main.sqlite_sequence",
        "SELECT name,sql FROM old.sqlite_schema WHERE type='index' AND sql IS NOT NULL
         AND tbl_name NOT GLOB 'ops_*' EXCEPT SELECT name,sql FROM main.sqlite_schema",
    ] {
        let missing = db
            .query_row(sql, [], |r| r.get::<_, String>(0))
            .optional()
            .unwrap();
        assert_eq!(missing, None, "{sql}");
    }
}

#[test]
fn business_rebuild_leaves_the_legacy_ops_schema_untouched() {
    let root = legacy_workspace(18);
    let path = root.0.join(DATABASE);
    let original = root.0.join("original.sqlite3");
    fs::copy(&path, &original).unwrap();
    let mut db = configured_connection(&path).unwrap();
    db.execute("ATTACH DATABASE ?1 AS old", [original.to_str().unwrap()])
        .unwrap();
    let tx = db.transaction().unwrap();
    tx.execute_batch(include_str!("../schema_19.sql")).unwrap();
    let changed = tx
        .prepare(
            "SELECT type,name,sql FROM old.sqlite_schema WHERE tbl_name GLOB 'ops_*'
         EXCEPT SELECT type,name,sql FROM main.sqlite_schema",
        )
        .unwrap()
        .exists([])
        .unwrap();
    assert!(!changed, "changed an ops table or index");
}

#[test]
fn upgrades_preserve_business_rows_indexes_and_original_backup_versions() {
    for version in [2, 5, 15, 16, 17, 18] {
        let root = legacy_workspace(version);
        let path = root.0.join(DATABASE);
        let before = root.0.join("original.sqlite3");
        fs::copy(&path, &before).unwrap();
        for _ in 0..2 {
            let status = initialize(root.0.clone()).unwrap();
            assert_eq!(status.schema_version, SCHEMA_VERSION);
            assert_preserved(&before, &path);
        }
        let directory = root.0.join(backup::SAFETY_BACKUPS);
        let files = folder_listing(&directory);
        assert_eq!(files.len(), 1);
        let manifest = backup::verify_backup(&root.0, &directory.join(&files[0])).unwrap();
        assert_eq!(manifest.schema_version, version);
    }
}

#[test]
fn former_business_keys_stay_unique_and_required() {
    let root = legacy_workspace(18);
    let db = open(root.0.clone()).unwrap();
    for (table, columns) in [
        ("app_metadata", "key"),
        ("commerce_settings", "key"),
        ("reminder_deliveries", "local_date"),
        ("knowledge_versions", "document_id,version"),
        ("knowledge_content_pages", "content_id,page"),
        ("knowledge_import_previews", "token"),
        ("quote_versions", "quote_id"),
        ("order_quote_sources", "quote_id"),
        ("lead_evaluations", "candidate_id"),
        ("lead_reviews", "candidate_id"),
        ("lead_customer_links", "candidate_id"),
        ("lead_briefs", "candidate_id"),
    ] {
        let unique = db.query_row(
            r#"SELECT EXISTS(SELECT 1 FROM pragma_index_list(?1) i
               WHERE i."unique" AND NOT i.partial AND
                 (SELECT group_concat(name,',' ORDER BY seqno) FROM pragma_index_info(i.name))=?2)"#,
            [table, columns],
            |r| r.get::<_, bool>(0),
        ).unwrap();
        assert!(unique, "{table}.{columns}");
        for column in columns.split(',') {
            let required = db
                .query_row(
                    r#"SELECT "notnull" FROM pragma_table_info(?1) WHERE name=?2"#,
                    [table, column],
                    |r| r.get::<_, bool>(0),
                )
                .unwrap();
            assert!(required, "{table}.{column}");
        }
    }
}

#[test]
fn inconsistent_quote_snapshots_cannot_create_order_links() {
    use crate::storage::commerce::create_order;

    for key in ["customerId", "seriesId", "quoteId"] {
        let root = legacy_workspace(15);
        let db = Connection::open(root.0.join(DATABASE)).unwrap();
        db.execute_batch(
            "DELETE FROM order_history; DELETE FROM order_quote_sources; DELETE FROM orders;",
        )
        .unwrap();
        db.execute(
            "UPDATE quote_versions SET data=json_set(data, ?1, 999999) WHERE quote_id=82",
            [format!("$.{key}")],
        )
        .unwrap();
        assert!(
            create_order(root.0.clone(), 82, "2026-09-09".into()).is_err(),
            "{key}"
        );
        for table in ["orders", "order_quote_sources", "order_history"] {
            assert!(
                !db.prepare(&format!("SELECT 1 FROM {table}"))
                    .unwrap()
                    .exists([])
                    .unwrap(),
                "{table}"
            );
        }
        relations::check(&db, SCHEMA_VERSION).unwrap();
    }
}

#[test]
fn a_draft_cannot_adopt_another_customers_revision_in_the_same_series() {
    use crate::storage::commerce::{update_order, OrderUpdate};

    let root = legacy_workspace(15);
    let db = Connection::open(root.0.join(DATABASE)).unwrap();
    db.execute_batch(
        "INSERT INTO customers(id,name) VALUES(12,'Other buyer');
         INSERT INTO quote_records(id,customer_id,quoted_on,content,amount_minor,currency)
         VALUES(85,12,'2026-09-09','QT-000081-R2',1575,'USD');
         INSERT INTO quote_versions(quote_id,series_id,revision,request_key,data)
         SELECT 85,81,2,'other',json_set(data,'$.quoteId',85,'$.customerId',12,'$.revision',2)
         FROM quote_versions WHERE quote_id=82;",
    )
    .unwrap();
    let update = OrderUpdate {
        id: 83,
        expected_version: 1,
        ordered_on: "2026-09-09".into(),
        delivery_on: None,
        notes: String::new(),
        source_quote_id: 85,
        reason: "New revision".into(),
    };
    assert!(update_order(root.0.clone(), update).is_err());
    assert!(!db
        .prepare("SELECT 1 FROM order_quote_sources WHERE quote_id=85")
        .unwrap()
        .exists([])
        .unwrap());
    assert!(db
        .prepare("SELECT 1 FROM orders WHERE id=83 AND source_quote_id=82 AND version=1")
        .unwrap()
        .exists([])
        .unwrap());
}

#[test]
fn inconsistent_order_snapshots_cannot_replace_the_source_or_append_history() {
    use crate::storage::commerce::{transition_order, OrderTransition};

    let root = legacy_workspace(18);
    let db = Connection::open(root.0.join(DATABASE)).unwrap();
    db.execute(
        "UPDATE orders SET data=json_set(data, '$.sourceQuoteId', 999999) WHERE id=83",
        [],
    )
    .unwrap();
    let input = OrderTransition {
        id: 83,
        expected_version: 1,
        status: "confirmed".into(),
        reason: "Confirm".into(),
    };
    assert!(transition_order(root.0.clone(), input).is_err());
    assert!(db
        .prepare(
            "SELECT 1 FROM orders WHERE id=83 AND version=1 AND status='draft'
         AND source_quote_id=82 AND json_extract(data, '$.sourceQuoteId')=999999
         AND (SELECT count(*) FROM order_history)=1",
        )
        .unwrap()
        .exists([])
        .unwrap());
    relations::check(&db, SCHEMA_VERSION).unwrap();
}

#[test]
fn migrated_quotes_orders_and_lead_reviews_still_use_their_business_keys() {
    use crate::leads::evaluation::{list_reviews, save_review, Priority, ReviewInput};
    use crate::storage::commerce::{
        commerce_snapshot, create_order, get_quote_document, QuoteDocument,
    };
    let root = legacy_workspace(15);
    let db = Connection::open(root.0.join(DATABASE)).unwrap();
    let saved: String = db
        .query_row(
            "SELECT data FROM quote_versions WHERE quote_id=82",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let original: QuoteDocument = serde_json::from_str(&saved).unwrap();
    let quote = get_quote_document(root.0.clone(), 82).unwrap();
    assert_eq!(quote.number, "QT-000081-R1");
    assert_eq!(quote.series_id, 81);
    assert_eq!(quote.total, "15.75");
    assert_eq!(
        crate::quote_pdf::render(&quote).unwrap(),
        crate::quote_pdf::render(&original).unwrap()
    );
    assert_eq!(
        create_order(root.0.clone(), 82, "2026-09-09".into()).unwrap(),
        83
    );
    let snapshot = commerce_snapshot(root.0.clone()).unwrap();
    assert_eq!(snapshot.orders[0].data.quote.number, quote.number);

    let lead = list_reviews(root.0.clone()).unwrap().remove(0);
    assert_eq!(lead.candidate_id, 101);
    assert_eq!(lead.evaluation.unwrap().profile.product, "Widget");
    assert_eq!(lead.review.unwrap().note, "Review");
    assert_eq!(lead.link.unwrap().customer_id, 11);
    assert_eq!(lead.brief.unwrap().body, "Brief");
    let changed = save_review(
        root.0.clone(),
        101,
        ReviewInput {
            priority: Priority::Normal,
            reason: String::new(),
            note: "Updated".into(),
        },
    )
    .unwrap();
    assert_eq!(changed.review.unwrap().note, "Updated");
    assert_eq!(
        db.query_row("SELECT count(*) FROM lead_reviews", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
}

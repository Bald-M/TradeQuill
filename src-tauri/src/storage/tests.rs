use super::*;
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct TempData(PathBuf);

impl TempData {
    fn new() -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after epoch")
            .as_nanos();
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        Self(std::env::temp_dir().join(format!(
            "tradequill-{}-{unique}-{sequence}",
            std::process::id()
        )))
    }
}

impl Drop for TempData {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn customer(name: &str) -> CustomerInput {
    CustomerInput {
        id: None,
        name: name.into(),
        company: "Example Ltd".into(),
        email: "buyer@example.com".into(),
        phone: "+1 555 0100".into(),
        country: "美国".into(),
        source: "展会".into(),
        notes: String::new(),
    }
}

fn first_customer_id(root: &TempData) -> i64 {
    business_snapshot(root.0.clone())
        .expect("snapshot")
        .customers[0]
        .id
}

fn legacy_schema2(root: &TempData) -> Connection {
    fs::create_dir_all(&root.0).expect("legacy data directory");
    let connection =
        configured_connection(&root.0.join("tradequill.sqlite3")).expect("legacy database");
    connection
        .execute_batch(include_str!("fixtures/schema2.sql"))
        .expect("schema 2 fixture");
    connection
        .execute(
            "INSERT INTO customers (name, company) VALUES ('Legacy contact', 'Legacy company')",
            [],
        )
        .expect("legacy customer");
    connection
        .execute("INSERT INTO inquiries (customer_id, received_on, content, source, country, products_json, stage) VALUES (1, '2026-09-27', 'Existing inquiry', 'Manual', 'US', '[\"Free text product\"]', 'new')", [])
        .expect("legacy inquiry");
    connection
}

#[test]
fn logical_relations_cover_all_physical_keys_and_shortlist_links() {
    // Schema 18 is the last version with physical keys on the business tables.
    let root = schema_19::legacy_workspace(18);
    let db = Connection::open(root.0.join(DATABASE)).unwrap();
    let mut query = db
        .prepare(
            r#"SELECT t.name || '.' || f."from" || ' -> ' || f."table" || '.' || f."to"
           FROM sqlite_schema t JOIN pragma_foreign_key_list(t.name) f
           WHERE t.type = 'table' ORDER BY 1"#,
        )
        .unwrap();
    let physical = query
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    let mut logical: Vec<_> = relations::for_version(18)
        .map(|(child, column, parent, key)| format!("{child}.{column} -> {parent}.{key}"))
        .collect();
    logical.sort_unstable();
    // schema 18 的关联只在业务写事务与备份校验中维护。既有物理外键仍须逐一覆盖。
    let mut expected = physical;
    expected.extend([
        "ops_rate_entries.source_uid -> ops_rate_sources.uid".to_owned(),
        "ops_candidate_checks.candidate_id -> ops_candidates.id".to_owned(),
        "ops_candidate_risks.candidate_id -> ops_candidates.id".to_owned(),
        "ops_candidate_risks.evidence_id -> ops_evidence.id".to_owned(),
        "ops_candidate_risks.suggestion_id -> ops_suggestions.id".to_owned(),
        "ops_rule_overrides.candidate_id -> ops_candidates.id".to_owned(),
    ]);
    expected.sort_unstable();
    assert_eq!(logical, expected);
}

#[test]
fn shortlist_orphans_block_backup_only_from_schema_eighteen() {
    let root = TempData::new();
    let db = open(root.0.clone()).unwrap();
    db.execute_batch(
        "INSERT INTO ops_tasks(uid,module,title,input,status,updated_by,updated_at)
             VALUES('t','selection','x','{}','screening','human:local','now');
         INSERT INTO ops_candidates(uid,task_id,marketplace,asin,title,updated_by,updated_at)
             VALUES('c','t','US','B0TEST0001','test','agent:a','now');
         INSERT INTO ops_evidence(uid,task_id,source,tool,arguments,response,response_hash,
                                  fetched_at,device,requested_by,quota_used,updated_by,updated_at)
             VALUES('e','t','test','test','{}','{}','h','now','test','agent:a',0,'agent:a','now');
         INSERT INTO ops_candidate_risks(uid,candidate_id,code,evidence_id,updated_by,updated_at)
             VALUES('r','c','baby','e','agent:a','now');",
    )
    .unwrap();
    relations::check(&db, SCHEMA_VERSION).unwrap();
    db.execute("UPDATE ops_candidate_risks SET suggestion_id='missing'", [])
        .unwrap();
    let error = relations::check(&db, SCHEMA_VERSION).unwrap_err();
    assert_eq!(error.to_string(), "数据库存在无效的关联记录。");
    let legacy = schema_19::legacy_workspace(17);
    let old = Connection::open(legacy.0.join(DATABASE)).unwrap();
    relations::check(&old, 17).unwrap();
}

#[test]
fn upgrades_schema2_without_changing_existing_business_data() {
    let root = TempData::new();
    drop(legacy_schema2(&root));
    initialize(root.0.clone()).expect("upgrade schema 2");
    let directory = root.0.join(backup::SAFETY_BACKUPS);
    let archive = directory.join(&folder_listing(&directory)[0]);
    let manifest = backup::verify_backup(&root.0, &archive).unwrap();
    assert_eq!(manifest.schema_version, 2);
    assert_eq!(manifest.counts.customers, 1);
    let snapshot = business_snapshot(root.0.clone()).expect("old business remains readable");
    assert_eq!(snapshot.customers[0].name, "Legacy contact");
    assert_eq!(snapshot.inquiries[0].products, vec!["Free text product"]);
    assert_eq!(snapshot.inquiries[0].content, "Existing inquiry");
    initialize(root.0.clone()).expect("second startup");
    assert_eq!(
        business_snapshot(root.0.clone()).unwrap().customers.len(),
        1
    );
}

fn schema_fifteen_workspace() -> TempData {
    let root = local_target();
    assert!(!root.0.join(backup::SAFETY_BACKUPS).exists());
    let db = configured_connection(&root.0.join(DATABASE)).unwrap();
    undo_schema_16(&db);
    db.pragma_update(None, "user_version", 15).unwrap();
    fs::write(root.0.join(ATTACHMENTS).join("sample.txt"), "fixture").unwrap();
    root
}

#[test]
fn concurrent_startup_backs_up_schema_fifteen_once_before_upgrading() {
    let root = schema_fifteen_workspace();
    let directory = root.0.join(backup::SAFETY_BACKUPS);
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                barrier.wait();
                assert_eq!(
                    initialize(root.0.clone()).unwrap().schema_version,
                    SCHEMA_VERSION
                );
            });
        }
    });
    let files = folder_listing(&directory);
    assert_eq!(files.len(), 1);
    let archive = directory.join(&files[0]);
    let manifest = backup::verify_backup(&root.0, &archive).unwrap();
    assert_eq!(manifest.schema_version, 15);
    assert_eq!(manifest.counts.customers, 1);
    let staged = StagingDir(root.0.join(restore::RESTORE_STAGING).join(unique_id()));
    backup::verify_and_extract(&root.0, &archive, &staged.0).unwrap();
    assert!(!staged.0.join(backup::SAFETY_BACKUPS).exists());
    assert_eq!(
        fs::read(staged.0.join(ATTACHMENTS).join("sample.txt")).unwrap(),
        b"fixture"
    );
    assert_eq!(customer_names(&root), ["Local contact"]);
    initialize(root.0.clone()).unwrap();
    assert_eq!(folder_listing(&directory), files);
}

#[test]
fn failed_upgrade_backup_preserves_original_bytes_and_allows_retry() {
    let root = schema_fifteen_workspace();
    let directory = root.0.join(backup::SAFETY_BACKUPS);
    fs::write(&directory, b"blocked").unwrap();
    let before = fs::read(root.0.join(DATABASE)).unwrap();
    let error = initialize(root.0.clone()).err().expect("backup must fail");
    assert!(
        error.contains("升级前") && error.contains("备份") && error.contains("重试"),
        "{error}"
    );
    assert_eq!(fs::read(root.0.join(DATABASE)).unwrap(), before);
    assert!(!root.0.join(backup::BACKUP_STAGING).exists());
    assert_eq!(fs::read(&directory).unwrap(), b"blocked");
    fs::remove_file(&directory).unwrap();
    assert_eq!(
        initialize(root.0.clone()).unwrap().schema_version,
        SCHEMA_VERSION
    );
    assert_eq!(folder_listing(&directory).len(), 1);
}

fn schema_fifteen_with_safety_backups() -> TempData {
    let root = schema_fifteen_workspace();
    let _exclusive = exclusive_access().unwrap();
    for _ in 0..3 {
        backup::write_safety_backup(&root.0).unwrap();
    }
    root
}

#[test]
fn failed_upgrade_retries_do_not_displace_restorable_safety_backups() {
    let _serial = gate_serial();
    let root = schema_fifteen_with_safety_backups();
    let directory = root.0.join(backup::SAFETY_BACKUPS);
    let archives = folder_listing(&directory);
    let db = configured_connection(&root.0.join(DATABASE)).unwrap();
    // A second connection can keep a WAL around even after a clean rollback.
    let mode: String = db
        .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    db.execute_batch("ALTER TABLE ops_tasks ADD COLUMN hold_note TEXT;")
        .unwrap();
    for _ in 0..3 {
        let error = initialize(root.0.clone()).err().unwrap();
        assert!(error.contains("hold_note"), "{error}");
        assert_eq!(folder_listing(&directory), archives);
    }
    for archive in archives {
        backup::verify_backup(&root.0, &directory.join(archive)).unwrap();
    }
}

#[test]
fn failed_upgrade_keeps_the_recovery_archive_if_original_is_unavailable() {
    let _serial = gate_serial();
    let root = schema_fifteen_with_safety_backups();
    let directory = root.0.join(backup::SAFETY_BACKUPS);
    let archive = backup::write_upgrade_backup(&root.0).unwrap();
    fs::rename(root.0.join(DATABASE), root.0.join("unavailable")).unwrap();
    backup::finish_upgrade_backup(&root.0, &archive, 15, false);
    assert!(!root.0.join(DATABASE).exists());
    assert_eq!(folder_listing(&directory).len(), 3);
    let manifest = backup::verify_backup(&root.0, &archive).unwrap();
    assert_eq!(manifest.schema_version, 15);
    assert_eq!(manifest.counts.customers, 1);
}

#[test]
fn extension_migration_failure_rolls_back_schema_and_new_tables() {
    let root = TempData::new();
    let connection = legacy_schema2(&root);
    connection
        .execute("CREATE TABLE knowledge_pages (conflict TEXT)", [])
        .expect("simulate incompatible table");
    drop(connection);
    assert!(
        initialize(root.0.clone()).is_err(),
        "migration should reject incompatible table"
    );
    let connection =
        configured_connection(&root.0.join("tradequill.sqlite3")).expect("inspect after rollback");
    let version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 2);
    let new_tables: i64 = connection.query_row("SELECT count(*) FROM sqlite_master WHERE name IN ('products', 'knowledge_documents', 'knowledge_versions')", [], |row| row.get(0)).unwrap();
    assert_eq!(new_tables, 0);
    let customer_name: String = connection
        .query_row("SELECT name FROM customers WHERE id = 1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(customer_name, "Legacy contact");
}

#[test]
fn migrates_and_persists_complete_customer_workflow() {
    let root = TempData::new();
    assert_eq!(
        initialize(root.0.clone())
            .expect("initialize")
            .schema_version,
        SCHEMA_VERSION
    );
    save_customer(root.0.clone(), customer("Alice")).expect("customer");
    let customer_id = first_customer_id(&root);
    save_inquiry(
        root.0.clone(),
        InquiryInput {
            id: None,
            customer_id,
            received_on: "2026-09-20".into(),
            content: "Need two product options".into(),
            source: "展会".into(),
            country: "美国".into(),
            products: vec!["Widget A".into(), "Widget B".into()],
            stage: "new".into(),
        },
    )
    .expect("inquiry");
    let inquiry_id = business_snapshot(root.0.clone())
        .expect("snapshot")
        .inquiries[0]
        .id;
    save_quote(
        root.0.clone(),
        QuoteInput {
            id: None,
            customer_id,
            inquiry_id: Some(inquiry_id),
            quoted_on: "2026-09-21".into(),
            content: "Widget A, 100 units".into(),
            amount: "1200.50".into(),
            currency: "USD".into(),
            notes: String::new(),
        },
    )
    .expect("quote");
    save_sample(
        root.0.clone(),
        SampleInput {
            id: None,
            customer_id,
            inquiry_id: Some(inquiry_id),
            product: "Widget A".into(),
            quantity: 2,
            requested_on: "2026-09-22".into(),
            notes: String::new(),
        },
    )
    .expect("sample");
    let sample_id = business_snapshot(root.0.clone()).expect("snapshot").samples[0].id;
    append_sample_progress(
        root.0.clone(),
        SampleProgressInput {
            sample_id,
            stage: "preparing".into(),
            occurred_on: "2026-09-23".into(),
            notes: "包装中".into(),
        },
    )
    .expect("progress");
    append_sample_progress(
        root.0.clone(),
        SampleProgressInput {
            sample_id,
            stage: "sent".into(),
            occurred_on: "2026-09-24".into(),
            notes: String::new(),
        },
    )
    .expect("sent progress");
    update_sample_shipment(
        root.0.clone(),
        SampleShipmentInput {
            sample_id,
            carrier: "DHL".into(),
            tracking_number: "TEST123".into(),
        },
    )
    .expect("shipment");
    save_follow_up_task(
        root.0.clone(),
        FollowUpTaskInput {
            id: None,
            customer_id,
            inquiry_id: Some(inquiry_id),
            due_at: "2026-09-27T10:30".into(),
            content: "确认样品签收".into(),
        },
    )
    .expect("task");

    let snapshot = business_snapshot(root.0.clone()).expect("snapshot");
    assert_eq!(snapshot.customers.len(), 1);
    assert_eq!(snapshot.inquiries[0].products.len(), 2);
    assert_eq!(snapshot.quotes[0].amount, "1200.50");
    assert_eq!(snapshot.samples[0].current_stage, "sent");
    assert_eq!(snapshot.samples[0].progress.len(), 3);
    assert_eq!(snapshot.samples[0].tracking_number, "TEST123");
    assert_eq!(snapshot.tasks.len(), 1);
    assert_eq!(
        initialize(root.0.clone())
            .expect("reinitialize")
            .schema_version,
        SCHEMA_VERSION
    );
    assert_eq!(
        business_snapshot(root.0.clone())
            .expect("reopen")
            .customers
            .len(),
        1
    );
}

#[test]
fn rejects_cross_customer_relations_without_partial_writes() {
    let root = TempData::new();
    save_customer(root.0.clone(), customer("Alice")).expect("Alice");
    save_customer(root.0.clone(), customer("Bob")).expect("Bob");
    let snapshot = business_snapshot(root.0.clone()).expect("snapshot");
    let alice = snapshot
        .customers
        .iter()
        .find(|item| item.name == "Alice")
        .expect("Alice id")
        .id;
    let bob = snapshot
        .customers
        .iter()
        .find(|item| item.name == "Bob")
        .expect("Bob id")
        .id;
    save_inquiry(
        root.0.clone(),
        InquiryInput {
            id: None,
            customer_id: alice,
            received_on: "2026-09-20".into(),
            content: "Inquiry".into(),
            source: "网站".into(),
            country: "美国".into(),
            products: vec!["Widget".into()],
            stage: "new".into(),
        },
    )
    .expect("inquiry");
    let inquiry_id = business_snapshot(root.0.clone())
        .expect("snapshot")
        .inquiries[0]
        .id;
    let error = save_quote(
        root.0.clone(),
        QuoteInput {
            id: None,
            customer_id: bob,
            inquiry_id: Some(inquiry_id),
            quoted_on: "2026-09-21".into(),
            content: "Invalid relation".into(),
            amount: "1.00".into(),
            currency: "USD".into(),
            notes: String::new(),
        },
    )
    .expect_err("cross-customer relation must fail");
    assert!(error.contains("只能关联"));
    assert!(business_snapshot(root.0.clone())
        .expect("snapshot")
        .quotes
        .is_empty());
}

#[test]
fn rejects_invalid_sample_transition_without_losing_history() {
    let root = TempData::new();
    save_customer(root.0.clone(), customer("Alice")).expect("customer");
    let customer_id = first_customer_id(&root);
    save_sample(
        root.0.clone(),
        SampleInput {
            id: None,
            customer_id,
            inquiry_id: None,
            product: "Widget".into(),
            quantity: 1,
            requested_on: "2026-09-20".into(),
            notes: String::new(),
        },
    )
    .expect("sample");
    let sample_id = business_snapshot(root.0.clone()).expect("snapshot").samples[0].id;
    let error = append_sample_progress(
        root.0.clone(),
        SampleProgressInput {
            sample_id,
            stage: "completed".into(),
            occurred_on: "2026-09-21".into(),
            notes: String::new(),
        },
    )
    .expect_err("invalid transition must fail");
    assert!(error.contains("不能从"));
    let snapshot = business_snapshot(root.0.clone()).expect("snapshot");
    assert_eq!(snapshot.samples[0].current_stage, "requested");
    assert_eq!(snapshot.samples[0].progress.len(), 1);
}

#[test]
fn keeps_sample_progress_dates_chronological() {
    let root = TempData::new();
    save_customer(root.0.clone(), customer("Alice")).expect("customer");
    let customer_id = first_customer_id(&root);
    save_sample(
        root.0.clone(),
        SampleInput {
            id: None,
            customer_id,
            inquiry_id: None,
            product: "Widget".into(),
            quantity: 1,
            requested_on: "2026-09-20".into(),
            notes: String::new(),
        },
    )
    .expect("sample");
    let sample_id = business_snapshot(root.0.clone()).expect("snapshot").samples[0].id;
    append_sample_progress(
        root.0.clone(),
        SampleProgressInput {
            sample_id,
            stage: "preparing".into(),
            occurred_on: "2026-09-22".into(),
            notes: String::new(),
        },
    )
    .expect("progress");

    let error = append_sample_progress(
        root.0.clone(),
        SampleProgressInput {
            sample_id,
            stage: "sent".into(),
            occurred_on: "2026-09-21".into(),
            notes: String::new(),
        },
    )
    .expect_err("progress cannot move backward in time");
    assert!(error.contains("不能早于"));

    let error = save_sample(
        root.0.clone(),
        SampleInput {
            id: Some(sample_id),
            customer_id,
            inquiry_id: None,
            product: "Widget".into(),
            quantity: 1,
            requested_on: "2026-09-23".into(),
            notes: String::new(),
        },
    )
    .expect_err("request date is immutable after progress begins");
    assert!(error.contains("不能更改申请日期"));

    let snapshot = business_snapshot(root.0.clone()).expect("snapshot");
    assert_eq!(snapshot.samples[0].requested_on, "2026-09-20");
    assert_eq!(snapshot.samples[0].current_stage, "preparing");
    assert_eq!(snapshot.samples[0].progress.len(), 2);
}

#[test]
fn daily_reminder_is_deduplicated() {
    let root = TempData::new();
    save_customer(root.0.clone(), customer("Alice")).expect("customer");
    let customer_id = first_customer_id(&root);
    save_follow_up_task(
        root.0.clone(),
        FollowUpTaskInput {
            id: None,
            customer_id,
            inquiry_id: None,
            due_at: "2026-09-27T08:00".into(),
            content: "Follow up".into(),
        },
    )
    .expect("task");
    assert!(due_reminder(
        root.0.clone(),
        "2026-09-27".into(),
        "2026-09-27T08:59".into()
    )
    .expect("before reminder")
    .is_none());
    let reminder = due_reminder(
        root.0.clone(),
        "2026-09-27".into(),
        "2026-09-27T09:00".into(),
    )
    .expect("reminder")
    .expect("summary");
    assert_eq!(reminder.due_today, 1);
    mark_reminder_sent(root.0.clone(), "2026-09-27".into()).expect("mark sent");
    assert!(due_reminder(
        root.0.clone(),
        "2026-09-27".into(),
        "2026-09-27T10:00".into()
    )
    .expect("deduplicated")
    .is_none());
}

#[test]
fn refuses_to_open_newer_schema() {
    let root = TempData::new();
    fs::create_dir_all(&root.0).expect("temp data dir");
    let connection = Connection::open(root.0.join("tradequill.sqlite3")).expect("database");
    connection
        .pragma_update(None, "user_version", 999)
        .expect("set version");
    connection
        .execute_batch(
            "CREATE TABLE future_data(value TEXT); INSERT INTO future_data VALUES ('keep');",
        )
        .expect("future data");
    drop(connection);
    let before = fs::read(root.0.join("tradequill.sqlite3")).expect("read original database");
    let error = initialize(root.0.clone())
        .err()
        .expect("newer schema must fail");
    assert!(error.contains("更新版本"));
    assert!(!root.0.join(backup::SAFETY_BACKUPS).exists());
    assert_eq!(
        fs::read(root.0.join("tradequill.sqlite3")).expect("read refused database"),
        before,
        "rejecting a newer schema must not modify its database bytes"
    );
}

#[test]
fn preserves_frozen_schema_two_records_on_repeated_startup() {
    let root = TempData::new();
    fs::create_dir_all(&root.0).expect("temp directory");
    let connection = configured_connection(&root.0.join("tradequill.sqlite3")).expect("database");
    connection
        .execute_batch(include_str!("fixtures/schema_v2.sql"))
        .expect("schema 2 fixture");
    drop(connection);

    for _ in 0..2 {
        assert_eq!(
            initialize(root.0.clone()).expect("upgrade").schema_version,
            SCHEMA_VERSION
        );
        let snapshot = business_snapshot(root.0.clone()).expect("read old records");
        assert_eq!(snapshot.customers.len(), 1);
        assert_eq!(snapshot.customers[0].name, "Legacy Buyer");
        assert_eq!(
            snapshot.inquiries[0].products,
            ["自由文本产品 A", "未知规格 B"]
        );
        assert_eq!(snapshot.quotes.len(), 1);
        assert_eq!(snapshot.quotes[0].id, 31);
        assert_eq!(snapshot.quotes[0].customer_id, 11);
        assert_eq!(snapshot.quotes[0].inquiry_id, Some(21));
        assert_eq!(snapshot.quotes[0].content, "只有文本的旧报价，不推断数量");
        assert_eq!(snapshot.quotes[0].amount, "1234.56");
        assert_eq!(snapshot.quotes[0].notes, "旧报价备注");
        assert_eq!(snapshot.samples[0].product, "旧样品自由文本");
        assert_eq!(snapshot.samples[0].progress.len(), 3);
        assert_eq!(snapshot.samples[0].tracking_number, "SAMPLE-001");
        assert!(snapshot.tasks[0].completed);
        assert_eq!(
            snapshot.tasks[0].completed_at.as_deref(),
            Some("2026-09-06T09:35:00Z")
        );
        let connection = open(root.0.clone()).expect("reopen");
        let marker: String = connection
            .query_row(
                "SELECT value FROM app_metadata WHERE key='fixture'",
                [],
                |row| row.get(0),
            )
            .expect("metadata");
        assert_eq!(marker, "schema-2");
        let reminders: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM reminder_deliveries WHERE local_date='2026-09-06'",
                [],
                |row| row.get(0),
            )
            .expect("reminders");
        assert_eq!(reminders, 1);
    }
}

#[test]
fn schema_eleven_upgrade_adds_ops_tables_atomically_and_keeps_data() {
    let root = TempData::new();
    initialize(root.0.clone()).unwrap();
    save_customer(root.0.clone(), customer("Keep me")).unwrap();
    let connection = configured_connection(&root.0.join(DATABASE)).unwrap();
    drop_ops_tables(&connection);
    connection
        .execute_batch(
            "DROP TABLE competitor_pages; CREATE TABLE ops_metrics(blocker TEXT); PRAGMA user_version = 11;",
        )
        .unwrap();
    assert!(initialize(root.0.clone()).is_err());
    let count = |sql: &str| -> i64 { connection.query_row(sql, [], |row| row.get(0)).unwrap() };
    let ops =
        "SELECT count(*) FROM sqlite_master WHERE type='table' AND name LIKE 'ops!_%' ESCAPE '!'";
    assert_eq!(count(ops), 1, "only the blocker survives the rollback");
    assert_eq!(count("PRAGMA user_version"), 11);

    connection.execute_batch("DROP TABLE ops_metrics;").unwrap();
    for _ in 0..2 {
        initialize(root.0.clone()).unwrap();
        assert_eq!(count("PRAGMA user_version"), SCHEMA_VERSION);
        assert_eq!(count(ops), 30);
        assert_eq!(customer_names(&root), ["Keep me"]);
        // Written on the first pass, still there after the second start.
        connection
            .execute(
                "INSERT OR IGNORE INTO ops_tasks(uid,module,title,input,status,updated_by,updated_at)
                 VALUES('t','selection','x','{}','s','u','t')",
                [],
            )
            .unwrap();
        assert_eq!(count("SELECT count(*) FROM ops_tasks"), 1);
    }
}

#[test]
fn schema_fifteen_upgrade_adds_board_columns_atomically_and_keeps_tasks() {
    let root = schema_19::legacy_workspace(15);
    let connection = configured_connection(&root.0.join(DATABASE)).unwrap();
    connection
        .execute_batch(
            "INSERT INTO ops_tasks(id,module,title,input,status,updated_by,updated_at)
             VALUES('legacy','selection','x','{}','待领取','human:local','t'),
                   ('known','selection','y','{}','screening','human:local','t');
             ALTER TABLE ops_tasks ADD COLUMN hold_note TEXT;
             PRAGMA user_version = 15;",
        )
        .unwrap();
    assert!(initialize(root.0.clone()).is_err());
    let count = |sql: &str| -> i64 { connection.query_row(sql, [], |row| row.get(0)).unwrap() };
    let board_columns =
        "SELECT count(*) FROM pragma_table_info('ops_tasks') WHERE name IN ('agent','hold','hold_reason')";
    let status = |sql: &str, id: &str| -> String {
        connection.query_row(sql, [id], |row| row.get(0)).unwrap()
    };
    assert_eq!(count(board_columns), 0, "the failed upgrade rolls back");
    assert_eq!(count("PRAGMA user_version"), 15);
    assert_eq!(
        status("SELECT status FROM ops_tasks WHERE id = ?1", "legacy"),
        "待领取"
    );

    connection
        .execute_batch("ALTER TABLE ops_tasks DROP COLUMN hold_note;")
        .unwrap();
    for _ in 0..2 {
        initialize(root.0.clone()).unwrap();
        assert_eq!(count("PRAGMA user_version"), SCHEMA_VERSION);
        assert_eq!(count(board_columns), 3);
        let sql = "SELECT status FROM ops_tasks WHERE uid = ?1";
        assert_eq!(status(sql, "legacy"), "pending");
        assert_eq!(status(sql, "known"), "screening");
    }
}

fn insert_rate_source(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO ops_rate_sources(uid, name, tool, content, sha256, updated_by, updated_at)
         VALUES ('source','sample.txt','text',x'616263','ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad','human:local','2026-12-01T00:00:00Z');",
    )
    .unwrap();
}

#[test]
fn schema_seventeen_upgrade_adds_shortlist_atomically_and_keeps_tasks_and_rates() {
    let root = schema_19::legacy_workspace(17);
    let connection = configured_connection(&root.0.join(DATABASE)).unwrap();
    insert_rate_source(&connection);
    connection
        .execute_batch(
            "INSERT INTO ops_tasks(id,module,title,input,status,updated_by,updated_at)
             VALUES('kept','selection','x','{}','screening','human:local','t');
             CREATE TABLE ops_rule_overrides(blocker TEXT);
             PRAGMA user_version = 17;",
        )
        .unwrap();
    assert!(initialize(root.0.clone()).is_err());
    let count = |sql: &str| -> i64 { connection.query_row(sql, [], |row| row.get(0)).unwrap() };
    let shortlist = "SELECT count(*) FROM sqlite_master WHERE type='table'
        AND name IN ('ops_candidate_checks','ops_candidate_risks','ops_rule_overrides')";
    assert_eq!(
        count(shortlist),
        1,
        "only the blocker survives the rollback"
    );
    assert_eq!(count("PRAGMA user_version"), 17);

    connection
        .execute_batch("DROP TABLE ops_rule_overrides;")
        .unwrap();
    for _ in 0..2 {
        initialize(root.0.clone()).unwrap();
        assert_eq!(count("PRAGMA user_version"), SCHEMA_VERSION);
        assert_eq!(count(shortlist), 3);
        assert_eq!(
            count("SELECT count(*) FROM ops_rate_sources WHERE content=x'616263'"),
            1
        );
        assert_eq!(
            count("SELECT count(*) FROM ops_params WHERE table_name='logistics_policy'"),
            1
        );
        assert_eq!(
            count("SELECT count(*) FROM ops_tasks WHERE uid = 'kept'"),
            1
        );
    }
}

#[test]
fn schema_sixteen_rate_library_upgrade_is_atomic_and_restart_preserves_originals() {
    let root = schema_19::legacy_workspace(16);
    let conn = configured_connection(&root.0.join(DATABASE)).unwrap();
    conn.execute_batch(
        "CREATE TABLE ops_rate_entries(blocker TEXT);
         PRAGMA user_version = 16;",
    )
    .unwrap();
    let count = |sql: &str| -> i64 { conn.query_row(sql, [], |row| row.get(0)).unwrap() };
    assert!(initialize(root.0.clone()).is_err());
    assert_eq!(count("PRAGMA user_version"), 16);
    assert_eq!(
        count("SELECT count(*) FROM ops_params WHERE table_name='logistics_policy'"),
        0
    );
    assert_eq!(
        count("SELECT count(*) FROM sqlite_master WHERE name IN ('ops_rate_sources', 'ops_rate_owner')"),
        0
    );
    conn.execute_batch("DROP TABLE ops_rate_entries;").unwrap();
    initialize(root.0.clone()).unwrap();
    insert_rate_source(&conn);
    for _ in 0..2 {
        initialize(root.0.clone()).unwrap();
        assert_eq!(count("PRAGMA user_version"), SCHEMA_VERSION);
        assert_eq!(
            count("SELECT count(*) FROM ops_rate_sources WHERE content=x'616263'"),
            1
        );
        assert_eq!(
            count("SELECT count(*) FROM ops_params WHERE table_name='logistics_policy'"),
            1
        );
    }
    conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .unwrap();
    assert!(initialize(root.0.clone()).is_err());
    assert_eq!(count("PRAGMA user_version"), SCHEMA_VERSION + 1);
    assert_eq!(count("SELECT count(*) FROM ops_rate_sources"), 1);
}

#[test]
fn failed_migration_rolls_back_schema_and_allows_retry() {
    let root = TempData::new();
    fs::create_dir_all(&root.0).expect("temp directory");
    let connection = configured_connection(&root.0.join("tradequill.sqlite3")).expect("database");
    connection
        .execute_batch(
            "CREATE TABLE app_metadata(key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);
         INSERT INTO app_metadata VALUES ('product', 'TradeQuill');
         CREATE TABLE quote_records(marker TEXT);
         INSERT INTO quote_records VALUES ('must survive');
         PRAGMA user_version = 1;",
        )
        .expect("migration conflict fixture");
    drop(connection);

    assert!(initialize(root.0.clone()).is_err());
    let connection =
        configured_connection(&root.0.join("tradequill.sqlite3")).expect("inspect rollback");
    let version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("version");
    assert_eq!(version, 1);
    let partial_tables: i64 = connection.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name IN ('customers', 'inquiries')", [], |row| row.get(0)).expect("schema");
    assert_eq!(
        partial_tables, 0,
        "tables created before the failure must roll back"
    );
    let marker: String = connection
        .query_row("SELECT marker FROM quote_records", [], |row| row.get(0))
        .expect("original data");
    assert_eq!(marker, "must survive");
    connection
        .execute_batch("DROP TABLE quote_records;")
        .expect("remove synthetic conflict");
    drop(connection);
    assert_eq!(
        initialize(root.0.clone())
            .expect("retry migration")
            .schema_version,
        SCHEMA_VERSION
    );
}

fn customer_names(root: &TempData) -> Vec<String> {
    business_snapshot(root.0.clone())
        .expect("snapshot")
        .customers
        .into_iter()
        .map(|customer| customer.name)
        .collect()
}

pub(super) fn backup_customer_names(backup: &Path) -> Vec<String> {
    let manifest = backup::verify_archive(backup).expect("safety backup verifies");
    assert_eq!(manifest.schema_version, SCHEMA_VERSION);
    let extracted = TempData::new();
    fs::create_dir_all(&extracted.0).unwrap();
    let database = extracted.0.join("backup.sqlite3");
    let mut archive = zip::ZipArchive::new(fs::File::open(backup).unwrap()).unwrap();
    std::io::copy(
        &mut archive.by_name("data/tradequill.sqlite3").unwrap(),
        &mut fs::File::create(&database).unwrap(),
    )
    .unwrap();
    let names: Vec<String> = Connection::open(&database)
        .unwrap()
        .prepare("SELECT name FROM customers")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(manifest.counts.customers, names.len() as i64);
    names
}

/// Loads share the process-wide data gate, so tests that take it run one at a time.
pub(super) fn gate_serial() -> tokio::sync::MutexGuard<'static, ()> {
    TEST_DATA_GATE.blocking_lock()
}

fn local_target() -> TempData {
    let target = TempData::new();
    save_customer(target.0.clone(), customer("Local contact")).expect("local customer");
    target
}

fn current_source(name: &str) -> TempData {
    let source = TempData::new();
    save_customer(source.0.clone(), customer(name)).expect("source customer");
    source
}

#[test]
fn imports_and_migrates_selected_database_after_safety_backup() {
    let _serial = gate_serial();
    let source = TempData::new();
    drop(legacy_schema2(&source));
    let source_file = source.0.join("tradequill.sqlite3");
    let source_bytes = fs::read(&source_file).expect("source bytes");
    let source_modified = fs::metadata(&source_file).unwrap().modified().unwrap();
    let target = local_target();

    let name = import_database(target.0.clone(), &source_file).expect("import");
    let backup = target.0.join("safety-backups").join(&name);

    assert_eq!(customer_names(&target), vec!["Legacy contact"]);
    assert_eq!(
        initialize(target.0.clone()).unwrap().schema_version,
        SCHEMA_VERSION
    );
    assert_eq!(fs::read(&source_file).unwrap(), source_bytes);
    assert_eq!(
        fs::metadata(&source_file).unwrap().modified().unwrap(),
        source_modified
    );
    assert!(
        name.starts_with("恢复前-") && name.ends_with(".tqbackup"),
        "{name}"
    );
    assert_eq!(backup_customer_names(&backup), vec!["Local contact"]);
    assert!(restore::leftovers(&target.0).is_empty());
    assert!(target.0.join("attachments").is_dir());
}

fn folder_listing(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn opens_only_a_local_copy_of_a_shared_wal_database() {
    let _serial = gate_serial();
    let source = current_source("Remote contact");
    let source_file = source.0.join("tradequill.sqlite3");
    let connection = Connection::open(&source_file).unwrap();
    let mode: String = connection
        .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    drop(connection);
    let before = folder_listing(&source.0);
    let bytes = fs::read(&source_file).unwrap();
    let target = local_target();

    import_database(target.0.clone(), &source_file).expect("import");

    assert_eq!(customer_names(&target), vec!["Remote contact"]);
    assert_eq!(
        folder_listing(&source.0),
        before,
        "no sidecars next to the source"
    );
    assert_eq!(fs::read(&source_file).unwrap(), bytes);
}

#[test]
fn rejects_a_shared_file_that_is_still_being_written() {
    let _serial = gate_serial();
    let source = current_source("Remote contact");
    let source_file = source.0.join("tradequill.sqlite3");
    fs::write(source.0.join("tradequill.sqlite3-journal"), b"pending").unwrap();
    let target = local_target();

    let error = import_database(target.0.clone(), &source_file).expect_err("must reject");

    assert!(
        error.contains("未完成的写入记录") && error.contains("本机数据未改动"),
        "{error}"
    );
    assert_eq!(customer_names(&target), vec!["Local contact"]);
    assert!(restore::leftovers(&target.0).is_empty());
}

#[test]
fn rejects_invalid_databases_without_touching_local_data() {
    let _serial = gate_serial();
    let target = local_target();
    let other = TempData::new();
    fs::create_dir_all(&other.0).unwrap();

    let foreign = other.0.join("foreign.sqlite3");
    Connection::open(&foreign)
        .unwrap()
        .execute_batch("CREATE TABLE notes (body TEXT);")
        .unwrap();
    let garbage = other.0.join("garbage.sqlite3");
    fs::write(&garbage, b"not a database at all, just text").unwrap();
    let newer = TempData::new();
    initialize(newer.0.clone()).unwrap();
    let newer_file = newer.0.join("tradequill.sqlite3");
    Connection::open(&newer_file)
        .unwrap()
        .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .unwrap();

    for (file, expected) in [
        (&foreign, "不是 TradeQuill 数据库"),
        (&garbage, "不是完整的数据库"),
        (&newer_file, "更新版本"),
    ] {
        let error = import_database(target.0.clone(), file).expect_err("must reject");
        assert!(error.contains(expected), "{error}");
        assert!(error.contains("本机数据未改动"), "{error}");
        assert_eq!(customer_names(&target), vec!["Local contact"]);
    }
    assert!(!target.0.join("safety-backups").exists());
    assert!(restore::leftovers(&target.0).is_empty());
}

#[test]
fn migration_failure_keeps_local_data_and_removes_staging() {
    let _serial = gate_serial();
    let source = TempData::new();
    let connection = legacy_schema2(&source);
    connection
        .execute("CREATE TABLE knowledge_pages (conflict TEXT)", [])
        .expect("simulate incompatible table");
    drop(connection);
    let target = local_target();

    let error = import_database(target.0.clone(), &source.0.join("tradequill.sqlite3"))
        .expect_err("migration must fail");

    assert!(error.contains("无法升级到当前版本"), "{error}");
    assert_eq!(customer_names(&target), vec!["Local contact"]);
    assert!(!target.0.join("safety-backups").exists());
    assert!(restore::leftovers(&target.0).is_empty());
}

#[test]
fn failed_replacement_rolls_back_at_every_step() {
    let _serial = gate_serial();
    let source = current_source("Remote contact");
    for step in [
        restore::Step::MovedAside,
        restore::Step::MovedIn,
        restore::Step::Opened,
    ] {
        let target = local_target();
        let fail = move |at: restore::Step| {
            if at == step {
                Err("模拟故障".to_string())
            } else {
                Ok(())
            }
        };
        let error = restore::import_with(
            target.0.clone(),
            &source.0.join("tradequill.sqlite3"),
            &fail,
        )
        .expect_err("injected failure");

        assert!(
            error.contains("模拟故障") && error.contains("已保留原有数据"),
            "{error}"
        );
        assert!(error.contains("恢复前-"), "{error}");
        assert_eq!(customer_names(&target), vec!["Local contact"], "{step:?}");
        assert!(restore::leftovers(&target.0).is_empty(), "{step:?}");
        assert!(target.0.join("attachments").is_dir(), "{step:?}");
        let backups = fs::read_dir(target.0.join("safety-backups"))
            .unwrap()
            .count();
        assert_eq!(backups, 1, "{step:?}");
    }
}

/// 写到一半被强制结束后留在磁盘上的日志。SQLite 还没有同步，首字节是 0。
fn leave_unsynced_journal(root: &TempData) {
    let journal = root.0.join("tradequill.sqlite3-journal");
    let db = configured_connection(&root.0.join(DATABASE)).unwrap();
    db.execute_batch("BEGIN IMMEDIATE; UPDATE customers SET name = 'Unsaved';")
        .unwrap();
    let left = fs::read(&journal).unwrap();
    db.execute_batch("ROLLBACK").unwrap();
    drop(db);
    assert_eq!(left[0], 0);
    fs::write(journal, left).unwrap();
}

#[test]
fn a_write_killed_before_sync_does_not_block_backup_or_replacement() {
    let _serial = gate_serial();
    let target = local_target();
    let output = TempData::new();
    fs::create_dir_all(&output.0).unwrap();
    let archive = output.0.join("local.tqbackup");
    leave_unsynced_journal(&target);
    backup::create_backup(&target.0, &archive).unwrap();
    assert_eq!(backup_customer_names(&archive), ["Local contact"]);

    let source = current_source("Remote contact");
    let source_file = source.0.join(DATABASE);
    for step in [
        restore::Step::MovedAside,
        restore::Step::MovedIn,
        restore::Step::Opened,
    ] {
        leave_unsynced_journal(&target);
        let error = restore::import_with(target.0.clone(), &source_file, &|at| {
            if at == step {
                Err("模拟故障".into())
            } else {
                Ok(())
            }
        })
        .unwrap_err();
        assert!(error.contains("已保留原有数据"), "{error}");
        assert_eq!(customer_names(&target), ["Local contact"], "{step:?}");
    }

    leave_unsynced_journal(&target);
    import_database(target.0.clone(), &source_file).unwrap();
    assert_eq!(customer_names(&target), ["Remote contact"]);
    save_customer(target.0.clone(), customer("New contact")).unwrap();
    assert_eq!(customer_names(&target).len(), 2);

    leave_unsynced_journal(&target);
    let runtime = restore::RestoreRuntime::default();
    let prepared = runtime.prepare_restore(&target.0, &archive).unwrap();
    runtime.confirm_restore(&target.0, &prepared.token).unwrap();
    assert_eq!(customer_names(&target), ["Local contact"]);
    assert!(restore::leftovers(&target.0).is_empty());
}

#[test]
fn a_write_killed_before_sync_does_not_block_upgrade() {
    let root = schema_fifteen_workspace();
    let directory = root.0.join(backup::SAFETY_BACKUPS);
    leave_unsynced_journal(&root);
    for _ in 0..2 {
        assert_eq!(
            initialize(root.0.clone()).unwrap().schema_version,
            SCHEMA_VERSION
        );
        assert_eq!(customer_names(&root), ["Local contact"]);
        let archives = folder_listing(&directory);
        assert_eq!(archives.len(), 1);
        let manifest = backup::verify_archive(&directory.join(&archives[0])).unwrap();
        assert_eq!(
            (manifest.schema_version, manifest.counts.customers),
            (15, 1)
        );
    }
}

#[test]
fn backup_first_rolls_back_a_write_killed_after_it_reached_the_database() {
    let _serial = gate_serial();
    let root = local_target();
    let files = [DATABASE, "tradequill.sqlite3-journal"].map(|name| root.0.join(name));
    let before = fs::read(&files[0]).unwrap();
    let db = configured_connection(&files[0]).unwrap();
    // 缓存放不下时，SQLite 先同步日志，再把没有提交的内容写进数据库。
    db.execute_batch(
        "PRAGMA cache_size = 1; BEGIN IMMEDIATE;
         UPDATE customers SET name = 'Unsaved', notes = hex(zeroblob(1000000));",
    )
    .unwrap();
    let killed = files.each_ref().map(|file| fs::read(file).unwrap());
    drop(db);
    let leave_killed = || {
        for (file, bytes) in files.iter().zip(&killed) {
            fs::write(file, bytes).unwrap();
        }
    };
    leave_killed();
    assert!(killed[0] != before && killed[1][0] != 0);
    assert!(backup::unfinished_write(&root.0));

    let output = TempData::new();
    fs::create_dir_all(&output.0).unwrap();
    let archive = output.0.join("local.tqbackup");
    backup::create_backup(&root.0, &archive).unwrap();
    assert_eq!(backup_customer_names(&archive), ["Local contact"]);
    assert!(fs::read(&files[0]).unwrap() == before);

    // 确认恢复之前不会重新初始化数据库，也要先回滚再判断。
    let runtime = restore::RestoreRuntime::default();
    let prepared = runtime.prepare_restore(&root.0, &archive).unwrap();
    leave_killed();
    let restored = runtime.confirm_restore(&root.0, &prepared.token).unwrap();
    let safety = root.0.join(backup::SAFETY_BACKUPS);
    assert_eq!(
        backup_customer_names(&safety.join(restored.safety_backup_file_name)),
        ["Local contact"]
    );
}

#[test]
fn only_a_synced_journal_counts_as_an_unfinished_write() {
    let root = TempData::new();
    let journal = root.0.join("tradequill.sqlite3-journal");
    fs::create_dir_all(&root.0).unwrap();
    assert!(!backup::unfinished_write(&root.0));
    for (bytes, unfinished) in [("", false), ("\0left", false), ("synced", true)] {
        fs::write(&journal, bytes).unwrap();
        assert_eq!(backup::unfinished_write(&root.0), unfinished, "{bytes:?}");
    }
    // 读不到内容时不能放行。
    fs::remove_file(&journal).unwrap();
    fs::create_dir(&journal).unwrap();
    assert!(backup::unfinished_write(&root.0));
}

#[test]
fn restart_rolls_back_a_killed_swap_and_finishes_a_committed_one() {
    let remote = current_source("Remote contact");
    let remote_db = remote.0.join("tradequill.sqlite3");

    let target = local_target();
    restore::simulate_killed_swap(&target.0, &remote_db, false);
    assert!(initialize(target.0.clone()).unwrap().interrupted_restore);
    assert_eq!(customer_names(&target), vec!["Local contact"]);
    assert!(restore::leftovers(&target.0).is_empty());

    let target = local_target();
    restore::simulate_killed_swap(&target.0, &remote_db, true);
    initialize(target.0.clone()).unwrap();
    assert_eq!(customer_names(&target), vec!["Remote contact"]);
    assert!(restore::leftovers(&target.0).is_empty());
}

#[test]
fn restart_rolls_back_a_swap_killed_halfway_and_drops_the_stray_journal() {
    let target = local_target();
    restore::simulate_killed_after_database_moved(&target.0);
    initialize(target.0.clone()).unwrap();
    assert_eq!(customer_names(&target), vec!["Local contact"]);
    assert!(!target.0.join("tradequill.sqlite3-journal").exists());
    assert!(target.0.join("attachments").is_dir());
    assert!(restore::leftovers(&target.0).is_empty());
}

#[test]
fn verification_rejects_tampered_backups() {
    let _serial = gate_serial();
    let target = local_target();
    let source = current_source("Remote contact");
    let name =
        import_database(target.0.clone(), &source.0.join("tradequill.sqlite3")).expect("import");
    let original = target.0.join("safety-backups").join(name);
    let mut archive = zip::ZipArchive::new(fs::File::open(&original).unwrap()).unwrap();
    let mut entries = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut bytes).unwrap();
        entries.push((entry.name().unwrap().into_owned(), bytes));
    }
    type Entries = Vec<(String, Vec<u8>)>;
    let rewrite = |label: &str, change: &dyn Fn(&mut Entries)| {
        let mut changed = entries.clone();
        change(&mut changed);
        let path = target.0.join(format!("{label}.tqbackup"));
        let mut writer = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        for (entry, bytes) in &changed {
            writer
                .start_file(entry.as_str(), zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut writer, bytes).unwrap();
        }
        writer.finish().unwrap();
        path
    };
    let flipped = rewrite("flipped", &|entries| {
        let database = entries
            .iter_mut()
            .find(|(name, _)| name.starts_with("data/"))
            .unwrap();
        database.1[200] ^= 0xff;
    });
    let extra = rewrite("extra", &|entries| {
        entries.push(("attachments/unlisted.txt".into(), b"x".to_vec()))
    });
    let missing = rewrite("missing", &|entries| {
        entries.retain(|(name, _)| !name.starts_with("data/"))
    });
    for path in [flipped, extra, missing] {
        assert!(backup::verify_archive(&path).is_err(), "{path:?}");
    }
    assert!(backup::verify_archive(&original).is_ok());
}

#[test]
fn startup_removes_staging_but_keeps_previous_data_without_journal() {
    let target = TempData::new();
    for folder in [
        ".restore-staging/old",
        ".backup-staging/old",
        ".restore-previous/old",
    ] {
        fs::create_dir_all(target.0.join(folder)).unwrap();
    }
    initialize(target.0.clone()).unwrap();
    assert_eq!(restore::leftovers(&target.0), vec![".restore-previous"]);
}

#[test]
fn keeps_only_the_three_newest_safety_backups() {
    let _serial = gate_serial();
    let target = local_target();
    let source = current_source("Remote contact");
    let mut created = Vec::new();
    for _ in 0..4 {
        let name = import_database(target.0.clone(), &source.0.join("tradequill.sqlite3"))
            .expect("import");
        created.push(target.0.join("safety-backups").join(name));
    }
    let mut kept: Vec<PathBuf> = fs::read_dir(target.0.join("safety-backups"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    kept.sort();
    let mut newest = created[1..].to_vec();
    newest.sort();
    assert_eq!(kept, newest);

    let db = configured_connection(&target.0.join(DATABASE)).unwrap();
    undo_schema_16(&db);
    db.pragma_update(None, "user_version", 15).unwrap();
    drop(db);
    initialize(target.0.clone()).unwrap();
    let directory = target.0.join(backup::SAFETY_BACKUPS);
    assert_eq!(folder_listing(&directory).len(), 3);
    assert!(!created[1].exists());
    assert!(created[2].exists() && created[3].exists());
}

#[test]
fn commands_are_rejected_while_data_is_replaced() {
    let _serial = gate_serial();
    let exclusive = exclusive_access().unwrap();
    let error = shared_access().expect_err("gate is held");
    assert_eq!(error, "正在备份/恢复，请稍后重试。");
    drop(exclusive);
}

#[test]
fn waiting_backup_rejects_new_commands_and_lets_running_commands_finish() {
    let _serial = gate_serial();
    let running = shared_access().unwrap();
    let (acquired, completed) = std::sync::mpsc::channel();
    let writer = std::thread::spawn(move || {
        let _exclusive = exclusive_access().unwrap();
        acquired.send(()).unwrap();
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let rejected = loop {
        match shared_access() {
            Err(error) => break error,
            Ok(read) => drop(read),
        }
        assert!(
            std::time::Instant::now() < deadline,
            "backup must reserve the gate"
        );
        std::thread::yield_now();
    };
    assert_eq!(rejected, "正在备份/恢复，请稍后重试。");
    assert!(
        completed.try_recv().is_err(),
        "running command still owns its access"
    );
    drop(running);
    completed.recv_timeout(Duration::from_secs(5)).unwrap();
    writer.join().unwrap();
    assert!(shared_access().is_ok());
}

#[test]
fn queued_replacement_is_rejected_after_rollback_requires_restart() {
    let _serial = gate_serial();
    struct ResetRestart;
    impl Drop for ResetRestart {
        fn drop(&mut self) {
            NEEDS_RESTART.store(false, Ordering::Relaxed);
        }
    }
    let _reset = ResetRestart;
    let exclusive = exclusive_access().unwrap();
    let (started, waiting) = std::sync::mpsc::channel();
    let queued = std::thread::spawn(move || {
        started.send(()).unwrap();
        exclusive_access().map(|_| ()).unwrap_err()
    });
    waiting.recv().unwrap();
    block_until_restart();
    drop(exclusive);
    assert!(queued.join().unwrap().contains("请重启应用"));
    assert!(shared_access().unwrap_err().contains("请重启应用"));
}

#[test]
fn rejects_the_working_database_and_its_symlink_without_writing() {
    let _serial = gate_serial();
    let target = local_target();
    let database = target.0.join(DATABASE);
    let before = fs::read(&database).unwrap();
    let modified = fs::metadata(&database).unwrap().modified().unwrap();
    let assert_rejected = |source: &Path| {
        let error = import_database(target.0.clone(), source).unwrap_err();
        assert!(error.contains("应用数据目录之外"), "{error}");
        assert_eq!(fs::read(&database).unwrap(), before);
        assert_eq!(
            fs::metadata(&database).unwrap().modified().unwrap(),
            modified
        );
        assert!(!target.0.join("safety-backups").exists());
    };
    assert_rejected(&database);
    #[cfg(unix)]
    {
        let alias = TempData::new();
        fs::create_dir_all(&alias.0).unwrap();
        let link = alias.0.join("alias.sqlite3");
        std::os::unix::fs::symlink(&database, &link).unwrap();
        assert_rejected(&link);
    }
}

mod commerce;
mod conversations;
mod reports;
pub(super) mod schema_19;
mod schema_20;
mod schema_23;
mod workflow;

#[test]
fn unpadded_dates_are_normalized_and_reminder_does_not_panic() {
    let root = TempData::new();
    save_customer(root.0.clone(), customer("Alice")).expect("customer");
    let customer_id = first_customer_id(&root);
    for due_at in ["2026-9-27T8:05", "2026-12-31T23:59", "2027-1-1T0:00"] {
        save_follow_up_task(
            root.0.clone(),
            FollowUpTaskInput {
                id: None,
                customer_id,
                inquiry_id: None,
                due_at: due_at.into(),
                content: "Follow up".into(),
            },
        )
        .expect("task");
    }
    let due_ats: Vec<String> = business_snapshot(root.0.clone())
        .expect("snapshot")
        .tasks
        .into_iter()
        .map(|task| task.due_at)
        .collect();
    assert_eq!(
        due_ats,
        ["2026-09-27T08:05", "2026-12-31T23:59", "2027-01-01T00:00"]
    );
    assert!(
        due_reminder(root.0.clone(), "2026-9-27".into(), "2026-9-27T8:59".into())
            .expect("before reminder")
            .is_none()
    );
    let reminder = due_reminder(root.0.clone(), "2026-9-27".into(), "2026-9-27T9:00".into())
        .expect("reminder")
        .expect("summary");
    assert_eq!(reminder.local_date, "2026-09-27");
    assert_eq!((reminder.due_today, reminder.overdue), (1, 0));
    let new_year = due_reminder(root.0.clone(), "2027-1-1".into(), "2027-01-01T9:00".into())
        .expect("new year")
        .expect("summary");
    assert_eq!((new_year.due_today, new_year.overdue), (1, 2));
    mark_reminder_sent(root.0.clone(), "2026-9-27".into()).expect("mark sent");
    assert!(due_reminder(
        root.0.clone(),
        "2026-09-27".into(),
        "2026-09-27T10:00".into()
    )
    .expect("deduplicated")
    .is_none());
}

#[test]
fn invalid_or_inconsistent_local_dates_are_rejected() {
    let root = TempData::new();
    save_customer(root.0.clone(), customer("Alice")).expect("customer");
    let customer_id = first_customer_id(&root);
    for due_at in ["2026-02-30T09:00", "2026-09-27T9:60", "2026-09-27"] {
        assert!(save_follow_up_task(
            root.0.clone(),
            FollowUpTaskInput {
                id: None,
                customer_id,
                inquiry_id: None,
                due_at: due_at.into(),
                content: "Follow up".into(),
            },
        )
        .is_err());
    }
    assert!(business_snapshot(root.0.clone())
        .expect("snapshot")
        .tasks
        .is_empty());
    for (date, time) in [
        ("2026-02-30", "2026-02-30T09:00"),
        ("2026-09-27", "2026-09-27T24:00"),
        ("2026-09-27", "2026-09-28T09:00"),
        ("2026-9-27", "2026-09-2T09:00"),
        ("99999-1-1", "2026-09-27T09:00"),
        ("2026/09/27", "2026-09-27T09:00"),
    ] {
        assert!(
            due_reminder(root.0.clone(), date.into(), time.into()).is_err(),
            "{date} {time}"
        );
    }
}

#[test]
fn unpadded_sample_dates_compare_by_calendar_day() {
    let root = TempData::new();
    save_customer(root.0.clone(), customer("Alice")).expect("customer");
    let customer_id = first_customer_id(&root);
    save_sample(
        root.0.clone(),
        SampleInput {
            id: None,
            customer_id,
            inquiry_id: None,
            product: "Widget".into(),
            quantity: 1,
            requested_on: "2026-9-20".into(),
            notes: String::new(),
        },
    )
    .expect("sample");
    let sample_id = business_snapshot(root.0.clone()).expect("snapshot").samples[0].id;
    let progress = |stage: &str, occurred_on: &str| {
        append_sample_progress(
            root.0.clone(),
            SampleProgressInput {
                sample_id,
                stage: stage.into(),
                occurred_on: occurred_on.into(),
                notes: String::new(),
            },
        )
    };
    progress("preparing", "2026-9-22").expect("preparing");
    let error = progress("sent", "2026-09-3").expect_err("earlier calendar day");
    assert!(error.contains("不能早于"));
    progress("sent", "2026-10-1").expect("next month");
    progress("received", "2027-1-2").expect("next year");

    let sample = &business_snapshot(root.0.clone()).expect("snapshot").samples[0];
    assert_eq!(sample.requested_on, "2026-09-20");
    let dates: Vec<&str> = sample
        .progress
        .iter()
        .map(|entry| entry.occurred_on.as_str())
        .collect();
    assert_eq!(
        dates,
        ["2026-09-20", "2026-09-22", "2026-10-01", "2027-01-02"]
    );
}

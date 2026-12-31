//! 事件与流程任务的迁移、启动恢复和并发完成（#168）。
use super::{schema_19::legacy_workspace, schema_20::populate, *};
use amazon_ops::{tasks, workflow, Actor};

/// 把 schema 19 的旧库按已发布的两级迁移升到 v0.2.0 的 schema 21。
pub(super) fn upgrade_to_released(root: &TempData) {
    let mut db = Connection::open(root.0.join(DATABASE)).unwrap();
    let tx = db.transaction().unwrap();
    amazon_ops::migrate_uids(&tx).unwrap();
    amazon_ops::migrate_usage_runs(&tx).unwrap();
    tx.pragma_update(None, "user_version", 21).unwrap();
    tx.commit().unwrap();
}

fn count(db: &Connection, sql: &str) -> i64 {
    db.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn workflow_migration_is_atomic_and_keeps_selection_tasks() {
    let _serial = gate_serial();
    let root = legacy_workspace(19);
    populate(&root, 19);
    upgrade_to_released(&root);
    let path = root.0.join(DATABASE);
    let archives = root.0.join(backup::SAFETY_BACKUPS);
    let db = Connection::open(&path).unwrap();
    // 占用最后创建的表名：此时 ops_tasks 已经重建，失败必须连同它一起回滚。
    db.execute_batch("CREATE TABLE ops_task_origins(blocker TEXT);")
        .unwrap();
    let before = fs::read(&path).unwrap();
    let error = initialize(root.0.clone()).err().unwrap();
    assert!(
        error.contains("重试") && !error.contains("ops_task_origins"),
        "{error}"
    );
    assert!(fs::read(&path).unwrap() == before, "升级失败改动了原库");
    assert_eq!(count(&db, "PRAGMA user_version"), 21);
    assert!(folder_listing(&archives).is_empty());

    db.execute_batch("DROP TABLE ops_task_origins;").unwrap();
    let original = root.0.join("original.sqlite3");
    fs::copy(&path, &original).unwrap();
    db.execute("ATTACH DATABASE ?1 AS old", [original.to_str().unwrap()])
        .unwrap();
    let tables: Vec<String> = db
        .prepare("SELECT name FROM old.sqlite_schema WHERE type='table' AND name GLOB 'ops_*'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let old_card = tasks::board(&Connection::open(&original).unwrap())
        .unwrap()
        .remove(0);
    for _ in 0..2 {
        assert_eq!(
            initialize(root.0.clone()).unwrap().schema_version,
            SCHEMA_VERSION
        );
        for table in &tables {
            let fields = db
                .prepare(&format!("SELECT * FROM old.{table}"))
                .unwrap()
                .column_names()
                .join(",");
            let lost = format!(
                "SELECT count(*) FROM (SELECT {fields} FROM old.{table}
                 EXCEPT SELECT {fields} FROM main.{table})"
            );
            assert_eq!(count(&db, &lost), 0, "{table}");
            let added = format!(
                "SELECT (SELECT count(*) FROM main.{table}) - (SELECT count(*) FROM old.{table})"
            );
            assert_eq!(count(&db, &added), 0, "{table}");
        }
        assert_eq!(tasks::board(&db).unwrap(), std::slice::from_ref(&old_card));
        assert_eq!(tasks::list_runs(&db, &old_card.task.id).unwrap().len(), 1);
    }

    // 只有成功的那次升级留下备份；它仍是 schema 21，恢复时再走同一级迁移。
    let archive = archives.join(folder_listing(&archives).remove(0));
    assert_eq!(folder_listing(&archives).len(), 1);
    let target = TempData::new();
    initialize(target.0.clone()).unwrap();
    let runtime = restore::RestoreRuntime::default();
    let prepared = runtime.prepare_restore(&target.0, &archive).unwrap();
    assert_eq!(prepared.backup.schema_version, 21);
    assert_eq!(prepared.target_schema_version, SCHEMA_VERSION);
    runtime.confirm_restore(&target.0, &prepared.token).unwrap();
    let restored = open(target.0.clone()).unwrap();
    assert_eq!(tasks::board(&restored).unwrap(), [old_card]);
}

#[test]
fn rebuilding_tasks_never_reissues_an_id() {
    for keep_rows in [true, false] {
        let root = legacy_workspace(19);
        if keep_rows {
            populate(&root, 19);
        }
        upgrade_to_released(&root);
        // 最大编号的任务已删除，编号仍算发出过。
        Connection::open(root.0.join(DATABASE))
            .unwrap()
            .execute_batch(
                "INSERT INTO ops_tasks(id,uid,module,title,input,status,updated_by,updated_at)
                 VALUES(500,'gone','selection','x','{}','pending','human:local','t');
                 DELETE FROM ops_tasks WHERE id = 500;",
            )
            .unwrap();
        let db = open(root.0.clone()).unwrap();
        let insert = |module: &str| {
            db.execute(
                "INSERT INTO ops_tasks(uid,module,title,input,status,updated_by,updated_at)
                 VALUES(?1,?1,'x','{}','pending','human:local','t')",
                [module],
            )
        };
        insert("workflow").unwrap();
        assert_eq!(db.last_insert_rowid(), 501, "保留旧任务：{keep_rows}");
        assert!(insert("other").is_err());
    }
}

#[test]
fn workflow_relations_reject_orphans_only_from_their_own_schema() {
    let root = TempData::new();
    let db = open(root.0.clone()).unwrap();
    let event = "INSERT INTO ops_events(uid,team_id,scope_kind,scope_id,source_kind,source_key,
            event_type,object_type,object_id,object_version,rule_version,payload,occurred_at,
            received_at,cause_task_id,updated_by,updated_at)
         VALUES('event','local','store','A','upstreamCompleted','task','task.completed','product',
            'SAMPLE-STYLE-9','1',1,'{}','t','t','task','human:local','t');";
    let origin = "INSERT INTO ops_task_origins(uid,task_id,event_id,team_id,scope_kind,scope_id,
            object_type,object_id,object_version,rule_version,step,updated_by,updated_at)
         VALUES('origin','task','event','local','store','A','product','SAMPLE-STYLE-9','1',1,
            'listing.images','platform','t');";
    let task = "INSERT INTO ops_tasks(uid,module,title,input,status,updated_by,updated_at)
         VALUES('task','workflow','x','{}','pending','platform','t');";
    for (rows, orphaned) in [
        (vec![event], true),
        (vec![event, origin], true),
        (vec![task, origin], true),
        (vec![task, event, origin], false),
    ] {
        let tx = db.unchecked_transaction().unwrap();
        tx.execute_batch(&rows.concat()).unwrap();
        assert_eq!(
            relations::check(&tx, SCHEMA_VERSION).is_err(),
            orphaned,
            "{rows:?}"
        );
        relations::check(&tx, 21).unwrap();
        tx.rollback().unwrap();
    }
}

#[test]
fn startup_resumes_pending_events() {
    let root = TempData::new();
    crate::open_workspace(root.0.clone()).unwrap();
    let db = open(root.0.clone()).unwrap();
    // 事件已落库、任务还没生成时应用退出。
    db.execute_batch(
        "INSERT INTO ops_events(uid,team_id,scope_kind,scope_id,source_kind,source_key,event_type,
            object_type,object_id,object_version,rule_version,payload,occurred_at,received_at,
            updated_by,updated_at)
         VALUES('019401ab-19ef-7249-8223-000000000168','local','launchPool','sample-pool',
            'externalMessage','message-1','supplier.batchReceived','supplierBatch','SAMPLE-BATCH-9',
            '1',1,'{}','2027-01-05T02:00:00.000Z','2027-01-05T02:00:01.000Z','human:local',
            '2027-01-05T02:00:01.000Z');",
    )
    .unwrap();
    crate::open_workspace(root.0.clone()).unwrap();
    let state = || {
        (
            count(
                &db,
                "SELECT count(*) FROM ops_tasks WHERE module='workflow'",
            ),
            count(
                &db,
                "SELECT count(*) FROM ops_events WHERE status='processed'",
            ),
            count(
                &db,
                "SELECT count(*) FROM ops_audit_log
                 WHERE entity IN ('ops_events','ops_tasks','ops_task_origins')",
            ),
        )
    };
    // 审计各一条：任务、任务来源、事件处理完。
    assert_eq!(state(), (1, 1, 3));
    crate::open_workspace(root.0.clone()).unwrap();
    assert_eq!(state(), (1, 1, 3), "再次启动不应重复生成");
}

#[test]
fn concurrent_completions_on_two_connections_create_one_summary() {
    let root = TempData::new();
    initialize(root.0.clone()).unwrap();
    for version in ["1", "2"] {
        let input = workflow::SampleInput {
            sample: workflow::SourceKind::Manual,
            store_id: None,
            object_version: version.into(),
        };
        let tasks = workflow::replay_sample(
            &mut open(root.0.clone()).unwrap(),
            &Actor::local_human(),
            input,
        )
        .unwrap()
        .created;
        let start = std::sync::Barrier::new(tasks.len());
        std::thread::scope(|scope| {
            for id in &tasks {
                scope.spawn(|| {
                    let mut conn = open(root.0.clone()).unwrap();
                    start.wait();
                    let receipt =
                        workflow::complete(&mut conn, &Actor::local_human(), id, 1).unwrap();
                    assert!(!receipt.pending);
                });
            }
        });
        let db = open(root.0.clone()).unwrap();
        let summary = format!(
            "SELECT count(*) FROM ops_task_origins
             WHERE step='listing.summary' AND object_version='{version}'"
        );
        assert_eq!(count(&db, &summary), 1);
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM ops_events WHERE status='pending'"
            ),
            0
        );
    }
}

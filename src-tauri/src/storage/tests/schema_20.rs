use super::schema_19::legacy_workspace;
use super::*;

#[test]
fn refusing_newer_databases_does_not_checkpoint_pending_wal_frames() {
    for (name, future) in [
        (DATABASE, SCHEMA_VERSION + 1),
        (
            "agent-access.sqlite3",
            crate::agents::store::SCHEMA_VERSION + 1,
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(name);
        let wal = root.path().join(format!("{name}-wal"));
        let db = Connection::open(&path).unwrap();
        db.pragma_update(None, "journal_mode", "WAL").unwrap();
        db.set_db_config(SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
            .unwrap();
        db.execute_batch(
            "CREATE TABLE future_data(value TEXT); INSERT INTO future_data VALUES ('keep');",
        )
        .unwrap();
        db.pragma_update(None, "user_version", future).unwrap();
        drop(db);
        let before = fs::read(&path).unwrap();
        let frames = fs::read(&wal).unwrap();
        assert!(!frames.is_empty());
        let error = if name == DATABASE {
            initialize(root.path().into()).err().unwrap()
        } else {
            crate::agents::store::open(root.path()).unwrap_err()
        };
        assert!(error.contains("更新版本"), "{error}");
        assert!(fs::read(path).unwrap() == before, "{name} changed");
        assert!(fs::read(wal).unwrap() == frames, "{name} WAL changed");
    }
}

#[test]
fn negative_schema_cannot_be_treated_as_a_current_workspace() {
    let root = legacy_workspace(19);
    let path = root.0.join(DATABASE);
    Connection::open(&path)
        .unwrap()
        .pragma_update(None, "user_version", -1)
        .unwrap();
    let before = fs::read(&path).unwrap();
    assert!(initialize(root.0.clone()).is_err());
    assert!(fs::read(path).unwrap() == before);
}

#[test]
fn ops_keys_are_local_and_all_uuid_relations_have_indexes() {
    let root = legacy_workspace(19);
    let db = open(root.0.clone()).unwrap();
    let mut stmt = db
        .prepare(
            "SELECT name, instr(sql,'AUTOINCREMENT')>0 FROM sqlite_schema
        WHERE type='table' AND name GLOB 'ops_*'",
        )
        .unwrap();
    let mut rows = stmt.query([]).unwrap();
    let mut checked = 0;
    while let Some(row) = rows.next().unwrap() {
        let table: String = row.get(0).unwrap();
        assert!(row.get::<_, bool>(1).unwrap(), "{table}");
        let unique = if table == "ops_params" {
            "uid,version"
        } else {
            "uid"
        };
        let valid = db.query_row(r#"SELECT
            EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name='id' AND pk=1 AND type='INTEGER')
            AND EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name='uid' AND type='TEXT' AND "notnull")
            AND NOT EXISTS(SELECT 1 FROM pragma_foreign_key_list(?1))
            AND EXISTS(SELECT 1 FROM pragma_index_list(?1) i WHERE i."unique" AND NOT i.partial
              AND (SELECT group_concat(name,',' ORDER BY seqno) FROM pragma_index_info(i.name))=?2)"#,
            [table.as_str(), unique], |r| r.get::<_,bool>(0)).unwrap();
        assert!(valid, "{table}");
        checked += 1;
    }
    assert_eq!(checked, 24);
    // 按名称找出全部关联列，漏登记时失败。以下各列不指向固定的一张表，不登记：
    // 审计可指向任一张表。事件和任务来源的团队、归属和对象是不透明编号，团队在 #71 之前
    // 固定为 local，归属和对象按 scope_kind、object_type 解释，不检查编号是否存在。
    let opaque = [
        "ops_audit_log.entity_id",
        "ops_events.team_id",
        "ops_events.scope_id",
        "ops_events.object_id",
        "ops_task_origins.team_id",
        "ops_task_origins.scope_id",
        "ops_task_origins.object_id",
    ];
    let registered: Vec<_> = relations::for_version(SCHEMA_VERSION)
        .map(|(table, column, _, _)| format!("{table}.{column}"))
        .collect();
    let mut columns = db
        .prepare(
            "SELECT t.name || '.' || c.name FROM sqlite_schema t, pragma_table_info(t.name) c
             WHERE t.type='table' AND t.name GLOB 'ops_*'
               AND (c.name GLOB '*_id' OR c.name GLOB '*_uid')",
        )
        .unwrap();
    for column in columns.query_map([], |r| r.get::<_, String>(0)).unwrap() {
        let column = column.unwrap();
        assert!(
            opaque.contains(&column.as_str()) || registered.contains(&column),
            "{column}"
        );
    }
    for (table, column, _, key) in relations::for_version(SCHEMA_VERSION) {
        if table.starts_with("ops_") {
            assert_eq!(key, "uid");
            assert!(
                db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM pragma_index_list(?1) i
                JOIN pragma_index_info(i.name) c WHERE i.partial=0 AND c.seqno=0 AND c.name=?2)",
                    [table, column],
                    |r| r.get::<_, bool>(0)
                )
                .unwrap(),
                "{table}.{column}"
            );
        }
    }
}

#[test]
fn failed_ops_rebuild_is_atomic_and_retryable() {
    let root = legacy_workspace(19);
    let path = root.0.join(DATABASE);
    let db = Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE ops_audit_log_v20(blocker TEXT);")
        .unwrap();
    let before = fs::read(&path).unwrap();
    let message = initialize(root.0.clone())
        .err()
        .expect("late migration conflict");
    assert!(message.contains("重试") && !message.contains("ops_audit_log_v20"));
    assert_eq!(fs::read(&path).unwrap(), before);
    db.execute_batch("DROP TABLE ops_audit_log_v20;").unwrap();
    initialize(root.0.clone()).unwrap();
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        SCHEMA_VERSION
    );
}

pub(super) fn populate(root: &TempData, version: i64) {
    let db = Connection::open(root.0.join(DATABASE)).unwrap();
    db.execute_batch(include_str!("../fixtures/ops_v15.sql"))
        .unwrap();
    if version >= 16 {
        db.execute_batch("UPDATE ops_tasks SET agent='Agent',hold='paused',hold_note='保留';")
            .unwrap();
    }
    if version >= 17 {
        // 发布一份真实的多参数报价，再按旧列名装入旧库。原件、参数及其 JSON 引用一起校验。
        let source = TempData::new();
        initialize(source.0.clone()).unwrap();
        backup::tests::seed_confirmed_rate(&source.0);
        db.execute(
            "ATTACH DATABASE ?1 AS published",
            [source.0.join(DATABASE).to_str().unwrap()],
        )
        .unwrap();
        db.execute_batch(
            "INSERT INTO ops_rate_owner SELECT * FROM published.ops_rate_owner;
             INSERT INTO ops_rate_sources SELECT * FROM published.ops_rate_sources;
             INSERT INTO ops_rate_entries SELECT * FROM published.ops_rate_entries;
             INSERT INTO ops_params
             SELECT uid,version,table_name,param_key,value_kind,value,effective_from,effective_to,
                    status,document,entered_by,confirmed_by,confirmed_at,updated_by,updated_at,deleted
             FROM published.ops_params WHERE table_name='fba_fulfillment_fee';
             DETACH DATABASE published;",
        )
        .unwrap();
    }
    if version >= 18 {
        db.execute_batch(
            "INSERT INTO ops_candidate_checks(local_id,id,candidate_id,code,passed,reason,updated_by,updated_at)
             SELECT 31,'019401ab-19ef-7249-8223-000000000022',id,'niche',1,'test',updated_by,updated_at FROM ops_candidates;
             INSERT INTO ops_candidate_risks(local_id,id,candidate_id,code,evidence_id,suggestion_id,updated_by,updated_at)
             SELECT 47,'019401ab-19ef-7249-8223-000000000023',c.id,'test',e.id,s.id,c.updated_by,c.updated_at
             FROM ops_candidates c,ops_evidence e,ops_suggestions s;
             INSERT INTO ops_rule_overrides(local_id,id,candidate_id,rule,reason,released,updated_by,updated_at,deleted)
             SELECT 52,'019401ab-19ef-7249-8223-000000000024',candidate_id,'risk','test',json_object('risks',json_array(id)),updated_by,updated_at,1
             FROM ops_candidate_risks;"
        ).unwrap();
    }
}

fn compare_original_ops(before: &Path, after: &Path, version: i64) {
    let db = Connection::open(after).unwrap();
    db.execute("ATTACH DATABASE ?1 AS old", [before.to_str().unwrap()])
        .unwrap();
    let mut tables = db
        .prepare("SELECT name FROM old.sqlite_schema WHERE type='table' AND name GLOB 'ops_*'")
        .unwrap();
    for table in tables.query_map([], |r| r.get::<_, String>(0)).unwrap() {
        let table = table.unwrap();
        let query = db.prepare(&format!("SELECT * FROM old.{table}")).unwrap();
        let columns = query.column_names();
        let fields = columns
            .iter()
            .map(|&col| match col {
                "local_id" => "id",
                "id" if !table.starts_with("ops_rate_") => "uid",
                _ => col,
            })
            .collect::<Vec<_>>()
            .join(",");
        let lost = format!("SELECT * FROM old.{table} EXCEPT SELECT {fields} FROM main.{table}");
        assert!(
            !db.prepare(&lost).unwrap().exists([]).unwrap(),
            "{version}: {table}"
        );
        let count = format!(
            "SELECT (SELECT count(*) FROM main.{table})-(SELECT count(*) FROM old.{table})"
        );
        let policy = version < 17 && matches!(table.as_str(), "ops_params" | "ops_audit_log");
        assert_eq!(
            db.query_row(&count, [], |r| r.get::<_, i64>(0)).unwrap(),
            i64::from(policy),
            "{version}: {table}"
        );
    }
    assert!(!db.prepare("SELECT name FROM old.sqlite_schema WHERE tbl_name GLOB 'ops_*' AND type IN ('index','trigger') AND sql IS NOT NULL
        EXCEPT SELECT name FROM main.sqlite_schema").unwrap().exists([]).unwrap());
}

#[test]
fn upgrades_and_restores_ops_data_from_each_supported_board_era() {
    let _serial = gate_serial();
    for version in 15..=19 {
        let root = legacy_workspace(version);
        populate(&root, version);
        let path = root.0.join(DATABASE);
        let original = root.0.join("original.sqlite3");
        fs::copy(&path, &original).unwrap();
        for _ in 0..2 {
            assert_eq!(
                initialize(root.0.clone()).unwrap().schema_version,
                SCHEMA_VERSION
            );
            compare_original_ops(&original, &path, version);
        }
        let directory = root.0.join(backup::SAFETY_BACKUPS);
        let archives = folder_listing(&directory);
        assert_eq!(archives.len(), 1);
        let target = TempData::new();
        initialize(target.0.clone()).unwrap();
        let runtime = restore::RestoreRuntime::default();
        let prepared = runtime
            .prepare_restore(&target.0, &directory.join(&archives[0]))
            .unwrap();
        assert_eq!(prepared.backup.schema_version, version);
        assert_eq!(prepared.target_schema_version, SCHEMA_VERSION);
        runtime.confirm_restore(&target.0, &prepared.token).unwrap();
        compare_original_ops(&original, &target.0.join(DATABASE), version);
    }
}

#[test]
fn board_sources_and_tool_queries_still_use_business_ids_after_upgrade() {
    use amazon_ops::{audit, candidates, evidence, params, suggestions, tasks, tools};
    use serde_json::json;
    let root = legacy_workspace(19);
    populate(&root, 19);
    let mut db = open(root.0.clone()).unwrap();
    let task = "019401ab-19ef-7249-8223-000000000011";
    let candidate = "019401ab-19ef-7249-8223-000000000016";
    let evidence = "019401ab-19ef-7249-8223-000000000013";
    let calculation = "019401ab-19ef-7249-8223-000000000017";
    let card = tasks::board(&db).unwrap().remove(0);
    assert_eq!(card.task.id, task);
    assert_eq!(card.candidates, 1);
    assert_eq!(tasks::list_runs(&db, task).unwrap()[0].task_id, task);
    assert_eq!(candidates::list(&db, task).unwrap()[0].id, candidate);
    assert_eq!(evidence::get(&db, evidence).unwrap().response, "{}");
    let source = params::get_calculation(&db, calculation).unwrap();
    assert_eq!(
        source.param_refs[0]["id"],
        "019401ab-19ef-7249-8223-000000000015"
    );
    assert_eq!(source.param_refs[0]["version"], 1);
    let suggestion = suggestions::list(&db).unwrap().remove(0);
    assert_eq!(suggestion.basis.evidence, [evidence]);
    assert_eq!(suggestion.basis.calculations, [calculation]);
    assert_eq!(audit::list(&db).unwrap()[0].entity_id, suggestion.id);
    let query = tools::TOOLS
        .iter()
        .find(|d| d.name == "data_query")
        .unwrap();
    let caller = tools::Caller {
        id: "test".into(),
        unique_name: None,
        can_submit: false,
    };
    let mut item = |kind: &str| {
        query
            .call(
                &mut db,
                &caller,
                json!({"kind":kind,"scope":{"taskId":task,"candidateId":candidate}}),
            )
            .unwrap()["items"][0]
            .clone()
    };
    assert_eq!(item("snapshots")["candidateId"], candidate);
    assert_eq!(item("evidence")["evidenceId"], evidence);
    assert_eq!(item("usage")["evidenceId"], evidence);
    assert_eq!(item("costs")["calculationId"], calculation);
    assert_eq!(item("reports")["draftId"], suggestion.id);
}

#[test]
fn usage_run_migration_preserves_unattributed_rows_and_rolls_back_on_failure() {
    let _serial = gate_serial();
    let root = legacy_workspace(19);
    populate(&root, 19);
    let path = root.0.join(DATABASE);
    let mut db = Connection::open(&path).unwrap();
    let tx = db.transaction().unwrap();
    amazon_ops::migrate_uids(&tx).unwrap();
    tx.pragma_update(None, "user_version", 20).unwrap();
    tx.commit().unwrap();
    let before: String = db
        .query_row("SELECT uid FROM ops_usage LIMIT 1", [], |r| r.get(0))
        .unwrap();
    db.execute_batch("CREATE INDEX ops_usage_run_idx ON ops_usage(used_by)")
        .unwrap();
    assert!(initialize(root.0.clone()).is_err());
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        20
    );
    assert!(db.prepare("SELECT run_id FROM ops_usage").is_err());
    db.execute_batch("DROP INDEX ops_usage_run_idx;").unwrap();
    drop(db);
    for _ in 0..2 {
        let db = open(root.0.clone()).unwrap();
        assert_eq!(
            db.query_row(
                "SELECT uid FROM ops_usage WHERE run_id IS NULL LIMIT 1",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
            before
        );
    }
    let db = open(root.0.clone()).unwrap();
    db.execute("UPDATE ops_usage SET run_id='missing'", [])
        .unwrap();
    assert!(relations::check(&db, SCHEMA_VERSION).is_err());
    assert!(relations::check(&db, 20).is_ok());
}

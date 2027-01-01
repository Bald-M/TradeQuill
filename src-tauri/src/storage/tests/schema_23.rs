use super::{
    schema_19::{assert_preserved, legacy_workspace},
    schema_20::populate,
    *,
};
use amazon_ops::{products, tasks::ExceptionKind, workflow, Actor};
use serde_json::{from_value, json};

/// v0.2.0 发布的 schema 21：先按旧列名装入样例，再走已发布的两级迁移。
pub(super) fn released_workspace() -> TempData {
    let root = legacy_workspace(19);
    populate(&root, 19);
    super::workflow::upgrade_to_released(&root);
    root
}

/// 已升级到 schema 22 的库：在 v0.2.0 的库上执行 #168 的迁移，再用业务函数写入流程数据。
/// 有一条已汇总的流程、一个失败的任务，以及一个已保存但还没生成任务的事件。
fn workflow_workspace() -> TempData {
    let root = released_workspace();
    let mut db = Connection::open(root.0.join(DATABASE)).unwrap();
    let tx = db.transaction().unwrap();
    amazon_ops::migrate_workflow(&tx).unwrap();
    tx.pragma_update(None, "user_version", 22).unwrap();
    tx.commit().unwrap();
    assert_eq!(replay(&mut db, "upstreamCompleted").created.len(), 3);
    let failed = &replay(&mut db, "manual").created[0];
    let (human, kind) = (Actor::local_human(), ExceptionKind::DataMissing);
    workflow::fail(&mut db, &human, failed, 1, kind, "缺少白底主图").unwrap();
    db.execute_batch(
        "CREATE TEMP TRIGGER stop BEFORE INSERT ON ops_task_origins
         BEGIN SELECT RAISE(ABORT, 'stop'); END;",
    )
    .unwrap();
    assert!(replay(&mut db, "schedule").pending);
    root
}

/// 已升级到 schema 23 的库：在上面的库上执行 #170 的迁移，再建好商品档案。返回店铺编号。
pub(super) fn archive_workspace() -> (TempData, String) {
    let root = workflow_workspace();
    let mut db = Connection::open(root.0.join(DATABASE)).unwrap();
    let tx = db.transaction().unwrap();
    amazon_ops::migrate_products(&tx).unwrap();
    tx.pragma_update(None, "user_version", 23).unwrap();
    tx.commit().unwrap();
    let store = write_archive(&mut db);
    (root, store)
}

fn replay(db: &mut Connection, sample: &str) -> workflow::Receipt {
    let input = from_value(json!({ "sample": sample, "objectVersion": "1" })).unwrap();
    workflow::replay_sample(db, &Actor::local_human(), input).unwrap()
}

pub(super) fn save_archive(root: &TempData) -> String {
    write_archive(&mut open(root.0.clone()).unwrap())
}

/// 建一个款式和子款，各关联一条厂家款号和店铺 SKU，再补录 ASIN。返回店铺编号。
fn write_archive(db: &mut Connection) -> String {
    let human = Actor::local_human();
    let today = "2026-12-12".parse().unwrap();
    let mut owner = |kind: &str, name: &str| {
        let input = json!({ "kind": kind, "name": name });
        products::save_owner(db, &human, from_value(input).unwrap())
            .unwrap()
            .id
    };
    let store = owner("store", "示例一店");
    let factory = owner("factory", "示例厂甲");
    let input = json!({ "code": "SAMPLE-A", "name": "样品", "notes": "" });
    let style = products::save_style(db, &human, from_value(input).unwrap()).unwrap();
    let input = json!({ "styleId": style.id, "code": "SAMPLE-A-RED",
        "attributes": [{ "name": "颜色", "value": "红" }] });
    let variant = products::save_variant(db, &human, from_value(input).unwrap()).unwrap();
    let mut bind = |code: serde_json::Value| {
        let input = json!({ "variantId": variant.id, "code": code,
            "effectiveFrom": "2026-03-01", "source": "合成样例" });
        products::bind_code(db, &human, from_value(input).unwrap(), today).unwrap()
    };
    bind(json!({ "kind": "factory", "factoryId": factory, "articleNo": "F-100", "spec": "红" }));
    let old = bind(json!({ "kind": "storeSku", "storeId": store, "sku": "SAMPLE-1" }));
    let input = json!({
        "revision": old, "variantId": variant.id, "reason": "补录 ASIN", "source": "合成样例",
        "effectiveFrom": "2026-04-01",
        "code": { "kind": "storeSku", "storeId": store, "sku": "SAMPLE-1", "asin": "B0TEST0001" },
    });
    products::correct_code(db, &human, from_value(input).unwrap(), today).unwrap();
    store
}

/// before 里的每张运营表，在 after 里逐行逐列相同。
pub(super) fn assert_ops_unchanged(before: &Path, after: &Path) {
    let db = Connection::open(after).unwrap();
    db.execute("ATTACH DATABASE ?1 AS old", [before.to_str().unwrap()])
        .unwrap();
    let mut tables = db
        .prepare("SELECT name FROM old.sqlite_schema WHERE type='table' AND name GLOB 'ops_*'")
        .unwrap();
    for table in tables.query_map([], |r| r.get::<_, String>(0)).unwrap() {
        let table = table.unwrap();
        for (left, right) in [("old", "main"), ("main", "old")] {
            let sql = format!("SELECT * FROM {left}.{table} EXCEPT SELECT * FROM {right}.{table}");
            assert!(!db.prepare(&sql).unwrap().exists([]).unwrap(), "{table}");
        }
    }
}

pub(super) fn user_version(path: &Path) -> i64 {
    Connection::open(path)
        .unwrap()
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

pub(super) fn restored(archive: &Path) -> (TempData, i64) {
    let target = TempData::new();
    initialize(target.0.clone()).unwrap();
    let runtime = restore::RestoreRuntime::default();
    let prepared = runtime.prepare_restore(&target.0, archive).unwrap();
    assert_eq!(prepared.target_schema_version, SCHEMA_VERSION);
    let version = prepared.backup.schema_version;
    runtime.confirm_restore(&target.0, &prepared.token).unwrap();
    (target, version)
}

/// 从 `version` 升级：失败时退回原来的版本，重试成功后旧数据不变，升级前的备份可以恢复。
/// `last` 是某一级最后建的表。先占用它的名字，这一级的其他表建好后才失败，
/// 这次升级里更早的各级也要一起撤销。
pub(super) fn upgrade(root: TempData, version: i64, last: &str) -> TempData {
    let path = root.0.join(DATABASE);
    let safety = root.0.join(backup::SAFETY_BACKUPS);
    let db = Connection::open(&path).unwrap();
    db.execute_batch(&format!("CREATE TABLE {last}(blocker TEXT);"))
        .unwrap();
    let before = fs::read(&path).unwrap();
    let message = initialize(root.0.clone()).err().unwrap();
    assert!(
        message.contains("重试") && !message.contains(last),
        "{message}"
    );
    assert!(fs::read(&path).unwrap() == before);
    assert_eq!(user_version(&path), version);
    assert!(!safety.exists() || folder_listing(&safety).is_empty());

    db.execute_batch(&format!("DROP TABLE {last};")).unwrap();
    drop(db);
    let original = root.0.join("original.sqlite3");
    fs::copy(&path, &original).unwrap();
    for _ in 0..2 {
        let status = initialize(root.0.clone()).unwrap();
        assert_eq!(status.schema_version, SCHEMA_VERSION);
        assert_eq!(user_version(&path), SCHEMA_VERSION);
        assert_preserved(&original, &path);
        assert_ops_unchanged(&original, &path);
    }

    // 升级前自动备份一次，恢复后重新升级，数据不变。待确认的导入预览不进备份。
    let archives = folder_listing(&safety);
    assert_eq!(archives.len(), 1);
    let (target, archived) = restored(&safety.join(&archives[0]));
    assert_eq!(archived, version);
    Connection::open(&original)
        .unwrap()
        .execute_batch("DELETE FROM knowledge_import_previews;")
        .unwrap();
    assert_preserved(&original, &target.0.join(DATABASE));
    assert_ops_unchanged(&original, &target.0.join(DATABASE));
    target
}

#[test]
fn product_tables_are_added_atomically_and_existing_data_is_kept() {
    let _serial = gate_serial();
    save_archive(&upgrade(released_workspace(), 21, "ops_store_skus"));
}

pub(super) fn flows(root: &TempData) -> serde_json::Value {
    let db = Connection::open(root.0.join(DATABASE)).unwrap();
    json!(workflow::flows(&db, 1).unwrap())
}

#[test]
fn workflow_data_is_kept_and_continues_after_product_tables_are_added() {
    let _serial = gate_serial();
    let root = workflow_workspace();
    let before = flows(&root);
    assert_eq!(before["pendingEvents"], 1);
    let target = upgrade(root, 22, "ops_store_skus");
    save_archive(&target);
    assert_eq!(flows(&target), before);
    // 升级前没处理完的事件接着处理。
    let recovery = workflow::recover(&mut open(target.0.clone()).unwrap()).unwrap();
    assert_eq!((recovery.processed, recovery.remaining), (1, 0));
    assert_eq!(flows(&target)["pendingEvents"], 0);
}

/// 全新安装、从 v0.2.0 和从 schema 22、23、24 升级，运营表、对话表、索引和触发器都相同。
#[test]
fn every_starting_point_reaches_the_same_ops_schema() {
    let schema = |root: TempData| -> Vec<(String, String, Option<String>)> {
        let db = open(root.0.clone()).unwrap();
        let mut objects = db
            .prepare(
                "SELECT type, name, sql FROM sqlite_schema
                 WHERE tbl_name GLOB 'ops_*' OR tbl_name GLOB 'chat_*' ORDER BY type, name",
            )
            .unwrap();
        let rows = objects.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)));
        rows.unwrap().map(Result::unwrap).collect()
    };
    let installed = schema(TempData::new());
    assert_eq!(schema(released_workspace()), installed);
    assert_eq!(schema(workflow_workspace()), installed);
    assert_eq!(schema(archive_workspace().0), installed);
    assert_eq!(schema(super::conversations::chat_workspace().0), installed);
}

#[test]
fn product_mappings_survive_restart_backup_and_restore() {
    let _serial = gate_serial();
    let root = TempData::new();
    let store = save_archive(&root);
    replay(&mut open(root.0.clone()).unwrap(), "upstreamCompleted");
    let path = root.0.join(DATABASE);
    let original = root.0.join("original.sqlite3");
    fs::copy(&path, &original).unwrap();
    let asin = |root: &TempData, day: &str| {
        let db = open(root.0.clone()).unwrap();
        let day = day.parse().unwrap();
        let row = products::resolve_store_sku(&db, &store, "SAMPLE-1", day).unwrap();
        serde_json::to_value(row.unwrap()).unwrap()["code"]["asin"].clone()
    };
    let files = TempData::new();
    fs::create_dir_all(&files.0).unwrap();
    let archive = files.0.join("products.tqbackup");
    backup::create_backup(&root.0, &archive).unwrap();
    let (target, version) = restored(&archive);
    assert_eq!(version, SCHEMA_VERSION);
    for root in [&root, &target] {
        // 每次 open 都会重新走一遍启动检查。
        assert_eq!(asin(root, "2026-03-31"), json!(null));
        assert_eq!(asin(root, "2026-04-01"), "B0TEST0001");
        assert_ops_unchanged(&original, &root.0.join(DATABASE));
    }

    // 更高版本的库拒绝打开，文件不变。
    Connection::open(&path)
        .unwrap()
        .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .unwrap();
    let before = fs::read(&path).unwrap();
    let message = initialize(root.0.clone()).err().unwrap();
    assert!(message.contains("更新版本"), "{message}");
    assert!(fs::read(&path).unwrap() == before);
}

#[test]
fn product_orphans_are_rejected_from_schema_23() {
    let root = TempData::new();
    save_archive(&root);
    let mut db = open(root.0.clone()).unwrap();
    relations::check(&db, SCHEMA_VERSION).unwrap();
    for (table, column, _, _) in amazon_ops::PRODUCT_RELATIONS {
        let tx = db.transaction().unwrap();
        let changed = tx
            .execute(&format!("UPDATE {table} SET {column} = 'missing'"), [])
            .unwrap();
        assert!(changed > 0, "{table}");
        let error = relations::check(&tx, 23).unwrap_err();
        assert_eq!(
            error.to_string(),
            "数据库存在无效的关联记录。",
            "{table}.{column}"
        );
        relations::check(&tx, 22).unwrap();
    }
}

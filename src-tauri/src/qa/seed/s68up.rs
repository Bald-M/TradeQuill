//! s68up：v0.2.0 的旧库，schema 21，各业务都有合成数据，另有一个写完分析、等待评审的选品任务。
//!
//! 建库步骤与 storage/tests/reports.rs 的 released_workspace 相同，它只在单元测试里可用。

use super::{
    super::{logged, snapshot, StepError, DATABASES},
    s68::{agent, item, text, Lab},
};
use crate::{
    ai, catalog, leads,
    storage::{backup, SCHEMA_VERSION},
};
use amazon_ops::{
    rates,
    tasks::{self, Stage},
    Actor,
};
use rusqlite::{Connection, OpenFlags};
use serde_json::json;
use std::{
    error::Error,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    time::Duration,
};

type Outcome<T> = Result<T, Box<dyn Error>>;

/// 迁移里最后建的一张表。名字先被占用时，前面几张建好后才失败。
const BLOCKER: &str = "ops_finalizations";

pub(super) fn run(step: &str, dir: &Path) -> Result<Option<String>, StepError> {
    perform(step, dir).map_err(logged("QA_SEED", "旧库准备失败。"))
}

fn perform(step: &str, dir: &Path) -> Outcome<Option<String>> {
    let path = dir.join(DATABASES[0]);
    let keep = |name: &str| fs::copy(&path, snapshot::kept(dir, name));
    match step {
        // 建旧库，再占用一个表名，让第一次升级中途失败。
        "old" => {
            write(&path, dir)?;
            keep("old")?;
            execute(&path, &format!("CREATE TABLE {BLOCKER}(blocker TEXT);"))?;
            keep("blocked")?;
        }
        "unblock" => execute(&path, &format!("DROP TABLE {BLOCKER};"))?,
        // 比当前应用高一级的库。
        "newer" => {
            // 应用启动之前有几份安全备份，启动后不能多出来。
            fs::write(dir.join("s68up-kept"), archives(dir)?.len().to_string())?;
            let version = SCHEMA_VERSION + 1;
            execute(&path, &format!("PRAGMA user_version = {version};"))?;
            keep("newer")?;
        }
        // 把升级前备份放到代替文件对话框的位置，供恢复时选中。
        "choose" => {
            let target = super::super::chosen().map_err(|error| format!("{error:?}"))?;
            let archives = archives(dir)?;
            fs::copy(archives.first().ok_or("没有升级前备份。")?, target)?;
        }
        "kept" => return Ok(Some(fs::read_to_string(dir.join("s68up-kept"))?)),
        "backups" => return backups(dir).map(Some),
        "missing" => return missing(dir).map(Some),
        "schema" => return Ok(Some(SCHEMA_VERSION.to_string())),
        _ => return Err("没有这个步骤。".into()),
    }
    Ok(None)
}

fn execute(path: &Path, sql: &str) -> Outcome<()> {
    Ok(Connection::open(path)?.execute_batch(sql)?)
}

/// 安全备份目录里的文件，按文件名排序。
fn archives(dir: &Path) -> Outcome<Vec<PathBuf>> {
    let folder = dir.join("safety-backups");
    let mut paths = Vec::new();
    if folder.is_dir() {
        for entry in fs::read_dir(folder)? {
            paths.push(entry?.path());
        }
    }
    paths.sort();
    Ok(paths)
}

/// 每份安全备份：文件名、清单里的版本，以及内容和旧库的差别。
fn backups(dir: &Path) -> Outcome<String> {
    let mut found = Vec::new();
    for path in archives(dir)? {
        let manifest = backup::verify_archive(&path)?;
        let copy = snapshot::kept(dir, "backup");
        let mut archive = zip::ZipArchive::new(File::open(&path)?)?;
        io::copy(
            &mut archive.by_name(&format!("data/{}", DATABASES[0]))?,
            &mut File::create(&copy)?,
        )?;
        let content = snapshot::compare(&snapshot::kept(dir, "old"), &copy)
            .map_err(|error| format!("{error:?}"))?;
        found.push(json!({
            "name": path.file_name().unwrap_or_default().to_string_lossy(),
            "schemaVersion": manifest.schema_version,
            "content": content,
        }));
    }
    Ok(json!(found).to_string())
}

/// 旧库里哪些表少了行、少了列，或有哪一格变了。新增的列不算，其他升级重建过的表也能逐列比较。
fn missing(dir: &Path) -> Outcome<String> {
    let db = Connection::open_with_flags(dir.join(DATABASES[0]), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(Duration::from_secs(5))?;
    let old = snapshot::kept(dir, "old");
    db.execute("ATTACH DATABASE ?1 AS kept", [old.to_string_lossy()])?;
    let tables: Vec<String> = db
        .prepare(
            "SELECT name FROM kept.sqlite_schema
             WHERE type = 'table' AND name NOT GLOB 'sqlite_*' ORDER BY name",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut missing = Vec::new();
    for table in tables {
        let (columns, whole): (String, bool) = db.query_row(
            "SELECT group_concat('quote(\"' || name || '\")'),
                 min(name IN (SELECT name FROM pragma_table_info(?1, 'main')))
             FROM pragma_table_info(?1, 'kept')",
            [&table],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let gone = format!(
            "SELECT {columns} FROM kept.\"{table}\" EXCEPT SELECT {columns} FROM main.\"{table}\""
        );
        if !whole || db.prepare(&gone)?.exists([])? {
            missing.push(table);
        }
    }
    Ok(json!(missing).to_string())
}

fn write(path: &Path, dir: &Path) -> Outcome<()> {
    let mut db = Connection::open(path)?;
    let tx = db.transaction()?;
    tx.execute_batch(include_str!("../../storage/fixtures/schema_v2.sql"))?;
    tx.execute_batch(include_str!("../../storage/fixtures/catalog_schema3.sql"))?;
    tx.execute_batch(include_str!("../../storage/commerce/schema.sql"))?;
    catalog::content::migrate(&tx)?;
    catalog::answers::migrate(&tx)?;
    catalog::competitors::migrate(&tx)?;
    leads::migrate(&tx)?;
    leads::evaluation::migrate(&tx)?;
    leads::evaluation::migrate_briefs(&tx)?;
    catalog::competitors::search::migrate(&tx)?;
    amazon_ops::migrate(&tx)?;
    catalog::competitors::pages::migrate(&tx)?;
    leads::migrate_without_search_results(&tx)?;
    catalog::competitors::search::migrate_without_results(&tx)?;
    ai::chat::migrate(&tx)?;
    tx.execute_batch(include_str!("../../storage/fixtures/business_v15.sql"))?;
    amazon_ops::migrate_board(&tx)?;
    amazon_ops::migrate_rates(&tx)?;
    amazon_ops::migrate_shortlist(&tx)?;
    tx.execute_batch(include_str!("../../storage/schema_19.sql"))?;
    // 选品任务到这里还是旧列名，和已发布的升级顺序一致。
    tx.execute_batch(include_str!("../../storage/fixtures/ops_v15.sql"))?;
    tx.execute_batch(
        "UPDATE ops_tasks SET agent='Agent',hold='paused',hold_note='保留';
         INSERT INTO ops_candidate_checks(local_id,id,candidate_id,code,passed,reason,updated_by,updated_at)
         SELECT 31,'019401ab-19ef-7249-8223-000000000022',id,'niche',1,'test',updated_by,updated_at FROM ops_candidates;
         INSERT INTO ops_candidate_risks(local_id,id,candidate_id,code,evidence_id,suggestion_id,updated_by,updated_at)
         SELECT 47,'019401ab-19ef-7249-8223-000000000023',c.id,'test',e.id,s.id,c.updated_by,c.updated_at
         FROM ops_candidates c,ops_evidence e,ops_suggestions s;
         INSERT INTO ops_rule_overrides(local_id,id,candidate_id,rule,reason,released,updated_by,updated_at,deleted)
         SELECT 52,'019401ab-19ef-7249-8223-000000000024',candidate_id,'risk','test',json_object('risks',json_array(id)),updated_by,updated_at,1
         FROM ops_candidate_risks;",
    )?;
    amazon_ops::migrate_uids(&tx)?;
    amazon_ops::migrate_usage_runs(&tx)?;
    tx.pragma_update(None, "user_version", 21)?;
    tx.commit()?;
    confirmed_rate(&mut db)?;
    reviewing_task(db, dir)
}

/// 一份已确认的费率，由费率库自己的函数写入。
fn confirmed_rate(db: &mut Connection) -> Outcome<()> {
    struct Owner;
    impl rates::OwnerStore for Owner {
        fn register(&self, _: &str) -> Result<String, String> {
            Ok("synthetic-reference".into())
        }
        fn identity(&self, _: &str) -> Result<Option<String>, String> {
            Ok(Some("synthetic-reference".into()))
        }
    }
    let human = Actor::local_human();
    rates::bind(db, &human, &Owner).map_err(|error| format!("{error:?}"))?;
    // 单独一个配送费组，不和下面任务用的费率重叠。
    let draft = serde_json::from_value(json!({
        "effectiveFrom": "2026-04-01", "effectiveTo": "2026-06-01",
        "detail": { "kind": "fulfillment", "group": "archive", "tier": "standard",
            "period": "both", "bands": [
                { "max_lb": "20", "low_usd": "3.90", "regular_usd": "4", "high_usd": "5" }] },
    }))?;
    let source = rates::Source {
        name: "sample.txt".into(),
        tool: "text".into(),
        content: b"Synthetic 20lb: 3.90, 4, 5".to_vec(),
        mapping: None,
    };
    let entries =
        rates::submit(db, &human, source, vec![draft]).map_err(|error| format!("{error:?}"))?;
    rates::confirm(db, &human, &Owner, &entries[0]).map_err(|error| format!("{error:?}"))?;
    Ok(())
}

/// Agent 已写完六段分析并推进到待评审的任务。v0.2.0 没有报告表，推进时不会生成报告。
fn reviewing_task(db: Connection, dir: &Path) -> Outcome<()> {
    let mut lab = Lab::open(db, dir)?;
    lab.params()?;
    let items = [item(
        "B0TEST0001",
        "示例硅胶烘焙垫",
        "Sample silicone baking mat",
    )];
    lab.build("old", "123:456", 30, &items, Stage::Reporting)?;
    let lease = lab.state["tasks"]["old"]["lease"].clone();
    let (task, run) = (text(&lease["taskId"])?, text(&lease["leaseId"])?);
    let version = tasks::get(&lab.db, &task)?.version;
    tasks::advance(&mut lab.db, &agent(), &task, version, Stage::Reviewing)?;
    tasks::finish_run(&mut lab.db, &agent(), &run, 0, None)?;
    Ok(())
}

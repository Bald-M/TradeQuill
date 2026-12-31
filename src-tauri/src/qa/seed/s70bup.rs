//! s70bup：v0.2.0 的业务库（schema 21），以及加入流程任务和商品档案之后的 schema 23，里面都有对话。
//!
//! 建库步骤与 storage/tests/schema_23.rs 相同，它只在单元测试里可用。

use super::super::{chosen, logged, secrets, snapshot, StepError, DATABASES};
use crate::{
    ai, catalog, leads,
    storage::{backup, SCHEMA_VERSION},
};
use amazon_ops::{products, tasks::ExceptionKind, workflow, Actor};
use rusqlite::{Connection, OpenFlags};
use serde_json::{from_value, json};
use std::{
    error::Error,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    time::Duration,
};

type Outcome<T> = Result<T, Box<dyn Error>>;

/// v0.2.0 的两段对话。它没有记录会话属于哪个客户，第二段的内容是关于客户资料里的 Legacy Buyer。
const CHATS: &str = "
  INSERT INTO chat_sessions(id,title,provider,model,created_at,updated_at) VALUES
    (121,'旧对话 · 价格条款','deepseek','qa-model','2026-12-01T01:00:00Z','2026-12-01T01:02:00Z'),
    (122,'旧对话 · Legacy Buyer','anthropic','qa-model','2026-12-02T01:00:00Z','2026-12-02T01:06:00Z');
  INSERT INTO chat_messages(session_id,role,content,status,provider,model,reported_model,
                            input_tokens,output_tokens,created_at) VALUES
    (121,'user','FOB 报价 15.75 美元，加上 2.30 美元运费是多少？','complete',NULL,NULL,NULL,NULL,NULL,
     '2026-12-01T01:00:00Z'),
    (121,'assistant','合计 18.05 美元。毛利率 32% 是按 2026-12-01 的汇率 7.12 估算的。','complete',
     'deepseek','qa-model','qa-model',321,45,'2026-12-01T01:02:00Z'),
    (122,'user','帮我给 Legacy Buyer（Example Ltd）写一封跟进邮件，报价单 QT-000081-R1。','complete',
     NULL,NULL,NULL,NULL,NULL,'2026-12-02T01:00:00Z'),
    (122,'assistant','Dear Legacy Buyer, the total is 15.75 USD','interrupted',
     'anthropic','qa-model','qa-model',NULL,NULL,'2026-12-02T01:02:00Z'),
    (122,'user','请写完整。','complete',NULL,NULL,NULL,NULL,NULL,'2026-12-02T01:05:00Z'),
    (122,'assistant','Dear Legacy Buyer, the total is 15.75 USD for 3.000 pcs of SYN-71','truncated',
     'anthropic','qa-model','qa-model',456,8192,'2026-12-02T01:06:00Z');
";

pub(super) fn run(step: &str, dir: &Path) -> Result<Option<String>, StepError> {
    perform(step, dir).map_err(logged("QA_SEED", "旧库准备失败。"))
}

fn perform(step: &str, dir: &Path) -> Outcome<Option<String>> {
    let path = dir.join(DATABASES[0]);
    match step {
        "old" => {
            released(&path)?;
            fs::copy(&path, snapshot::kept(dir, "old"))?;
            // 已经启用 AI，格式和 v0.2.0 保存的相同。
            fs::write(
                dir.join("ai-settings.json"),
                r#"{"enabled":true,"provider":"deepseek","model":"qa-model"}"#,
            )?;
            secrets(|items| {
                for provider in ["deepseek", "anthropic"] {
                    let account = format!("com.tradequill.desktop.ai/{provider}");
                    items.insert(account, "qa-synthetic-key".into());
                }
            })?;
        }
        // 换成 schema 23 的库，上一次升级留下的备份也不要了。
        "old23" => {
            for suffix in ["", "-wal", "-shm", "-journal"] {
                let file = dir.join(format!("{}{suffix}", DATABASES[0]));
                if file.is_file() {
                    fs::remove_file(file)?;
                }
            }
            for archive in archives(dir)? {
                fs::remove_file(archive)?;
            }
            released(&path)?;
            combined(&path)?;
            fs::copy(&path, snapshot::kept(dir, "old23"))?;
        }
        // 把升级前备份放到代替文件对话框的位置，供恢复时选中。
        "choose" => {
            let target = chosen().map_err(|error| format!("{error:?}"))?;
            let archives = archives(dir)?;
            fs::copy(archives.first().ok_or("没有升级前备份。")?, target)?;
        }
        "backups" => return backups(dir).map(Some),
        "missing" => return missing(dir, "old").map(Some),
        "missing23" => return missing(dir, "old23").map(Some),
        "schema" => return Ok(Some(SCHEMA_VERSION.to_string())),
        _ => return Err("没有这个步骤。".into()),
    }
    Ok(None)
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

/// 每份安全备份：文件名、清单里的版本，以及内容和升级前的库的差别。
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
        let old = if manifest.schema_version == 23 {
            "old23"
        } else {
            "old"
        };
        let content = snapshot::compare(&snapshot::kept(dir, old), &copy)
            .map_err(|error| format!("{error:?}"))?;
        found.push(json!({
            "name": path.file_name().unwrap_or_default().to_string_lossy(),
            "schemaVersion": manifest.schema_version,
            "content": content,
        }));
    }
    Ok(json!(found).to_string())
}

/// 旧库里哪些表少了行、少了列，或有哪一格变了。新增的列不算，重建过的表也能逐列比较。
/// 没处理完的事件在启动时会接着处理，不比较。
fn missing(dir: &Path, name: &str) -> Outcome<String> {
    let db = Connection::open_with_flags(dir.join(DATABASES[0]), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(Duration::from_secs(5))?;
    let old = snapshot::kept(dir, name);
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
        let settled = match table.as_str() {
            "ops_events" => "WHERE status <> 'pending'",
            _ => "",
        };
        let gone = format!(
            "SELECT {columns} FROM kept.\"{table}\" {settled}
             EXCEPT SELECT {columns} FROM main.\"{table}\""
        );
        if !whole || db.prepare(&gone)?.exists([])? {
            missing.push(table);
        }
    }
    Ok(json!(missing).to_string())
}

/// v0.2.0 发布时的结构，各业务都有合成数据。
fn released(path: &Path) -> Outcome<()> {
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
    tx.execute_batch(CHATS)?;
    amazon_ops::migrate_board(&tx)?;
    amazon_ops::migrate_rates(&tx)?;
    amazon_ops::migrate_shortlist(&tx)?;
    tx.execute_batch(include_str!("../../storage/schema_19.sql"))?;
    // 选品任务到这里还是旧列名，和已发布的升级顺序一致。
    tx.execute_batch(include_str!("../../storage/fixtures/ops_v15.sql"))?;
    amazon_ops::migrate_uids(&tx)?;
    amazon_ops::migrate_usage_runs(&tx)?;
    tx.pragma_update(None, "user_version", 21)?;
    Ok(tx.commit()?)
}

/// 再依次执行流程任务和商品档案的升级，数据由业务函数写入：两条流程、一个失败的任务、
/// 一个已保存但还没生成任务的事件，以及一个有店铺 SKU 的款式。
fn combined(path: &Path) -> Outcome<()> {
    let mut db = Connection::open(path)?;
    let tx = db.transaction()?;
    amazon_ops::migrate_workflow(&tx)?;
    tx.pragma_update(None, "user_version", 22)?;
    tx.commit()?;
    let human = Actor::local_human();
    let mut replay = |sample: &str| -> Outcome<workflow::Receipt> {
        let input = from_value(json!({ "sample": sample, "objectVersion": "1" }))?;
        Ok(workflow::replay_sample(&mut db, &human, input).map_err(|e| format!("{e:?}"))?)
    };
    replay("upstreamCompleted")?;
    let failed = replay("manual")?.created.remove(0);
    let kind = ExceptionKind::DataMissing;
    workflow::fail(&mut db, &human, &failed, 1, kind, "缺少白底主图")
        .map_err(|e| format!("{e:?}"))?;
    db.execute_batch(
        "CREATE TEMP TRIGGER stop BEFORE INSERT ON ops_task_origins
         BEGIN SELECT RAISE(ABORT, 'stop'); END;",
    )?;
    let input = from_value(json!({ "sample": "schedule", "objectVersion": "1" }))?;
    let receipt = workflow::replay_sample(&mut db, &human, input).map_err(|e| format!("{e:?}"))?;
    if !receipt.pending {
        return Err("应当留下一个没处理完的事件。".into());
    }
    db.execute_batch("DROP TRIGGER temp.stop;")?;

    let tx = db.transaction()?;
    amazon_ops::migrate_products(&tx)?;
    tx.pragma_update(None, "user_version", 23)?;
    tx.commit()?;
    archive(&mut db)
}

/// 示例一店的 SKU，挂在款式 SAMPLE-A 的子款 SAMPLE-A-RED 上。
fn archive(db: &mut Connection) -> Outcome<()> {
    let human = Actor::local_human();
    let input = from_value(json!({ "kind": "store", "name": "示例一店" }))?;
    let store = products::save_owner(db, &human, input)
        .map_err(|e| format!("{e:?}"))?
        .id;
    let input = from_value(json!({ "code": "SAMPLE-A", "name": "合成样品", "notes": "" }))?;
    let style = products::save_style(db, &human, input).map_err(|e| format!("{e:?}"))?;
    let input = from_value(json!({ "styleId": style.id, "code": "SAMPLE-A-RED",
        "attributes": [{ "name": "颜色", "value": "红" }] }))?;
    let variant = products::save_variant(db, &human, input).map_err(|e| format!("{e:?}"))?;
    let input = from_value(
        json!({ "variantId": variant.id, "effectiveFrom": "2026-03-01",
        "source": "合成样例",
        "code": { "kind": "storeSku", "storeId": store, "sku": "SAMPLE-1", "asin": "B0TEST0001" } }),
    )?;
    products::bind_code(db, &human, input, "2026-12-12".parse()?).map_err(|e| format!("{e:?}"))?;
    Ok(())
}

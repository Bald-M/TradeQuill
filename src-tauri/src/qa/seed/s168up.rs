//! s168up：v0.2.0 的旧库，schema 21，里面有选品任务和运行记录。
//!
//! 建表顺序与 storage/tests/schema_19.rs 的 legacy_workspace 相同，它只在单元测试里可用。

use super::super::{logged, snapshot, StepError, DATABASES};
use crate::{
    ai, catalog, leads,
    storage::{backup, SCHEMA_VERSION},
};
use amazon_ops::{
    tasks::{self, Action, ExceptionKind, NewTask, Stage, Task, TaskAction},
    Actor,
};
use rusqlite::Connection;
use serde_json::json;
use std::{
    collections::BTreeMap,
    error::Error,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

type Outcome<T> = Result<T, Box<dyn Error>>;

/// 迁移最后创建的表。名字先被占用时，前面几版都已经升完，失败要连它们一起还原。
const BLOCKER: &str = "ops_finalizations";
const SAFETY_BACKUPS: &str = "safety-backups";

pub(super) fn run(step: &str, dir: &Path) -> Result<Option<String>, StepError> {
    perform(step, dir).map_err(logged("QA_SEED", "旧库准备失败。"))
}

fn perform(step: &str, dir: &Path) -> Outcome<Option<String>> {
    let path = dir.join(DATABASES[0]);
    let journal = path.with_extension("sqlite3-journal");
    let keep = |name: &str| fs::copy(&path, snapshot::kept(dir, name));
    match step {
        "old" => {
            write(&path)?;
            keep("old")?;
            fs::write(dir.join("old-board.json"), board(&path)?)?;
        }
        // 换成同一份旧库，再占用一个表名，让升级中途失败。
        "blocked" => {
            fs::copy(snapshot::kept(dir, "old"), &path)?;
            fs::remove_dir_all(dir.join(SAFETY_BACKUPS))?;
            execute(&path, &format!("CREATE TABLE {BLOCKER}(blocker TEXT);"))?;
            keep("blocked")?;
        }
        // 旧版本写到一半被强制结束时的样子：库没有变，旁边留下开头是 0 的日志文件。
        "left" => {
            let db = Connection::open(&path)?;
            db.execute_batch("BEGIN IMMEDIATE; UPDATE ops_tasks SET version = version + 1;")?;
            fs::copy(&journal, dir.join("left"))?;
            db.execute_batch("ROLLBACK;")?;
            drop(db);
            fs::rename(dir.join("left"), &journal)?;
        }
        "unleave" => fs::remove_file(&journal)?,
        "unblock" => execute(&path, &format!("DROP TABLE {BLOCKER};"))?,
        // 比当前应用高一级的库。
        "newer" => {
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
        // 当前应用的结构版本。升级失败和拒绝打开时，界面拿不到它。
        "schema" => return Ok(Some(SCHEMA_VERSION.to_string())),
        "backups" => return backups(dir).map(Some),
        "board" => return Ok(Some(fs::read_to_string(dir.join("old-board.json"))?)),
        "moved" => return moved(dir, &path).map(Some),
        _ => return Err("没有这个步骤。".into()),
    }
    Ok(None)
}

fn execute(path: &Path, sql: &str) -> Outcome<()> {
    Ok(Connection::open(path)?.execute_batch(sql)?)
}

/// 界面读取的看板卡片，和每个选品任务的运行记录。
fn board(path: &Path) -> Outcome<String> {
    let db = Connection::open(path)?;
    let cards = tasks::board(&db)?;
    let runs = cards
        .iter()
        .map(|card| Ok((&card.task.id, tasks::list_runs(&db, &card.task.id)?)))
        .collect::<Result<BTreeMap<_, _>, String>>()?;
    Ok(format!(
        r#"{{"cards":{},"runs":{}}}"#,
        serde_json::to_string(&cards)?,
        serde_json::to_string(&runs)?
    ))
}

/// 升级时表结构变了的三张表，按旧库的列逐行比较：选品任务重建过，两张对话表加了列。
/// 返回两边不一样的行数。
fn moved(dir: &Path, path: &Path) -> Outcome<String> {
    let db = Connection::open(path)?;
    let old = snapshot::kept(dir, "old");
    db.execute("ATTACH DATABASE ?1 AS old", [old.to_string_lossy()])?;
    let mut total = 0;
    for (table, wanted) in [
        ("ops_tasks", "module <> 'workflow'"),
        ("chat_sessions", "true"),
        ("chat_messages", "true"),
    ] {
        let columns: String = db.query_row(
            "SELECT group_concat('quote(\"' || name || '\")') FROM pragma_table_info(?1, 'old')",
            [table],
            |row| row.get(0),
        )?;
        let rows = format!("SELECT {columns}");
        total += db.query_row(
            &format!(
                "SELECT (SELECT count(*) FROM ({rows} FROM old.{table} EXCEPT {rows} FROM main.{table}))
                      + (SELECT count(*) FROM ({rows} FROM main.{table} WHERE {wanted}
                                               EXCEPT {rows} FROM old.{table}))"
            ),
            [],
            |row| row.get::<_, i64>(0),
        )?;
    }
    Ok(total.to_string())
}

/// 安全备份目录里的文件，按文件名排序。
fn archives(dir: &Path) -> Outcome<Vec<PathBuf>> {
    let folder = dir.join(SAFETY_BACKUPS);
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

fn write(path: &Path) -> Outcome<()> {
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
    // 证据、候选、试算等都挂在这个选品任务上，和已发布的升级顺序一致。
    tx.execute_batch(include_str!("../../storage/fixtures/ops_v15.sql"))?;
    amazon_ops::migrate_uids(&tx)?;
    amazon_ops::migrate_usage_runs(&tx)?;
    tx.pragma_update(None, "user_version", 21)?;
    tx.commit()?;
    Ok(selection(&mut db)?)
}

/// 各种状态的选品任务和运行记录，由产品自己的函数写入。
fn selection(db: &mut Connection) -> Result<(), String> {
    let human = Actor::local_human();
    let agent = Actor::Agent("sample-agent".into());

    // 初筛中，先失败一次再成功一次。
    let task = create(
        db,
        "keyword",
        "硅胶烘焙垫",
        Some("示例审核员"),
        Some("示例 Agent"),
    )?;
    let failed = tasks::start_run(db, &agent, &task.id)?;
    let reason = Some("合成的数据源错误".to_owned());
    tasks::finish_run(db, &agent, &failed.id, 2, reason)?;
    let task = tasks::advance(db, &agent, &task.id, task.version, Stage::Screening)?;
    let run = tasks::start_run(db, &agent, &task.id)?;
    tasks::finish_run(db, &agent, &run.id, 5, None)?;

    // 已留：Agent 推进到待评审，由人决定。
    let mut task = create(db, "keyword", "折叠水杯", Some("示例审核员"), None)?;
    let run = tasks::start_run(db, &agent, &task.id)?;
    for stage in [
        Stage::Screening,
        Stage::Shortlisted,
        Stage::Reporting,
        Stage::Reviewing,
    ] {
        task = tasks::advance(db, &agent, &task.id, task.version, stage)?;
    }
    tasks::finish_run(db, &agent, &run.id, 9, None)?;
    tasks::advance(db, &human, &task.id, task.version, Stage::Kept)?;

    // 异常、暂停、取消，还有一个没人领取。
    let task = create(db, "asin", "B0TEST0002", None, Some("示例 Agent"))?;
    let task = tasks::advance(db, &agent, &task.id, task.version, Stage::Screening)?;
    let run = tasks::start_run(db, &agent, &task.id)?;
    let note = Some("合成的次数不足说明".to_owned());
    tasks::finish_run(db, &agent, &run.id, 1, note.clone())?;
    let kind = ExceptionKind::QuotaExhausted;
    tasks::report_exception(db, &agent, &task.id, task.version, kind, note)?;
    let task = create(db, "category", "Kitchen & Dining › Bakeware", None, None)?;
    act(db, task, Action::Pause)?;
    let task = create(db, "keyword", "桌面收纳盒", None, None)?;
    act(db, task, Action::Cancel)?;
    create(db, "keyword", "露营灯", None, None)?;
    Ok(())
}

fn create(
    db: &mut Connection,
    source: &str,
    value: &str,
    assignee: Option<&str>,
    agent: Option<&str>,
) -> Result<Task, String> {
    let input = NewTask {
        module: tasks::Module::Selection,
        title: String::new(),
        input: json!({ "source": source, "value": value }),
        assignee: assignee.map(Into::into),
        agent: agent.map(Into::into),
    };
    tasks::create(db, &Actor::local_human(), input)
}

fn act(db: &mut Connection, task: Task, action: Action) -> Result<Task, String> {
    let input = TaskAction {
        id: task.id,
        version: task.version,
        action,
    };
    tasks::act(db, &Actor::local_human(), input)
}

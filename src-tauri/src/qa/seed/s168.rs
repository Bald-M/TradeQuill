//! s168：大量流程，以及写入中断。
//!
//! 流程由产品自己的函数生成。直接改库只用来制造中断和失败，语句抄自 docs/validation/issue168.md。

use super::super::{chosen, connect, logged, snapshot, StepError, DATABASES};
use crate::storage::backup;
use amazon_ops::{
    workflow::{submit, BusinessObject, NewEvent, Scope, ScopeKind, SourceKind},
    Actor,
};
use rusqlite::Connection;
use serde_json::json;
use std::{
    error::Error,
    fs,
    path::{Path, PathBuf},
};

type Outcome<T> = Result<T, Box<dyn Error>>;

const INTERRUPTED: &str = "
  INSERT INTO ops_events
    (uid, team_id, scope_kind, scope_id, object_type, object_id, object_version, rule_version,
     source_kind, source_key, event_type, payload, occurred_at, received_at, updated_by, updated_at)
  VALUES
    ('019401ab-19ef-7249-8223-000000000168', 'local', 'launchPool', 'sample-pool', 'supplierBatch',
     'SAMPLE-BATCH-9', '1', 1, 'externalMessage', 'sample-message-9', 'supplier.batchReceived', '{}',
     '2027-01-05T02:00:00.000Z', '2027-01-05T02:00:01.000Z', 'human:local', '2027-01-05T02:00:01.000Z');
";
const STOP: &str = "
  CREATE TRIGGER qa_stop BEFORE INSERT ON ops_task_origins
  BEGIN SELECT RAISE(ABORT, 'qa'); END;
";
const PENDING: &str = "
  SELECT count(*) FROM ops_events WHERE status = 'pending';
";
const REPEATED: &str = "
  SELECT count(*) FROM (
    SELECT 1 FROM ops_task_origins
    GROUP BY scope_kind, scope_id, object_type, object_id, object_version, rule_version, step
    HAVING count(*) > 1);
";

pub(super) fn run(step: &str, dir: &Path) -> Result<Option<String>, StepError> {
    perform(step, dir).map_err(logged("QA_SEED", "流程数据准备失败。"))
}

fn perform(step: &str, dir: &Path) -> Outcome<Option<String>> {
    let (before, killed) = (dir.join("s168-before.json"), dir.join("s168-killed.json"));
    let open = || connect(dir, DATABASES[0]).map_err(|error| format!("{error:?}"));
    match step {
        "flows" => flows(&mut open()?)?,
        "interrupted" => open()?.execute_batch(INTERRUPTED)?,
        // 同一条语句换成另一批次，用来放进备份。
        "interrupted-again" => {
            let sql = [
                ("message-9", "message-10"),
                ("BATCH-9", "BATCH-10"),
                ("000000000168", "000000000169"),
            ]
            .into_iter()
            .fold(INTERRUPTED.to_owned(), |sql, (from, to)| {
                sql.replace(from, to)
            });
            open()?.execute_batch(&sql)?;
        }
        "stop" => open()?.execute_batch(STOP)?,
        "start" => open()?.execute_batch("DROP TRIGGER qa_stop;")?,
        // 让这一步写入停在事务中间，强制结束必定落在这里。
        "slow-dispatch" => slow(&open()?, "ops_task_origins")?,
        "slow-complete" => slow(
            &open()?,
            "ops_events WHEN NEW.source_kind = 'upstreamCompleted'",
        )?,
        "fast" => {
            open()?.execute_batch("DROP TRIGGER IF EXISTS qa_slow; DROP VIEW IF EXISTS qa_wait;")?
        }
        "state" => return Ok(Some(state(&open()?)?)),
        // 强制结束之前记一次，结束之后、应用重新打开之前再记一次。
        "before" => fs::write(before, state(&open()?)?)?,
        "after" => fs::write(killed, after(dir)?)?,
        "killed" => {
            let (before, killed) = (fs::read_to_string(before)?, fs::read_to_string(killed)?);
            return Ok(Some(format!("[{before},{killed}]")));
        }
        // 产品函数的原始结果。驱动的 backup 步骤只回统一的错误文字，看不出拒绝的原因。
        "backup" => {
            let target = chosen().map_err(|error| format!("{error:?}"))?;
            let result = backup::create_backup(dir, &target);
            return Ok(Some(serde_json::to_string(&result)?));
        }
        "backups" => {
            let count = fs::read_dir(dir.join("safety-backups"))?.count();
            return Ok(Some(count.to_string()));
        }
        _ => return Err("没有这个步骤。".into()),
    }
    Ok(None)
}

/// 被强制结束时留下的数据。连同没提交的日志一起复制出来再读，原文件留给应用自己恢复。
fn after(dir: &Path) -> Outcome<String> {
    let copy = snapshot::kept(dir, "killed");
    let journal = |path: &Path| {
        let mut name = path.as_os_str().to_owned();
        name.push("-journal");
        PathBuf::from(name)
    };
    let source = dir.join(DATABASES[0]);
    fs::copy(&source, &copy)?;
    let _ = fs::remove_file(journal(&copy));
    // 开头是 0 的日志，SQLite 读取时忽略，也不删除，要等下一次写入才清掉。
    let left = match fs::read(journal(&source)) {
        Ok(bytes) if bytes.first().is_some_and(|byte| *byte != 0) => "hot",
        Ok(_) => "ignored",
        Err(_) => "none",
    };
    if left != "none" {
        fs::copy(journal(&source), journal(&copy))?;
    }
    println!("QA s168 killed journal {left}");
    state(&Connection::open(&copy)?)
}

fn slow(db: &Connection, target: &str) -> rusqlite::Result<()> {
    db.execute_batch(&format!(
        "CREATE VIEW qa_wait AS
           WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000000000)
           SELECT i FROM n;
         CREATE TRIGGER qa_slow BEFORE INSERT ON {target}
         BEGIN SELECT count(*) FROM qa_wait; END;"
    ))
}

/// 前两项是文档里重启后都应为 0 的查询，其余用来核对写入有没有只做一半。
fn state(db: &Connection) -> Outcome<String> {
    let count = |sql: &str| db.query_row(sql, [], |row| row.get::<_, i64>(0));
    let integrity: String = db.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    let state = json!({
        "integrity": integrity,
        "pending": count(PENDING)?,
        "repeated": count(REPEATED)?,
        "events": count("SELECT count(*) FROM ops_events")?,
        "completions": count(
            "SELECT count(*) FROM ops_events WHERE source_kind = 'upstreamCompleted'",
        )?,
        "tasks": count("SELECT count(*) FROM ops_tasks WHERE module = 'workflow'")?,
        "done": count("SELECT count(*) FROM ops_tasks WHERE status = 'done'")?,
        "origins": count("SELECT count(*) FROM ops_task_origins")?,
        "runs": count("SELECT count(*) FROM ops_task_runs")?,
        "running": count("SELECT count(*) FROM ops_task_runs WHERE outcome = 'running'")?,
    });
    Ok(state.to_string())
}

/// 同一批次的两个来源、36 条定款流程（够分两页），最后一条的编号都写到上限。
fn flows(db: &mut Connection) -> Outcome<()> {
    let mut send = |scope: (ScopeKind, &str), source: (SourceKind, &str), kind: &str, id: &str| {
        let event_type = match source.0 {
            SourceKind::Schedule => "supplier.checkDue",
            SourceKind::ExternalMessage => "supplier.batchReceived",
            _ => "product.finalized",
        };
        let event = NewEvent {
            scope: Scope {
                kind: scope.0,
                id: scope.1.into(),
            },
            source: source.0,
            source_key: source.1.into(),
            event_type: event_type.into(),
            object: BusinessObject {
                kind: kind.into(),
                id: id.into(),
                version: "1".into(),
            },
            payload: json!({ "synthetic": true }),
            occurred_at: "2027-01-04T05:00:00Z".into(),
        };
        submit(db, &Actor::local_human(), event)
            .map(|_| ())
            .map_err(|error| error.message)
    };
    let pool = (ScopeKind::LaunchPool, "sample-pool");
    let batch = "SAMPLE-BATCH-3";
    send(
        pool,
        (SourceKind::Schedule, "2027-01-05"),
        "supplierBatch",
        batch,
    )?;
    let message = (SourceKind::ExternalMessage, "sample-message-3");
    send(pool, message, "supplierBatch", batch)?;
    let store = (ScopeKind::Store, "sample-store-c");
    for number in 1..=36 {
        let key = format!("sample-lot-{number:02}");
        let id = format!("SAMPLE-LOT-{number:02}");
        send(store, (SourceKind::Manual, &key), "product", &id)?;
    }
    let long = |text: &str, length: usize| text.repeat(length)[..length].to_owned();
    send(
        (ScopeKind::Store, &long("sample-long-store-", 64)),
        (SourceKind::Manual, &long("sample-long-request-", 128)),
        "product",
        &long("SAMPLE-LONG-STYLE-", 64),
    )?;
    Ok(())
}

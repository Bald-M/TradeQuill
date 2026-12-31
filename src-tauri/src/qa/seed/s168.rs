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
use serde_json::{json, Value};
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
const CHAIN: &str =
    "team_id, scope_kind, scope_id, object_type, object_id, object_version, rule_version";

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
        // 强制结束之前，页面最后一次记下的已确认内容。结束时可能正写到一半，只取完整的记录。
        "confirmed" => {
            let notes = fs::read_to_string(dir.join("notes.txt"))?;
            let whole = |record: &&str| serde_json::from_str::<Value>(record).is_ok();
            let last = notes
                .split(" confirmed]\n")
                .skip(1)
                .filter_map(|rest| rest.lines().next())
                .filter(whole)
                .last()
                .ok_or("没有已确认的内容。")?;
            return Ok(Some(last.into()));
        }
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
        // 投递一个新的定款事件，返回产品给的回执。样例只有固定几条，连续写入时用它补上新事件。
        _ => {
            let number = step.strip_prefix("deliver-").ok_or("没有这个步骤。")?;
            let key = format!("sample-rush-{number}");
            let event = event(
                (ScopeKind::Store, "sample-store-c"),
                (SourceKind::Manual, &key),
                "product",
                &key.to_uppercase(),
            );
            let receipt = submit(&mut open()?, &Actor::local_human(), event)
                .map_err(|error| error.message)?;
            return Ok(Some(serde_json::to_string(&receipt)?));
        }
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

/// 对照规则第 1 版：每个定款事件有图片和文案，每个厂家批次有核对，图片和文案都完成后有汇总。
/// `wanted` 是应有的任务，`made` 是真正存在的任务，直接查表，不经过产品的读取函数。
fn compared(difference: &str) -> String {
    format!(
        "WITH made AS (
           SELECT {CHAIN}, step, status FROM ops_task_origins origin
           JOIN ops_tasks task ON task.uid = origin.task_id
             AND task.module = 'workflow' AND task.deleted = 0 AND origin.deleted = 0
         ), wanted AS (
           SELECT {CHAIN}, 'sourcing.batchReview' AS step FROM ops_events
             WHERE event_type IN ('supplier.checkDue', 'supplier.batchReceived')
           UNION SELECT {CHAIN}, 'listing.images' FROM ops_events
             WHERE event_type = 'product.finalized'
           UNION SELECT {CHAIN}, 'listing.copy' FROM ops_events
             WHERE event_type = 'product.finalized'
           UNION SELECT {CHAIN}, 'listing.summary' FROM made
             WHERE step IN ('listing.images', 'listing.copy') AND status = 'done'
             GROUP BY {CHAIN} HAVING count(*) = 2
         )
         SELECT count(*) FROM ({difference})"
    )
}

/// 前两项是文档里重启后都应为 0 的查询，其余用来核对写入有没有丢失、多出或只做一半。
fn state(db: &Connection) -> Outcome<String> {
    let count = |sql: &str| db.query_row(sql, [], |row| row.get::<_, i64>(0));
    let without = |left: &str, right: &str| {
        count(&compared(&format!(
            "SELECT {CHAIN}, step FROM {left} EXCEPT SELECT {CHAIN}, step FROM {right}"
        )))
    };
    let integrity: String = db.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    let state = json!({
        "integrity": integrity,
        "pending": count(PENDING)?,
        "repeated": count(REPEATED)?,
        "missing": without("wanted", "made")?,
        "extra": without("made", "wanted")?,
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

fn event(scope: (ScopeKind, &str), source: (SourceKind, &str), kind: &str, id: &str) -> NewEvent {
    let event_type = match source.0 {
        SourceKind::Schedule => "supplier.checkDue",
        SourceKind::ExternalMessage => "supplier.batchReceived",
        _ => "product.finalized",
    };
    NewEvent {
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
    }
}

/// 同一批次的两个来源、36 条定款流程（够分两页），最后一条的编号都写到上限。
fn flows(db: &mut Connection) -> Outcome<()> {
    let mut send = |scope: (ScopeKind, &str), source: (SourceKind, &str), kind: &str, id: &str| {
        submit(db, &Actor::local_human(), event(scope, source, kind, id))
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

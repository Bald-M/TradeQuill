//! 内置 Agent 后台任务的运行记录，存在本机接入记录库。
//! 任务的阶段、草稿和异常以业务库为准，费用按账本合计，这里都不存。

use super::*;
use crate::sources::access;
use chrono::{SecondsFormat, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::Value;
use std::{fs::File, path::Path};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobRecord {
    pub id: String,
    pub kind: JobKind,
    /// 报价识别没有任务。
    pub task_id: Option<String>,
    /// 仅供本机核对任务的完成记录，不向界面提供租约。
    #[serde(skip)]
    pub lease_id: Option<String>,
    pub provider: String,
    pub model: String,
    pub status: JobStatus,
    /// 已完成的模型请求。
    pub rounds: u32,
    pub last_tool: Option<String>,
    pub error_code: Option<String>,
    pub started_at: String,
    /// 应用退出而中断时为空。
    pub finished_at: Option<String>,
    /// 报价识别写入的待确认记录。
    pub records: Value,
}

pub struct NewJob<'a> {
    pub id: &'a str,
    pub agent_id: &'a str,
    pub kind: JobKind,
    pub task_id: Option<&'a str>,
    pub lease_id: Option<&'a str>,
    pub provider: &'a str,
    pub model: &'a str,
}

const COLUMNS: &str = "uid,kind,task_id,provider,model,status,rounds,last_tool,error_code,
    started_at,finished_at,records,lease_id";

fn db_error(_: rusqlite::Error) -> String {
    "后台任务记录暂不可用，请重试。".into()
}

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn record(row: &Row<'_>) -> rusqlite::Result<JobRecord> {
    let unknown = || rusqlite::Error::InvalidQuery;
    let (kind, status, records): (String, String, String) =
        (row.get(1)?, row.get(5)?, row.get(11)?);
    Ok(JobRecord {
        id: row.get(0)?,
        kind: JobKind::parse(&kind).ok_or_else(unknown)?,
        task_id: row.get(2)?,
        lease_id: row.get(12)?,
        provider: row.get(3)?,
        model: row.get(4)?,
        status: JobStatus::parse(&status).ok_or_else(unknown)?,
        rounds: row.get(6)?,
        last_tool: row.get(7)?,
        error_code: row.get(8)?,
        started_at: row.get(9)?,
        finished_at: row.get(10)?,
        records: serde_json::from_str(&records).map_err(|_| unknown())?,
    })
}

pub fn insert(conn: &Connection, job: &NewJob<'_>) -> Result<(), String> {
    conn.execute(
        "INSERT INTO agent_jobs(uid,agent_id,kind,task_id,lease_id,provider,model,status,started_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,'running',?8)",
        params![
            job.id,
            job.agent_id,
            job.kind.as_str(),
            job.task_id,
            job.lease_id,
            job.provider,
            job.model,
            now()
        ],
    )
    .map_err(db_error)?;
    Ok(())
}

pub fn set_rounds(conn: &Connection, id: &str, rounds: u32) -> Result<(), String> {
    conn.execute(
        "UPDATE agent_jobs SET rounds=?2 WHERE uid=?1 AND status='running'",
        params![id, rounds],
    )
    .map_err(db_error)?;
    Ok(())
}

pub fn set_tool(conn: &Connection, id: &str, tool: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE agent_jobs SET last_tool=?2 WHERE uid=?1 AND status='running'",
        params![id, tool],
    )
    .map_err(db_error)?;
    Ok(())
}

/// `records` 是写入的待确认记录的编号和版本。
pub fn set_records(conn: &Connection, id: &str, records: &Value) -> Result<(), String> {
    conn.execute(
        "UPDATE agent_jobs SET records=?2 WHERE uid=?1 AND status='running'",
        params![id, records.to_string()],
    )
    .map_err(db_error)?;
    Ok(())
}

/// 已经结束的不再改。
pub fn finish(
    conn: &Connection,
    id: &str,
    status: JobStatus,
    error_code: Option<&str>,
    rounds: u32,
) -> Result<(), String> {
    conn.execute(
        "UPDATE agent_jobs SET status=?2,error_code=?3,rounds=?4,finished_at=?5
         WHERE uid=?1 AND status='running'",
        params![id, status.as_str(), error_code, rounds, now()],
    )
    .map_err(db_error)?;
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> Result<Option<JobRecord>, String> {
    let sql = format!("SELECT {COLUMNS} FROM agent_jobs WHERE uid=?1");
    let row = conn.query_row(&sql, [id], record).optional();
    row.map_err(db_error)
}

pub fn running(conn: &Connection) -> Result<Option<JobRecord>, String> {
    let sql =
        format!("SELECT {COLUMNS} FROM agent_jobs WHERE status='running' ORDER BY id DESC LIMIT 1");
    let row = conn.query_row(&sql, [], record).optional();
    row.map_err(db_error)
}

/// 每个任务最近一次运行，加上最近一次报价识别，新的在前。
pub fn latest(conn: &Connection, tasks: &[String]) -> Result<Vec<JobRecord>, String> {
    let sql = format!(
        "SELECT {COLUMNS} FROM agent_jobs WHERE id IN (
            SELECT max(id) FROM agent_jobs WHERE kind='task'
                AND task_id IN (SELECT value FROM json_each(?1)) GROUP BY task_id
            UNION ALL SELECT max(id) FROM agent_jobs WHERE kind='quote')
         ORDER BY id DESC"
    );
    let mut stmt = conn.prepare(&sql).map_err(db_error)?;
    let rows = stmt.query_map([Value::from(tasks).to_string()], record);
    let rows = rows.map_err(db_error)?.collect::<Result<_, _>>();
    rows.map_err(db_error)
}

/// 运行期间一直持有，被占用时返回空。进程退出时由操作系统释放，所以拿得到就说明没有任务在运行。
pub fn try_lock(dir: &Path) -> Result<Option<File>, String> {
    const FAILED: &str = "无法锁定后台任务，请检查应用数据目录后重试。";
    let file = access::open_lock(dir, "agent-job.lock").map_err(|_| FAILED)?;
    match fs2::FileExt::try_lock_exclusive(&file) {
        Ok(()) => Ok(Some(file)),
        Err(error) if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
            Ok(None)
        }
        Err(_) => Err(FAILED.into()),
    }
}

/// 应用上次退出时还在运行的，改为中断。只能在持有锁时调用，否则会误改别的进程正在运行的任务。
pub fn interrupt_stale(conn: &Connection, _lock: &File) -> Result<(), String> {
    conn.execute(
        "UPDATE agent_jobs SET status='interrupted' WHERE status='running'",
        [],
    )
    .map_err(db_error)?;
    Ok(())
}

/// 没有进程在运行时，把留下的记录改为中断。应用启动和停止任务时调用。
pub fn recover(dir: &Path) -> Result<(), String> {
    match try_lock(dir)? {
        Some(lock) => interrupt_stale(&store::open(dir)?, &lock),
        None => Ok(()),
    }
}

//! SQLite store for agent records and the append-only audit log.

use super::*;
use chrono::Utc;
use rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::path::{Path, PathBuf};

const DATABASE: &str = "agent-access.sqlite3";
pub(crate) const SCHEMA_VERSION: i64 = 5;
const UPDATED_BY: &str = "local-user";

fn now() -> String {
    Utc::now().to_rfc3339()
}

fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

fn db_error(_: rusqlite::Error) -> String {
    "接入记录库操作失败，请重试。".into()
}

/// Opens (creating or migrating) the agent-access database in `dir`.
pub fn open(dir: &Path) -> Result<Connection, String> {
    std::fs::create_dir_all(dir).map_err(|_| "无法创建接入记录目录。".to_string())?;
    let mut conn =
        Connection::open(dir.join(DATABASE)).map_err(|_| "无法打开接入记录文件。".to_string())?;
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(db_error)?;
    // A rejected database may have committed changes that exist only in its WAL.
    conn.set_db_config(SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
        .map_err(db_error)?;
    let mut snapshot = None;
    if let Err(error) = migrate(&mut conn, dir, &mut snapshot) {
        // Only discard this attempt's copy after SQLite has rolled back to a healthy original.
        if let Some((path, version)) = snapshot {
            if conn.is_autocommit() && valid_snapshot(&conn, version).unwrap_or(false) {
                let _ = std::fs::remove_file(path);
            }
        }
        return Err(error);
    }
    conn.set_db_config(SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, false)
        .map_err(db_error)?;
    Ok(conn)
}

fn migrate(
    conn: &mut Connection,
    dir: &Path,
    snapshot: &mut Option<(PathBuf, i64)>,
) -> Result<(), String> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(db_error)?;
    let version: i64 = tx
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(db_error)?;
    if version > SCHEMA_VERSION {
        return Err("接入记录文件来自更新版本的 TradeQuill，无法降级打开。".into());
    }
    if version < 0 {
        return Err("接入记录文件版本无效，请检查数据文件。".into());
    }
    if version == 0 {
        tx.execute_batch(include_str!("schema_v1.sql"))
            .map_err(db_error)?;
    } else if version < SCHEMA_VERSION {
        // The IMMEDIATE transaction reserves the writer before the separate snapshot reads.
        *snapshot = Some((
            backup(dir, version).map_err(|_| {
                "无法备份 Agent 接入记录，未执行升级。请检查磁盘空间和目录权限后重试。"
            })?,
            version,
        ));
    }
    if version < 2 {
        tx.execute_batch(include_str!("schema_v2.sql"))
            .map_err(db_error)?;
    }
    if version < 3 {
        tx.execute_batch(include_str!("schema_v3.sql"))
            .map_err(db_error)?;
        tx.execute(
            "INSERT INTO source_policy(device_uid,enabled,daily_limit,monthly_limit,updated_at)
            VALUES(?1,0,0,0,?2)",
            params![new_id(), now()],
        )
        .map_err(db_error)?;
    }
    if version < 4 {
        tx.execute_batch(include_str!("schema_v4.sql"))
            .map_err(db_error)?;
        tx.execute(
            "INSERT INTO model_policy(id,updated_at) VALUES(1,?1)",
            [now()],
        )
        .map_err(db_error)?;
    }
    if version < 5 {
        tx.execute_batch(include_str!("schema_v5.sql"))
            .map_err(db_error)?;
    }
    if version < SCHEMA_VERSION {
        for &(since, (child, column, parent, key)) in crate::storage::AGENT_RELATIONS {
            if since <= version {
                continue;
            }
            let sql = format!(
                "SELECT 1 FROM {child} c WHERE c.{column} IS NOT NULL
                 AND NOT EXISTS (SELECT 1 FROM {parent} p WHERE p.{key}=c.{column})"
            );
            if tx
                .prepare(&sql)
                .and_then(|mut rows| rows.exists([]))
                .map_err(db_error)?
            {
                return Err("接入记录缺少关联的 Agent，已取消升级。".into());
            }
        }
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)
            .map_err(db_error)?;
    }
    tx.commit().map_err(db_error)
}

fn valid_snapshot(db: &Connection, expected: i64) -> rusqlite::Result<bool> {
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let integrity: String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    Ok(version == expected && integrity == "ok")
}

/// This file is local to the device. Never include it in a portable business backup.
fn backup(dir: &Path, version: i64) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let directory = dir.join("agent-access-backups");
    crate::storage::backup::owned_directory(&directory)?;
    let snapshot = tempfile::Builder::new()
        .prefix(&format!("agent-access-v{version}-"))
        .suffix(".sqlite3")
        .tempfile_in(&directory)?;
    let readonly = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY;
    let source = Connection::open_with_flags(dir.join(DATABASE), readonly)?;
    source.execute(
        "VACUUM INTO ?1",
        [snapshot.path().to_str().ok_or("invalid path")?],
    )?;
    let copy = Connection::open_with_flags(snapshot.path(), readonly)?;
    if !valid_snapshot(&copy, version)? {
        return Err("invalid snapshot".into());
    }
    drop(copy);
    snapshot.as_file().sync_all()?;
    let (_, path) = snapshot.keep()?;
    Ok(path)
}

pub fn insert_agent(conn: &Connection, row: &NewAgentRow) -> Result<(), String> {
    let at = now();
    conn.execute(
        "INSERT INTO ops_agents (uid, name, client, platform, permission, status, token_ref,
            token_hash, updated_by, updated_at, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'active', ?6, ?7, ?8, ?9, ?9)",
        params![
            row.id,
            row.name,
            row.client.as_str(),
            row.platform.as_str(),
            row.permission.as_str(),
            row.token_ref,
            row.token_hash,
            UPDATED_BY,
            at
        ],
    )
    .map_err(db_error)?;
    Ok(())
}

pub fn list_agents(conn: &Connection) -> Result<Vec<AgentRecord>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT uid, name, client, platform, permission, status, last_call_at, created_at
             FROM ops_agents WHERE deleted = 0 ORDER BY created_at, uid",
        )
        .map_err(db_error)?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, String>(7)?,
            ))
        })
        .map_err(db_error)?;
    let mut out = Vec::new();
    for row in rows {
        let (id, name, client, platform, permission, status, last_call_at, created_at) =
            row.map_err(db_error)?;
        let bad = || "接入记录包含无法识别的值。".to_string();
        out.push(AgentRecord {
            id,
            name,
            client: Client::parse(&client).ok_or_else(bad)?,
            platform: Platform::parse(&platform).ok_or_else(bad)?,
            permission: Permission::parse(&permission).ok_or_else(bad)?,
            status: AgentStatus::parse(&status).ok_or_else(bad)?,
            last_call_at,
            created_at,
        });
    }
    Ok(out)
}

/// `(id, token_hash)` of active agents only.
pub fn agent_hashes(conn: &Connection) -> Result<Vec<(String, String)>, String> {
    hashes_with_status(conn, AgentStatus::Active)
}

/// `(id, token_hash)` of disabled agents, so a disabled token can be told
/// apart from an unknown one.
pub fn disabled_agent_hashes(conn: &Connection) -> Result<Vec<(String, String)>, String> {
    hashes_with_status(conn, AgentStatus::Disabled)
}

// 内置 Agent 只在进程内使用，不进令牌索引，HTTP 端无从匹配到它。
fn hashes_with_status(
    conn: &Connection,
    status: AgentStatus,
) -> Result<Vec<(String, String)>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT uid, token_hash FROM ops_agents
             WHERE status = ?1 AND deleted = 0 AND client != 'builtin' ORDER BY created_at, uid",
        )
        .map_err(db_error)?;
    let rows = stmt
        .query_map([status.as_str()], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(db_error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db_error)?;
    Ok(rows)
}

/// `(status, token_hash)` of one non-deleted agent, read fresh from disk so
/// changes made by another TradeQuill instance are seen.
pub fn agent_auth(conn: &Connection, id: &str) -> Result<Option<(AgentStatus, String)>, String> {
    Ok(agent_auth_version(conn, id)?.map(|(status, hash, _)| (status, hash)))
}

/// 一次读出授权及其版本。停用再启用也会使旧任务持有的版本失效。
pub(crate) fn agent_auth_version(
    conn: &Connection,
    id: &str,
) -> Result<Option<(AgentStatus, String, i64)>, String> {
    let row = conn
        .query_row(
            "SELECT status, token_hash, version FROM ops_agents WHERE uid = ?1 AND deleted = 0",
            [id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            },
        )
        .optional()
        .map_err(db_error)?;
    match row {
        None => Ok(None),
        Some((status, hash, version)) => {
            let status = AgentStatus::parse(&status)
                .ok_or_else(|| "接入记录包含无法识别的值。".to_string())?;
            Ok(Some((status, hash, version)))
        }
    }
}

fn expect_one(changed: usize) -> Result<(), String> {
    if changed == 1 {
        Ok(())
    } else {
        Err("找不到该 Agent。".into())
    }
}

pub fn set_status(conn: &Connection, id: &str, status: AgentStatus) -> Result<(), String> {
    let changed = conn
        .execute(
            "UPDATE ops_agents SET status = ?2, version = version + 1, updated_by = ?3,
                updated_at = ?4 WHERE uid = ?1 AND deleted = 0",
            params![id, status.as_str(), UPDATED_BY, now()],
        )
        .map_err(db_error)?;
    expect_one(changed)
}

pub fn set_token_hash(conn: &Connection, id: &str, hash: &str) -> Result<(), String> {
    let changed = conn
        .execute(
            "UPDATE ops_agents SET token_hash = ?2, version = version + 1, updated_by = ?3,
                updated_at = ?4 WHERE uid = ?1 AND deleted = 0",
            params![id, hash, UPDATED_BY, now()],
        )
        .map_err(db_error)?;
    expect_one(changed)
}

/// Local run state only: does not bump `version`.
pub fn touch_last_call(conn: &Connection, id: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE ops_agents SET last_call_at = ?2 WHERE uid = ?1",
        params![id, now()],
    )
    .map_err(db_error)?;
    Ok(())
}

pub fn append_audit(conn: &Connection, entry: &AuditEntry) -> Result<(), String> {
    conn.execute(
        "INSERT INTO ops_audit_log (uid, at, agent_id, tool, result, reason, duration_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            new_id(),
            now(),
            entry.agent_id,
            entry.tool,
            entry.result.as_str(),
            entry.reason,
            entry.duration_ms as i64
        ],
    )
    .map_err(db_error)?;
    Ok(())
}

pub fn recent_audit(conn: &Connection, limit: u32) -> Result<Vec<AuditRecord>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT l.at, a.name, l.tool, l.result, l.reason, l.duration_ms
             FROM ops_audit_log l LEFT JOIN ops_agents a ON a.uid = l.agent_id
             ORDER BY l.at DESC, l.uid DESC LIMIT ?1",
        )
        .map_err(db_error)?;
    let rows = stmt
        .query_map([limit], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, i64>(5)?,
            ))
        })
        .map_err(db_error)?;
    let mut out = Vec::new();
    for row in rows {
        let (at, agent_name, tool, result, reason, duration) = row.map_err(db_error)?;
        out.push(AuditRecord {
            at,
            agent_name,
            tool,
            result: AuditResult::parse(&result).ok_or("审计记录包含无法识别的值。")?,
            reason,
            duration_ms: duration.max(0) as u64,
        });
    }
    Ok(out)
}

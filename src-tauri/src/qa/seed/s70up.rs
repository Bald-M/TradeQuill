//! s70up：v0.2.0 的接入记录库，schema 3，里面有外部 Agent、审计和卖家精灵预算。

use super::super::{logged, secrets, snapshot, StepError, DATABASES};
use crate::{agents::registry::TOKEN_SERVICE, sources};
use chrono::{Datelike, Local, TimeDelta, Utc};
use rusqlite::{params, Connection};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{error::Error, fs, path::Path};

type Outcome<T> = Result<T, Box<dyn Error>>;

const ACTIVE: &str = "019401ab-19ef-7249-8223-000000000701";
const DISABLED: &str = "019401ab-19ef-7249-8223-000000000702";
/// 合成令牌，只在隔离目录里有效。
const TOKEN: &str = "tq_synthetic-upgrade-token";
/// 升级时重建的表。约束变了，逐列比较内容。
const AGENTS: &str = "id, uid, name, client, platform, permission, status, token_ref, token_hash,
    last_call_at, version, updated_by, updated_at, created_at, deleted FROM";

pub(super) fn run(step: &str, dir: &Path) -> Result<Option<String>, StepError> {
    perform(step, dir).map_err(logged("QA_SEED", "旧的接入记录准备失败。"))
}

fn perform(step: &str, dir: &Path) -> Outcome<Option<String>> {
    let path = dir.join(DATABASES[1]);
    let (old, upgraded) = (
        snapshot::kept(dir, "access-old"),
        snapshot::kept(dir, "access-upgraded"),
    );
    let compare = |before: &Path, after: &Path| {
        snapshot::compare(before, after).map_err(|error| format!("{error:?}"))
    };
    match step {
        "old" => {
            write(&path)?;
            fs::copy(&path, old)?;
            secrets(|items| {
                items.insert(format!("{TOKEN_SERVICE}/agent-{ACTIVE}"), TOKEN.into());
                let source = format!("{}/{}", sources::SERVICE, sources::ACCOUNT);
                items.insert(source, "qa-synthetic-key".into());
            })?;
        }
        // 升级后与升级前相比，以及升级前的自动备份与旧库相比。
        "upgraded" => {
            let backups: Vec<_> = fs::read_dir(dir.join("agent-access-backups"))?
                .map(|entry| entry.map(|entry| entry.path()))
                .collect::<Result<_, _>>()?;
            let [backup] = backups.as_slice() else {
                return Err(
                    format!("升级前的备份应当有 1 份，实际有 {} 份。", backups.len()).into(),
                );
            };
            let db = Connection::open(&path)?;
            db.execute("ATTACH DATABASE ?1 AS old", [old.to_string_lossy()])?;
            let lost: i64 = db.query_row(
                &format!(
                    "SELECT count(*) FROM (SELECT {AGENTS} old.ops_agents
                     EXCEPT SELECT {AGENTS} main.ops_agents)"
                ),
                [],
                |row| row.get(0),
            )?;
            let added = db
                .prepare(&format!(
                    "SELECT client FROM (SELECT {AGENTS} main.ops_agents
                     EXCEPT SELECT {AGENTS} old.ops_agents)"
                ))?
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let result = json!({
                "tables": compare(&old, &path)?,
                "backup": compare(&old, backup)?,
                "agentsLost": lost,
                "agentsAdded": added,
            });
            return Ok(Some(result.to_string()));
        }
        // 重启前留一份，重启后与它相比。
        "keep" => {
            fs::copy(&path, upgraded)?;
        }
        "restarted" => return Ok(Some(json!(compare(&upgraded, &path)?).to_string())),
        _ => return Err("没有这个步骤。".into()),
    }
    Ok(None)
}

/// v0.2.0 建库时依次执行的三份结构，再写入合成记录。
fn write(path: &Path) -> Outcome<()> {
    let db = Connection::open(path)?;
    for sql in [
        include_str!("../../agents/schema_v1.sql"),
        include_str!("../../agents/schema_v2.sql"),
        include_str!("../../agents/schema_v3.sql"),
    ] {
        db.execute_batch(sql)?;
    }
    db.pragma_update(None, "user_version", 3)?;

    let hash = |token: &str| format!("{:x}", Sha256::digest(token));
    for (uid, name, client, permission, status, token) in [
        (
            ACTIVE,
            "SAMPLE Claude Code",
            "claude-code",
            "read-submit",
            "active",
            TOKEN,
        ),
        (
            DISABLED,
            "SAMPLE Codex",
            "codex",
            "read",
            "disabled",
            "tq_synthetic-disabled-token",
        ),
    ] {
        db.execute(
            "INSERT INTO ops_agents(uid,name,client,platform,permission,status,token_ref,token_hash,
                last_call_at,version,updated_by,updated_at,created_at)
             VALUES(?1,?2,?3,'windows',?4,?5,'agent-'||?1,?6,'2026-12-20T02:00:00+00:00',4,
                'local-user','2026-12-10T00:00:00+00:00','2026-12-01T00:00:00+00:00')",
            params![uid, name, client, permission, status, hash(token)],
        )?;
    }
    for (number, agent, tool, result, reason, duration) in [
        (1, Some(ACTIVE), "whoami", "ok", None, 12),
        (2, Some(ACTIVE), "rules_get", "ok", None, 27),
        (3, None, "rules_get", "denied", Some("令牌无效"), 1),
    ] {
        db.execute(
            "INSERT INTO ops_audit_log(uid,at,agent_id,tool,result,reason,duration_ms)
             VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![
                format!("019401ab-19ef-7249-8223-00000000071{number}"),
                format!("2026-12-20T02:0{number}:00+00:00"),
                agent,
                tool,
                result,
                reason,
                duration
            ],
        )?;
    }

    let now = Utc::now();
    db.execute(
        "INSERT INTO source_policy(device_uid,enabled,daily_limit,monthly_limit,last_remaining,
            last_receipt_at,revision,updated_at) VALUES('sample-device',1,30,200,900,?1,5,?1)",
        [now.to_rfc3339()],
    )?;
    let today = Local::now().date_naive();
    let first = today.with_day(1).ok_or("日期超出范围。")?;
    // 有回执的 2 次、按条数推算的 3 次，和还没有结果的 2 次。
    for (number, day, estimated, charged, receipt) in [
        (1, first, 2, Some(2), 1),
        (2, first, 5, Some(3), 0),
        (3, today, 2, None, 0),
    ] {
        db.execute(
            "INSERT INTO source_requests(agent_id,usage_hash,task_hash,query_hash,tool,started_at,
                local_date,estimated_units,charged_units,receipt)
             VALUES(?1,'usage-'||?2,'task','query-'||?2,'asin_detail',?3,?4,?5,?6,?7)",
            params![
                ACTIVE,
                number,
                (now - TimeDelta::minutes(30 - number)).to_rfc3339(),
                day.to_string(),
                estimated,
                charged,
                receipt
            ],
        )?;
    }
    Ok(())
}

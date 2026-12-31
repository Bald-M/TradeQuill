//! s70cup：接入记录库升级到 schema 5。
//!
//! 先是 v0.2.0 的数据目录（业务库 21、接入记录库 3），两份都用 s70bup 和 s70up 的种子。
//! 再换成本 Issue 前两次交付留下的接入记录库（schema 4），有上限、调用记录和已停用的「内置 Agent」。

use super::super::{logged, snapshot, StepError, DATABASES};
use super::{s70b::Outcome, s70bup, s70up};
use chrono::{Local, TimeDelta, Utc};
use rusqlite::{params, Connection};
use serde_json::json;
use std::{fs, path::Path};

pub(super) fn run(step: &str, dir: &Path) -> Result<Option<String>, StepError> {
    if step == "old3" {
        s70up::run("old", dir)?;
        return s70bup::run("old", dir);
    }
    perform(step, dir).map_err(logged("QA_SEED", "旧的接入记录准备失败。"))
}

fn perform(step: &str, dir: &Path) -> Outcome<Option<String>> {
    let path = dir.join(DATABASES[1]);
    let (old, upgraded) = (
        snapshot::kept(dir, "access-old4"),
        snapshot::kept(dir, "access-upgraded4"),
    );
    let folder = dir.join("agent-access-backups");
    let compare = |before: &Path, after: &Path| {
        snapshot::compare(before, after).map_err(|error| format!("{error:?}"))
    };
    match step {
        "old4" => {
            for suffix in ["", "-wal", "-shm", "-journal"] {
                let file = dir.join(format!("{}{suffix}", DATABASES[1]));
                if file.is_file() {
                    fs::remove_file(file)?;
                }
            }
            fs::remove_dir_all(folder)?;
            write(&path)?;
            fs::copy(&path, old)?;
            Ok(None)
        }
        // 升级后与旧库相比，以及升级前的自动备份与旧库相比。
        "upgraded4" => {
            let mut backups = Vec::new();
            for entry in fs::read_dir(folder)? {
                backups.push(compare(&old, &entry?.path())?);
            }
            let result = json!({ "tables": compare(&old, &path)?, "backups": backups });
            Ok(Some(result.to_string()))
        }
        "keep4" => {
            fs::copy(&path, upgraded)?;
            Ok(None)
        }
        "restarted4" => Ok(Some(json!(compare(&upgraded, &path)?).to_string())),
        _ => Err("没有这个步骤。".into()),
    }
}

/// 前两次交付建库时依次执行的四份结构，再写入合成记录。
fn write(path: &Path) -> Outcome<()> {
    let db = Connection::open(path)?;
    for sql in [
        include_str!("../../agents/schema_v1.sql"),
        include_str!("../../agents/schema_v2.sql"),
        include_str!("../../agents/schema_v3.sql"),
        include_str!("../../agents/schema_v4.sql"),
    ] {
        db.execute_batch(sql)?;
    }
    db.pragma_update(None, "user_version", 4)?;
    let platform = if cfg!(windows) { "windows" } else { "macos" };
    let now = Utc::now();
    let at = now.to_rfc3339();
    for (uid, name, client, status) in [
        (
            "019401ab-19ef-7249-8223-000000000801",
            "SAMPLE Codex",
            "codex",
            "active",
        ),
        (
            "019401ab-19ef-7249-8223-000000000802",
            "内置 Agent",
            "builtin",
            "disabled",
        ),
    ] {
        db.execute(
            "INSERT INTO ops_agents(uid,name,client,platform,permission,status,token_ref,token_hash,
                version,updated_by,updated_at,created_at)
             VALUES(?1,?2,?3,?4,'read-submit',?5,?3,'synthetic-hash-'||?3,2,'local-user',?6,?6)",
            params![uid, name, client, platform, status, at],
        )?;
    }
    db.execute(
        "INSERT INTO ops_audit_log(uid,at,agent_id,tool,result,reason,duration_ms)
         VALUES('019401ab-19ef-7249-8223-000000000811',?1,
             '019401ab-19ef-7249-8223-000000000802','cost_estimate','ok',NULL,31)",
        [&at],
    )?;
    db.execute(
        "INSERT INTO source_policy(device_uid,enabled,daily_limit,monthly_limit,updated_at)
         VALUES('sample-device',0,0,0,?1)",
        [&at],
    )?;
    db.execute(
        "INSERT INTO model_policy(id,monthly_cap_micros,revision,updated_at) VALUES(1,7500000,3,?1)",
        [&at],
    )?;
    // 一次已结算的对话，一次没有收到用量的内容生成。
    for (uid, purpose, provider, charged, tokens, status) in [
        (
            "019401ab-19ef-7249-8223-000000000821",
            "chat",
            "deepseek",
            Some(4800),
            Some([2000, 100]),
            "settled",
        ),
        (
            "019401ab-19ef-7249-8223-000000000822",
            "generation",
            "anthropic",
            None,
            None,
            "unknown",
        ),
    ] {
        let started = (now - TimeDelta::minutes(20)).to_rfc3339();
        db.execute(
            "INSERT INTO model_requests(uid,purpose,provider,model,started_at,local_date,finished_at,
                estimated_micros,charged_micros,input_tokens,output_tokens,input_price,output_price,status)
             VALUES(?1,?2,?3,'qa-model',?4,?5,?4,66000,?6,?7,?8,'2','8',?9)",
            params![
                uid,
                purpose,
                provider,
                started,
                Local::now().date_naive().to_string(),
                charged,
                tokens.map(|[input, _]: [i64; 2]| input),
                tokens.map(|[_, output]: [i64; 2]| output),
                status
            ],
        )?;
    }
    Ok(())
}

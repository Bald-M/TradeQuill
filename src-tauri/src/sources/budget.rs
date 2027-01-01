//! 本机限额独立于可恢复的业务库。预留在联网前提交，避免并发、进程重启或恢复旧备份透支。
use crate::agents::{store, AgentStatus};
use amazon_ops::tools::{SourceBudget, SourceRequest, ToolError};
use chrono::{DateTime, Local, SecondsFormat, Utc};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;
use subtle::ConstantTimeEq;

type Result<T> = std::result::Result<T, ToolError>;

#[derive(Deserialize, Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Policy {
    pub enabled: bool,
    pub daily_limit: u32,
    pub monthly_limit: u32,
    pub revision: u32,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub policy: Policy,
    pub month: String,
    pub today: u32,
    pub today_pending: u32,
    pub used: u32,
    pub pending: u32,
    pub inferred: u32,
    pub balance: Option<Balance>,
    pub agents: Vec<AgentUsage>,
}

#[derive(Serialize, Debug)]
pub struct Balance {
    pub remaining: u32,
    pub at: String,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AgentUsage {
    pub id: String,
    pub name: String,
    pub used: u32,
    pub pending: u32,
}

fn policy(db: &Connection) -> Result<Policy> {
    Ok(db.query_row(
        "SELECT enabled,daily_limit,monthly_limit,revision FROM source_policy WHERE id=1",
        [],
        |r| {
            Ok(Policy {
                enabled: r.get(0)?,
                daily_limit: r.get(1)?,
                monthly_limit: r.get(2)?,
                revision: r.get(3)?,
            })
        },
    )?)
}

pub fn save(db: &mut Connection, input: Policy) -> Result<Usage> {
    if input.enabled && (input.daily_limit == 0 || input.monthly_limit == 0) {
        return Err(ToolError::new(
            "invalid_budget",
            "启用联网前请设置正整数日限额和月限额。",
        ));
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if tx.execute(
        "UPDATE source_policy SET enabled=?1,daily_limit=?2,monthly_limit=?3,
        revision=revision+1,updated_at=?4 WHERE id=1 AND revision=?5",
        params![
            input.enabled,
            input.daily_limit,
            input.monthly_limit,
            Utc::now().to_rfc3339(),
            input.revision
        ],
    )? != 1
    {
        return Err(ToolError::new(
            "policy_changed",
            "限额已在其他窗口变更，请刷新后重试。",
        ));
    }
    let result = usage(&tx, Utc::now())?;
    tx.commit()?;
    Ok(result)
}

// 更换或删除凭据后，旧账号的授权不能自动转给新账号。
pub fn disable(db: &Connection) -> Result<()> {
    db.execute(
        "UPDATE source_policy SET enabled=0,revision=revision+1,updated_at=?1,
         last_remaining=NULL,last_receipt_at=NULL WHERE id=1",
        [Utc::now().to_rfc3339()],
    )?;
    Ok(())
}

fn day(now: DateTime<Utc>) -> String {
    now.with_timezone(&Local).date_naive().to_string()
}

pub fn usage(db: &Connection, now: DateTime<Utc>) -> Result<Usage> {
    let today = day(now);
    let month = &today[..7];
    let mut summary = Usage {
        policy: policy(db)?,
        month: month.into(),
        today: 0,
        today_pending: 0,
        used: 0,
        pending: 0,
        inferred: 0,
        balance:db.query_row(
            "SELECT last_remaining,last_receipt_at FROM source_policy WHERE id=1 AND last_remaining IS NOT NULL",
            [], |r| Ok(Balance{remaining:r.get(0)?,at:r.get(1)?}),
        ).optional()?,
        agents: vec![],
    };
    let mut stmt = db.prepare(
        "SELECT a.uid,a.name,
        coalesce(sum(r.charged_units),0),
        sum(CASE WHEN r.charged_units IS NULL THEN r.estimated_units ELSE 0 END),
        sum(CASE WHEN r.local_date=?1 THEN coalesce(r.charged_units,0) ELSE 0 END),
        sum(CASE WHEN r.local_date=?1 AND r.charged_units IS NULL THEN r.estimated_units ELSE 0 END),
        sum(CASE WHEN r.receipt=0 THEN coalesce(r.charged_units,0) ELSE 0 END)
        FROM source_requests r JOIN ops_agents a ON a.uid=r.agent_id
        WHERE r.local_date>=?2 AND r.local_date<?3 GROUP BY a.uid ORDER BY 3 DESC,a.uid",
    )?;
    let mut rows = stmt.query(params![today, month, format!("{month}~")])?;
    while let Some(row) = rows.next()? {
        let agent = AgentUsage {
            id: row.get(0)?,
            name: row.get(1)?,
            used: row.get(2)?,
            pending: row.get(3)?,
        };
        let add = |a: u32, b: u32| a.checked_add(b).ok_or_else(ToolError::unavailable);
        summary.used = add(summary.used, agent.used)?;
        summary.pending = add(summary.pending, agent.pending)?;
        summary.today = add(summary.today, row.get(4)?)?;
        summary.today_pending = add(summary.today_pending, row.get(5)?)?;
        summary.inferred = add(summary.inferred, row.get(6)?)?;
        summary.agents.push(agent);
    }
    Ok(summary)
}

pub(super) struct Attempt<'a> {
    pub agent: &'a str,
    pub token_hash: &'a str,
    pub job_revision: Option<i64>,
    pub query: &'a SourceRequest,
}

fn digest(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))
}

/// 排队、读取钥匙串或等待网络时，负责人可能已停用 Agent 或重置令牌。
pub(crate) fn authorize(
    db: &Connection,
    agent: &str,
    token_hash: &str,
    job_revision: Option<i64>,
) -> Result<()> {
    if let Some((AgentStatus::Active, hash, current)) = store::agent_auth_version(db, agent)? {
        if job_revision.is_none_or(|revision| revision == current)
            && bool::from(hash.as_bytes().ct_eq(token_hash.as_bytes()))
        {
            return Ok(());
        }
    }
    if job_revision.is_some() {
        return Err(ToolError::new(
            "AGENT_DISABLED",
            "内置 Agent 的授权已变更，请重新发起任务。",
        ));
    }
    Err(ToolError::new(
        "permission_denied",
        "Agent 授权已变更，请重新连接。",
    ))
}

impl Attempt<'_> {
    fn fingerprint(&self) -> String {
        digest(&format!("{}:{}", self.query.tool, self.query.arguments))
    }

    pub fn check(
        &self,
        db: &Connection,
        now: DateTime<Utc>,
        budget: &SourceBudget,
    ) -> Result<Policy> {
        authorize(db, self.agent, self.token_hash, self.job_revision)?;
        let settings = policy(db)?;
        if !settings.enabled {
            return Err(ToolError::new(
                "source_disabled",
                "本机未启用卖家精灵联网查询，请负责人检查设置。",
            ));
        }
        let date = day(now);
        let (daily, monthly): (i64, i64) = db.query_row(
            "SELECT coalesce(sum(CASE WHEN local_date=?1 THEN units END),0),
                    coalesce(sum(units),0)
             FROM (SELECT local_date,coalesce(charged_units,estimated_units) units
                   FROM source_requests WHERE local_date>=?2 AND substr(local_date,1,7)=?2)",
            params![date, &date[..7]],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let mut task = budget.used;
        let mut needed = self.query.estimate.max(budget.first_estimate.unwrap_or(0));
        if self.query.budget.is_some() || budget.first_estimate.is_some() {
            // 导入的业务库可能含异机用量，也可能比本机账本旧。按调用编号去重，再加未核实预留。
            let mut stmt = db.prepare(
                "SELECT usage_hash,coalesce(charged_units,estimated_units) FROM source_requests
                 WHERE task_hash=?1",
            )?;
            let mut rows = stmt.query([digest(&self.query.task_id)])?;
            while let Some(row) = rows.next()? {
                // 即使首笔回执未到，或恢复了更早的业务库，也不能再按整单预估检查。
                needed = self.query.estimate;
                if self.query.budget.is_none() {
                    break;
                }
                if !budget.booked.contains(&row.get::<_, String>(0)?) {
                    task = task.saturating_add(row.get::<_, i64>(1)?);
                }
            }
        }
        let over =
            |used: i64, limit: u32| used.saturating_add(i64::from(needed)) > i64::from(limit);
        if over(daily, settings.daily_limit)
            || over(monthly, settings.monthly_limit)
            || self.query.budget.is_some_and(|n| over(task, n))
        {
            return Err(ToolError::new(
                "quota_exhausted",
                "本机日、月或任务剩余额度不足。请负责人在「Agent 与数据源」核对用量和预算后继续。",
            ));
        }
        Ok(settings)
    }

    pub fn recheck(
        &self,
        db: &Connection,
        revision: u32,
        now: DateTime<Utc>,
        budget: &SourceBudget,
    ) -> Result<()> {
        if self.check(db, now, budget)?.revision != revision {
            return Err(ToolError::new(
                "policy_changed",
                "联网设置已变更，请重新核对。",
            ));
        }
        Ok(())
    }

    pub fn reserve(
        &self,
        db: &mut Connection,
        revision: u32,
        now: DateTime<Utc>,
        budget: &SourceBudget,
    ) -> Result<Reservation> {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        self.recheck(&tx, revision, now, budget)?;
        let key = self.fingerprint();
        // 请求中断后不能立即盲重试。保留未核实的预算，先让调用方确认消耗。
        let pending = tx
            .prepare(
                "SELECT 1 FROM source_requests
             WHERE query_hash=?1 AND charged_units IS NULL AND started_at>?2",
            )?
            .exists(params![key, stamp(now - chrono::Duration::minutes(2))])?;
        if pending {
            return Err(ToolError::new(
                "query_pending",
                "相同查询尚未完成或扣次待核实，请先查缓存并核对用量。",
            ));
        }
        if wait_for_slot(&tx, now)?.is_some() {
            return Err(ToolError::new(
                "source_busy",
                "本机请求过于频繁，请稍后重试。",
            ));
        }
        let device = tx.query_row("SELECT device_uid FROM source_policy WHERE id=1", [], |r| {
            r.get(0)
        })?;
        tx.execute(
            "INSERT INTO source_requests(agent_id,task_hash,query_hash,tool,started_at,local_date,estimated_units,usage_hash)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            params![self.agent, digest(&self.query.task_id), key, self.query.tool, stamp(now), day(now), self.query.estimate,digest(&self.query.usage_id)],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(Reservation {
            id,
            device,
            revision,
        })
    }
}

fn stamp(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Millis, true)
}

// 空结果不扣额度，但发出的请求仍占滚动窗口；重启后沿用同一个计数。
pub(super) fn wait_for_slot(db: &Connection, now: DateTime<Utc>) -> Result<Option<Duration>> {
    let oldest: Option<String> = db
        .query_row(
            "SELECT started_at FROM source_requests WHERE started_at>?1
        ORDER BY started_at DESC LIMIT 1 OFFSET 39",
            [stamp(now - chrono::Duration::seconds(60))],
            |r| r.get(0),
        )
        .optional()?;
    let Some(at) = oldest else { return Ok(None) };
    let at = DateTime::parse_from_rfc3339(&at).map_err(|_| ToolError::unavailable())?;
    let delay = (at.to_utc() + chrono::Duration::seconds(60) - now)
        .num_milliseconds()
        .clamp(0, 60000);
    Ok(Some(Duration::from_millis(delay as u64 + 1)))
}

pub(super) struct Reservation {
    id: i64,
    revision: u32,
    pub device: String,
}

impl Reservation {
    pub fn finish(
        &self,
        db: &mut Connection,
        charged: Option<u32>,
        receipt: bool,
        remaining: Option<u32>,
    ) -> Result<()> {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let at = stamp(Utc::now());
        if tx.execute(
            "UPDATE source_requests SET finished_at=?1,charged_units=?2,receipt=?3
             WHERE id=?4 AND finished_at IS NULL",
            params![at, charged, receipt, self.id],
        )? != 1
        {
            return Err(ToolError::unavailable());
        }
        if let Some(balance) = remaining {
            // 在途响应可结算旧账，但更换授权后不能显示旧账号的余额。
            tx.execute(
                "UPDATE source_policy SET last_remaining=?1,last_receipt_at=?2
                 WHERE id=1 AND revision=?3",
                params![balance, at, self.revision],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{Client, NewAgentRow, Permission, Platform};
    fn local() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let mut db = store::open(dir.path()).unwrap();
        for id in ["a", "b"] {
            store::insert_agent(
                &db,
                &NewAgentRow {
                    id: id.into(),
                    name: format!("agent-{id}"),
                    client: Client::Codex,
                    permission: Permission::Read,
                    platform: Platform::Macos,
                    token_ref: "fixture".into(),
                    token_hash: "unused".into(),
                },
            )
            .unwrap();
        }
        save(
            &mut db,
            Policy {
                daily_limit: 10,
                monthly_limit: 30,
                enabled: true,
                revision: 1,
            },
        )
        .unwrap();
        (dir, db)
    }
    fn seed(db: &Connection, agent: &str, at: DateTime<Utc>, units: Option<u32>) {
        db.execute(
            "INSERT INTO source_requests(agent_id,task_hash,query_hash,tool,started_at,local_date,estimated_units,charged_units,usage_hash)
             VALUES(?1,'fixture','fixture','asin_review_list',?2,?3,5,?4,hex(randomblob(32)))",
            params![agent, stamp(at), day(at), units],
        ).unwrap();
    }
    #[test]
    fn device_budget_survives_restart_and_splits_pending_daily_and_monthly_usage() {
        let (dir, db) = local();
        let now = "2026-12-15T10:12:12Z".parse::<DateTime<Utc>>().unwrap();
        seed(&db, "a", now, Some(1));
        seed(&db, "a", now - chrono::Duration::days(2), Some(3));
        seed(&db, "b", now, None);
        seed(&db, "b", now - chrono::Duration::days(30), Some(4));
        drop(db);
        let mut db = store::open(dir.path()).unwrap();
        let summary = usage(&db, now).unwrap();
        assert_eq!(
            (
                summary.used,
                summary.pending,
                summary.today,
                summary.today_pending
            ),
            (4, 5, 1, 5)
        );
        assert_eq!(summary.agents[0].name, "agent-a");
        assert_eq!(summary.agents[0].used, 4);
        assert_eq!(summary.agents[1].pending, 5);
        let original = summary.policy;
        disable(&db).unwrap();
        assert_eq!(save(&mut db, original).unwrap_err().code, "policy_changed");
        assert!(!policy(&db).unwrap().enabled);
    }
    #[test]
    fn rolling_minute_counts_even_free_results_across_agents() {
        let (_dir, db) = local();
        let now = "2026-12-15T10:12:12Z".parse::<DateTime<Utc>>().unwrap();
        for _ in 0..39 {
            seed(&db, "a", now, Some(0));
        }
        assert!(wait_for_slot(&db, now).unwrap().is_none());
        seed(&db, "b", now, Some(0));
        assert!(wait_for_slot(&db, now + chrono::Duration::seconds(59))
            .unwrap()
            .is_some());
        assert!(wait_for_slot(&db, now + chrono::Duration::seconds(60))
            .unwrap()
            .is_none());
    }
}

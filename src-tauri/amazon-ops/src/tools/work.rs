//! M2 本机任务租约。运行记录编号区分同一 Agent 前后两次领取，updated_at 是最近一次续租。
//! 在持有 SQLite IMMEDIATE 事务时检查并写入，团队租约由 #71 的服务器仲裁。

use super::{invalid, playbook, untrusted, Caller, Input, Result, ToolError};
use crate::tasks::{self, ExceptionKind, Stage, Task, TaskRun};
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const LEASE: Duration = Duration::minutes(15);

/// 晚于此时间的运行心跳仍会阻止同一任务再次领取。看板提示与领取使用同一时限。
pub fn lease_cutoff() -> String {
    (Utc::now() - LEASE).to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Claim {
    /// 可选。省略时优先领取已指派给自己的任务，同优先级按创建顺序。
    task_id: Option<String>,
}

fn expiry(heartbeat: &str) -> Result<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(heartbeat)
        .ok()
        .and_then(|at| at.to_utc().checked_add_signed(LEASE))
        .ok_or_else(ToolError::unavailable)
}

fn claim_result(
    tx: &Transaction<'_>,
    task: &Task,
    caller: &Caller,
    run: &TaskRun,
    heartbeat: &str,
) -> Result<Value> {
    Ok(json!({
        "taskId": task.id, "input": untrusted(&task.input), "stage": task.status,
        "leaseId": run.id, "expiresAt": expiry(heartbeat)?.to_rfc3339_opts(SecondsFormat::Millis,true),
        "playbook": playbook::for_stage(tx, task, caller)?,
    }))
}

impl Input for Claim {
    fn run(self, tx: &Transaction<'_>, caller: &Caller) -> Result<Value> {
        if self
            .task_id
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.len() > 64)
        {
            return Err(invalid("taskId 无效。"));
        }
        let cutoff = lease_cutoff();
        let task_id: String = tx
            .query_row(
                "SELECT t.uid FROM ops_tasks t
             WHERE t.module = 'selection' AND t.deleted = 0 AND t.hold IS NULL
               AND t.status IN ('pending','screening','pricing','shortlisted','reporting')
               AND (t.agent IS NULL OR t.agent IN (?1, ?2)) AND (?3 IS NULL OR t.uid = ?3)
               AND NOT EXISTS (SELECT 1 FROM ops_task_runs r WHERE r.task_id = t.uid
                  AND r.outcome = 'running' AND r.deleted = 0
                  AND julianday(r.updated_at) > julianday(?4))
             ORDER BY t.agent IS NULL, t.uid LIMIT 1",
                params![caller.id, caller.unique_name, self.task_id, cutoff],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| ToolError::new("no_task", "暂无可领取的选品任务。"))?;
        let actor = caller.actor();
        let mut task = tasks::get(tx, &task_id)?;
        for previous in tasks::list_runs(tx, &task_id)?
            .into_iter()
            .filter(|r| r.outcome == "running")
        {
            tasks::end_run(tx, &previous, &crate::Actor::Platform, Some("租约已过期"))?;
        }
        if task.status == Stage::Pending {
            task = tasks::advance_in(tx, &actor, &task_id, task.version, Stage::Screening)?;
        }
        let run = tasks::start_run_in(tx, &actor, &task_id)?;
        claim_result(tx, &task, caller, &run, &run.started_at)
    }
}

pub(super) fn check(
    tx: &Transaction<'_>,
    caller: &Caller,
    task_id: &str,
    lease_id: &str,
) -> Result<(Task, TaskRun)> {
    let invalid_lease = || {
        ToolError::new(
            "lease_invalid",
            "任务已挂起、租约失效或不属于当前 Agent，请重新领取。",
        )
    };
    let actor = caller.actor();
    let heartbeat: String = tx
        .query_row(
            "SELECT r.updated_at FROM ops_task_runs r JOIN ops_tasks t ON t.uid = r.task_id
         WHERE r.uid = ?1 AND r.task_id = ?2 AND r.runner = ?3 AND r.deleted = 0
           AND r.outcome = 'running' AND t.deleted = 0 AND t.module = 'selection' AND t.hold IS NULL
           AND t.status IN ('screening','pricing','shortlisted','reporting')
           AND (t.agent IS NULL OR t.agent IN (?4, ?5))",
            params![
                lease_id,
                task_id,
                actor.to_string(),
                caller.id,
                caller.unique_name
            ],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(invalid_lease)?;
    if expiry(&heartbeat)? <= Utc::now() {
        return Err(invalid_lease());
    }
    Ok((tasks::get(tx, task_id)?, tasks::get_run(tx, lease_id)?))
}

/// 后台任务在同一事务里检查归属再调用读取工具，避免失租后仍写入用量和试算。
pub fn check_lease(
    tx: &Transaction<'_>,
    caller: &Caller,
    task_id: &str,
    lease_id: &str,
) -> Result<()> {
    check(tx, caller, task_id, lease_id).map(drop)
}

/// 结束持有中的领取，不标记异常，阶段和已提交的内容不变，其他 Agent 可以立即领取。
/// 只供平台停止自己的后台任务，不在 [`super::TOOLS`] 里，Agent 只能用 task_fail 上报异常。
pub fn release(
    conn: &mut Connection,
    caller: &Caller,
    task_id: &str,
    lease_id: &str,
    note: &str,
) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (_, run) = check(&tx, caller, task_id, lease_id)?;
    tasks::end_run(&tx, &run, &caller.actor(), Some(note))?;
    tx.commit()?;
    Ok(())
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Fail {
    task_id: String,
    lease_id: String,
    reason: ExceptionKind,
    /// 不含账号、凭据或原始响应的异常摘要，最多 500 字。
    note: String,
}

impl Input for Fail {
    fn run(self, tx: &Transaction<'_>, caller: &Caller) -> Result<Value> {
        let (task, run) = check(tx, caller, &self.task_id, &self.lease_id)?;
        let note = self.note.trim();
        if !super::text_ok(note, 500) {
            return Err(invalid("note 应为 1–500 字的异常摘要，不能包含凭据。"));
        }
        let actor = caller.actor();
        let task = tasks::report_exception_in(
            tx,
            &actor,
            &task.id,
            task.version,
            self.reason,
            Some(note.into()),
        )?;
        tasks::end_run(tx, &run, &actor, Some(note))?;
        Ok(
            json!({"taskId":task.id, "stage":task.status, "hold":task.hold, "reason":task.exception}),
        )
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Progress {
    task_id: String,
    lease_id: String,
    /// 省略时只续租。每次在到期前调用。
    to: Option<Next>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
enum Next {
    Pricing,
    Shortlisted,
    Reporting,
    Reviewing,
}

pub(super) fn report_exclusions(tx: &Transaction<'_>, task_id: &str) -> Result<BTreeSet<String>> {
    crate::shortlist::report_exclusions(tx, task_id).map_err(|_| {
        ToolError::new(
            "human_review_required",
            "请先在选品简化表中核对风险，处理待判定的 P2 或补充可用候选。",
        )
    })
}

/// 原先被风险排除的候选可跳过采购价。之后若放行，持租约者仅能补缺失的首笔价，
/// 不允许改写已进入试算或报告的采购依据。任务说明书和实际写入共用此检查。
pub(super) fn late_prices(tx: &Transaction<'_>, task: &Task) -> Result<BTreeSet<String>> {
    if !matches!(task.status, Stage::Shortlisted | Stage::Reporting) {
        return Ok(BTreeSet::new());
    }
    let mut stmt = tx.prepare(
        "SELECT c.uid FROM ops_candidates c WHERE c.task_id=?1 AND c.deleted=0
         AND EXISTS (SELECT 1 FROM ops_candidate_risks r WHERE r.candidate_id=c.uid AND r.deleted=0)
         AND NOT EXISTS (SELECT 1 FROM ops_metrics m WHERE m.candidate_id=c.uid
                         AND m.name='purchase_price')",
    )?;
    let mut ids = stmt
        .query_map([&task.id], |r| r.get(0))?
        .collect::<rusqlite::Result<BTreeSet<String>>>()?;
    if !ids.is_empty() {
        let Some(review) = crate::shortlist::risk_reviews(tx, Some(&task.id))
            .map_err(|_| ToolError::unavailable())?
            .remove(&task.id)
        else {
            return Ok(BTreeSet::new());
        };
        ids.retain(|id| review.allows_pricing(id));
    }
    Ok(ids)
}

// 先在事务中试推进，再检验该阶段的前置条件。失败时连同状态和审计一起回滚。
fn check_transition(tx: &Transaction<'_>, task: &Task, excluded: &BTreeSet<String>) -> Result<()> {
    let mut stmt = tx.prepare(
        "SELECT c.uid,m.evidence_id FROM ops_candidates c
         LEFT JOIN ops_metrics m ON m.candidate_id=c.uid AND m.deleted=0
           AND m.name='purchase_price' AND m.unit='CNY'
         WHERE c.task_id=?1 AND c.deleted=0",
    )?;
    let prices = stmt
        .query_map([&task.id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if prices.is_empty() {
        return Err(ToolError::new(
            "candidate_missing",
            "请先提交有证据的候选产品。",
        ));
    }
    if task.status == Stage::Pricing {
        return Ok(());
    }
    let missing = || ToolError::new("price_missing", "仍有候选缺少带依据的采购价，请先补价。");
    for (candidate, price) in prices {
        if excluded.contains(&candidate) {
            continue;
        }
        let id = price.ok_or_else(missing)?;
        if super::cache::verified(tx, &task.id, &id)?.source != "1688" {
            return Err(missing());
        }
    }
    Ok(())
}

impl Input for Progress {
    fn run(self, tx: &Transaction<'_>, caller: &Caller) -> Result<Value> {
        let (mut task, run) = check(tx, caller, &self.task_id, &self.lease_id)?;
        let actor = caller.actor();
        if let Some(next) = self.to {
            let stage = match next {
                Next::Pricing => Stage::Pricing,
                Next::Shortlisted => Stage::Shortlisted,
                Next::Reporting => Stage::Reporting,
                Next::Reviewing => Stage::Reviewing,
            };
            let excluded = if stage == Stage::Pricing {
                BTreeSet::new()
            } else {
                report_exclusions(tx, &task.id)?
            };
            task = tasks::advance_in(tx, &actor, &task.id, task.version, stage)
                .map_err(|_| ToolError::new("stage_invalid", "不能跳过选品步骤。"))?;
            check_transition(tx, &task, &excluded)?;
            if stage == Stage::Reviewing {
                super::report::require_complete(tx, &task, &excluded)?;
                // 与进入评审同一事务，任何一份报告存不下就整体回滚。
                crate::reports::generate_for_review(tx, &task.id, &excluded)
                    .map_err(|_| ToolError::unavailable())?;
                tasks::end_run(tx, &run, &actor, None)?;
                return Ok(json!({"taskId":task.id,"stage":stage,"leaseId":null}));
            }
        }
        let heartbeat = crate::now();
        let changed = tx.execute(
            "UPDATE ops_task_runs SET updated_at=?1,updated_by=?2,version=version+1
            WHERE uid=?3 AND version=?4 AND deleted=0 AND outcome='running'",
            params![heartbeat, actor.to_string(), run.id, run.version],
        )?;
        crate::expect_current(changed)?;
        let after = tasks::get_run(tx, &run.id)?;
        crate::audit::updated(
            tx,
            &actor,
            ("ops_task_runs", &run.id, after.version),
            &run,
            &after,
        )?;
        claim_result(tx, &task, caller, &after, &heartbeat)
    }
}

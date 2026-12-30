//! 留/砍/待定、定款前排雷清单和定款交接（需求-01 F4）。
//!
//! 定款条件由 [`State::blockers`] 统一计算：读取报告时列给人看，提交时在写事务里再算一遍。

use std::collections::BTreeSet;

use amazon_core::{Money, ParamSnapshot};
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::handoff::{self, FirstBatch};
use super::template::{self, Template, RECALCULATE};
use super::{
    access, all_gates, changed, excluded, finalized, is_stale, latest, scored, transact, Access,
    Error, GateView, Result, Target,
};
use crate::params as param_store;
use crate::rates::OwnerStore;
use crate::shortlist::{d, review_reason};
use crate::tasks::{self, Stage, Task};
use crate::tools::text_ok;
use crate::{audit, candidates, expect_current, new_id, now, require_reference, Actor};

fn rejected(message: impl Into<String>) -> Error {
    Error::new("OPS_DECISION_REJECTED", message)
}

fn vetting_rejected(message: impl Into<String>) -> Error {
    Error::new("OPS_VETTING_REJECTED", message)
}

fn blocked(message: impl Into<String>) -> Error {
    Error::new("OPS_FINALIZE_BLOCKED", message)
}

/// 结论和定款只有负责人能提交，沿用费率库的负责人绑定。还没有绑定时由提交人自己确认。
fn require_owner(access: Access, confirmed: bool) -> Result<()> {
    let message = match access {
        Access::Owner => return Ok(()),
        Access::Unbound if confirmed => return Ok(()),
        Access::Unbound => "本机还没有绑定负责人，请先确认你是负责人。",
        Access::Member => "本机不是绑定的负责人，不能给结论和定款。",
        Access::Unavailable => "读不到负责人身份，请检查系统钥匙串后重试。",
    };
    Err(Error::new("OPS_OWNER_REQUIRED", message))
}

fn same_task(task: &Task, version: i64) -> Result<()> {
    if task.version == version {
        Ok(())
    } else {
        Err(changed("任务已被更新，请刷新后重试。"))
    }
}

// ---------- 结论 ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Verdict {
    Keep,
    Drop,
    Undecided,
}

impl Verdict {
    fn as_str(self) -> &'static str {
        match self {
            Self::Keep => "keep",
            Self::Drop => "drop",
            Self::Undecided => "undecided",
        }
    }

    fn parse(value: &str) -> Self {
        match value {
            "keep" => Self::Keep,
            "drop" => Self::Drop,
            _ => Self::Undecided,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionView {
    pub id: String,
    pub report_id: String,
    pub report_no: i64,
    pub decision: Verdict,
    pub reason: String,
    pub decided_by: String,
    pub decided_at: String,
}

/// 结论人和时间取新建时的审计：被替换后，行上记的是替换它的人。
fn decisions(conn: &Connection, candidate_id: &str, replaced: bool) -> Result<Vec<DecisionView>> {
    let mut stmt = conn.prepare(
        "SELECT d.uid, d.report_id, r.report_no, d.decision, d.reason, a.updated_by, a.updated_at
         FROM ops_report_decisions d
         JOIN ops_reports r ON r.uid = d.report_id
         JOIN ops_audit_log a ON a.entity = 'ops_report_decisions' AND a.entity_id = d.uid
              AND a.entity_version = 1
         WHERE d.candidate_id = ?1 AND d.deleted = ?2 ORDER BY d.id DESC",
    )?;
    let rows = stmt.query_map(params![candidate_id, replaced], |r| {
        Ok(DecisionView {
            id: r.get(0)?,
            report_id: r.get(1)?,
            report_no: r.get(2)?,
            decision: Verdict::parse(&r.get::<_, String>(3)?),
            reason: r.get(4)?,
            decided_by: r.get(5)?,
            decided_at: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// 该候选当前的结论，可能针对旧版。
pub(super) fn active(conn: &Connection, candidate_id: &str) -> Result<Option<DecisionView>> {
    Ok(decisions(conn, candidate_id, false)?.pop())
}

/// 被替换的结论，新的在前。
pub(super) fn history(conn: &Connection, candidate_id: &str) -> Result<Vec<DecisionView>> {
    decisions(conn, candidate_id, true)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConcludeInput {
    pub report_id: String,
    pub decision: Verdict,
    pub reason: String,
    /// 读取时的任务版本。
    pub task_version: i64,
    pub owner_confirmed: bool,
}

/// 负责人给出留/砍/待定。「留」同时生成排雷清单；任务阶段随全部产品的结论变化。
pub fn conclude(
    conn: &mut Connection,
    store: &impl OwnerStore,
    actor: &Actor,
    input: &ConcludeInput,
) -> Result<()> {
    transact(conn, |tx| conclude_in(tx, actor, access(tx, store)?, input))
}

pub(crate) fn conclude_in(
    tx: &Transaction<'_>,
    actor: &Actor,
    access: Access,
    input: &ConcludeInput,
) -> Result<()> {
    actor.require_human("评审结论").map_err(rejected)?;
    require_owner(access, input.owner_confirmed)?;
    let reason = review_reason(&input.reason, "结论理由").map_err(rejected)?;
    let Target { report, task, .. } = Target::open(tx, &input.report_id)?;
    let previous = active(tx, &report.candidate_id)?;
    if previous.as_ref().is_some_and(|last| {
        last.report_id == report.id && last.decision == input.decision && last.reason == reason
    }) {
        // 结论不变时不另存。其他产品可能在这之后才被排除，任务阶段仍要核对一次。
        return settle(tx, actor, &task);
    }
    same_task(&task, input.task_version)?;
    if input.decision == Verdict::Keep {
        if excluded(tx, &task.id)?.contains(&report.candidate_id) {
            return Err(rejected("该产品已被风险规则排除，不能留。"));
        }
        let score = scored(tx, &task.id, &report.id)?;
        let failed = listed(&all_gates(&report, score.as_ref()), "exclude");
        if !failed.is_empty() {
            return Err(rejected(format!("门禁未通过，不能留：{failed}。")));
        }
    }
    if let Some(last) = &previous {
        let updated = tx.execute(
            "UPDATE ops_report_decisions SET deleted = 1, version = version + 1,
                updated_by = ?2, updated_at = ?3
             WHERE uid = ?1 AND version = 1 AND deleted = 0",
            params![last.id, actor.to_string(), now()],
        )?;
        expect_current(updated).map_err(changed)?;
        let before = json!(last);
        let mut after = before.clone();
        after["deleted"] = json!(true);
        let entity = ("ops_report_decisions", last.id.as_str(), 2);
        audit::updated(tx, actor, entity, &before, &after)?;
    }
    let id = new_id();
    tx.execute(
        "INSERT INTO ops_report_decisions
            (uid, candidate_id, report_id, decision, reason, updated_by, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id,
            report.candidate_id,
            report.id,
            input.decision.as_str(),
            reason,
            actor.to_string(),
            now()
        ],
    )?;
    let detail = json!({
        "candidateId": report.candidate_id,
        "reportId": report.id,
        "decision": input.decision,
        "reason": reason,
    });
    audit::created_with(tx, actor, ("ops_report_decisions", &id, 1), &detail)?;
    if input.decision == Verdict::Keep {
        let records = param_store::records(tx)?;
        let snapshot = ParamSnapshot::resolve(&records, report.options.ship_on);
        let template = template::load(&records, &snapshot).map_err(rejected)?;
        create_checklist(tx, actor, &template, &id, previous.as_ref())?;
    }
    settle(tx, actor, &task)
}

/// 任务阶段跟随未被排除的产品：都按最新版给出结论后才离开评审。
fn settle(tx: &Transaction<'_>, actor: &Actor, task: &Task) -> Result<()> {
    let excluded = excluded(tx, &task.id)?;
    let mut verdicts = Vec::new();
    for candidate in candidates::list(tx, &task.id)? {
        if excluded.contains(&candidate.id) {
            continue;
        }
        let Some(decision) = active(tx, &candidate.id)? else {
            return Ok(());
        };
        if latest(tx, &candidate.id)?.is_some_and(|last| last.id != decision.report_id) {
            return Ok(());
        }
        verdicts.push((decision.decision, finalized(tx, &candidate.id)?));
    }
    let any = |verdict| verdicts.iter().any(|(known, _)| *known == verdict);
    let path: &[Stage] = if any(Verdict::Keep) {
        &[Stage::Kept, Stage::Vetting]
    } else if any(Verdict::Undecided) {
        &[Stage::Undecided]
    } else {
        &[Stage::Dropped]
    };
    let mut task = task.clone();
    for stage in path {
        if task.status.next().contains(stage) {
            task = tasks::advance_in(tx, actor, &task.id, task.version, *stage)?;
        }
    }
    // 留下的都已定款，且没有待定的产品，任务才结束。
    let done = verdicts
        .iter()
        .all(|(verdict, finalized)| *verdict == Verdict::Drop || *finalized);
    if any(Verdict::Keep) && done {
        tasks::finalize_in(tx, actor, &task.id, task.version)?;
    }
    Ok(())
}

// ---------- 排雷清单 ----------

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VettingItem {
    pub id: String,
    pub version: i64,
    pub code: String,
    pub label: String,
    pub done: bool,
    pub note: String,
    pub updated_by: String,
    pub updated_at: String,
}

const VETTING_COLUMNS: &str = "uid, version, code, label, done, note, updated_by, updated_at";

fn vetting_row(r: &Row<'_>) -> rusqlite::Result<VettingItem> {
    Ok(VettingItem {
        id: r.get(0)?,
        version: r.get(1)?,
        code: r.get(2)?,
        label: r.get(3)?,
        done: r.get(4)?,
        note: r.get(5)?,
        updated_by: r.get(6)?,
        updated_at: r.get(7)?,
    })
}

fn checklist(conn: &Connection, decision: Option<&DecisionView>) -> Result<Vec<VettingItem>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {VETTING_COLUMNS} FROM ops_vetting_items
         WHERE decision_id = ?1 AND deleted = 0 ORDER BY id"
    ))?;
    let rows = stmt.query_map([decision.map(|d| &d.id)], vetting_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// 在新一版上重新确认「留」时带上已完成的项。重算利润针对具体一版，须重新完成。
fn create_checklist(
    tx: &Transaction<'_>,
    actor: &Actor,
    template: &Template,
    decision_id: &str,
    previous: Option<&DecisionView>,
) -> Result<()> {
    let carried = checklist(tx, previous)?;
    for item in &template.items {
        let kept = carried
            .iter()
            .find(|old| old.code == item.code && item.code != RECALCULATE);
        let (done, note) = kept.map_or((false, ""), |old| (old.done, old.note.as_str()));
        let id = new_id();
        tx.execute(
            "INSERT INTO ops_vetting_items
                (uid, decision_id, code, label, done, note, updated_by, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id,
                decision_id,
                item.code,
                item.label,
                done,
                note,
                actor.to_string(),
                now()
            ],
        )?;
        let detail = json!({
            "decisionId": decision_id,
            "code": item.code,
            "done": done,
            "note": note,
        });
        audit::created_with(tx, actor, ("ops_vetting_items", &id, 1), &detail)?;
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VettingInput {
    pub id: String,
    /// 读取时的版本。
    pub version: i64,
    pub done: bool,
    pub note: String,
}

pub fn update_vetting(conn: &mut Connection, actor: &Actor, input: &VettingInput) -> Result<()> {
    actor
        .require_human("更新排雷清单")
        .map_err(vetting_rejected)?;
    let note = input.note.trim();
    if !note.is_empty() && !text_ok(note, 1000) {
        return Err(vetting_rejected("备注不能超过 1000 字或包含凭据。"));
    }
    transact(conn, |tx| {
        let read = || {
            tx.query_row(
                &format!(
                    "SELECT {VETTING_COLUMNS} FROM ops_vetting_items
                     WHERE uid = ?1 AND deleted = 0
                       AND decision_id IN (SELECT uid FROM ops_report_decisions WHERE deleted = 0)"
                ),
                [&input.id],
                vetting_row,
            )
            .optional()
        };
        let before = read()?.ok_or_else(|| changed("清单已更新，请刷新后重试。"))?;
        let report: String = tx.query_row(
            "SELECT r.uid FROM ops_reports r
             JOIN ops_report_decisions d ON d.candidate_id = r.candidate_id
             JOIN ops_vetting_items i ON i.decision_id = d.uid
             WHERE i.uid = ?1 ORDER BY r.report_no DESC LIMIT 1",
            [&input.id],
            |r| r.get(0),
        )?;
        Target::open(tx, &report)?;
        if before.version != input.version {
            return Err(changed("清单已更新，请刷新后重试。"));
        }
        if input.done && before.code == RECALCULATE && note.is_empty() {
            return Err(vetting_rejected("请填写备注，写明按哪一版报告核对了利润。"));
        }
        if before.done == input.done && before.note == note {
            return Ok(());
        }
        let updated = tx.execute(
            "UPDATE ops_vetting_items SET done = ?3, note = ?4, version = version + 1,
                updated_by = ?5, updated_at = ?6
             WHERE uid = ?1 AND version = ?2 AND deleted = 0",
            params![
                input.id,
                input.version,
                input.done,
                note,
                actor.to_string(),
                now()
            ],
        )?;
        expect_current(updated).map_err(changed)?;
        let after = read()?.ok_or_else(|| changed("清单已更新，请刷新后重试。"))?;
        let entity = ("ops_vetting_items", after.id.as_str(), after.version);
        audit::updated(tx, actor, entity, &before, &after)?;
        Ok(())
    })
}

// ---------- 定款 ----------

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Blocker {
    pub code: &'static str,
    pub message: String,
}

/// 定款规则要用的报告状态。读出来之后规则不再访问数据库。
pub(super) struct State {
    pub(super) report_id: String,
    pub(super) lock: Option<&'static str>,
    pub(super) stage: Stage,
    pub(super) stale: bool,
    pub(super) decision: Option<DecisionView>,
    pub(super) vetting: Vec<VettingItem>,
    pub(super) template: std::result::Result<Template, String>,
    /// G1–G9。
    pub(super) gates: Vec<GateView>,
}

impl State {
    pub(super) fn read(tx: &Transaction<'_>, target: &Target, gates: &[GateView]) -> Result<Self> {
        let records = param_store::records(tx)?;
        let snapshot = ParamSnapshot::resolve(&records, target.report.options.ship_on);
        let decision = active(tx, &target.report.candidate_id)?;
        Ok(Self {
            report_id: target.report.id.clone(),
            lock: target.lock(),
            stage: target.task.status,
            stale: is_stale(tx, target)?,
            vetting: checklist(tx, decision.as_ref())?,
            decision,
            template: template::load(&records, &snapshot),
            gates: gates.to_vec(),
        })
    }

    /// 还不能定款的原因，空列表才能定款。对标竞品在提交时另外核对。
    pub(super) fn blockers(&self, plan: Option<&FirstBatch>) -> Vec<Blocker> {
        let mut blockers = Vec::new();
        let mut add = |code, message: String| blockers.push(Blocker { code, message });
        if let Some(reason) = self.lock {
            add("locked", reason.into());
        }
        match &self.decision {
            Some(last) if last.decision != Verdict::Keep => {
                add("notKept", "当前结论不是「留」。".into());
            }
            Some(last) if last.report_id != self.report_id => add(
                "notKept",
                format!(
                    "「留」是按第 {} 版给出的，请在本版重新给出结论。",
                    last.report_no
                ),
            ),
            Some(_) if self.stage != Stage::Vetting => add(
                "stage",
                "任务还没有进入排雷，请先给其余产品的最新版给出结论。".into(),
            ),
            Some(_) => {}
            None => add("notKept", "还没有给出「留」的结论。".into()),
        }
        if self.stale {
            add("stale", "数据或参数已变化，请先生成新版本。".into());
        }
        let open = self.vetting.iter().filter(|item| !item.done).count();
        if open > 0 {
            add("checklist", format!("排雷清单还有 {open} 项未完成。"));
        }
        let (score, gates): (Vec<_>, Vec<_>) = self
            .gates
            .iter()
            .cloned()
            .partition(|view| view.gate == "G8");
        for (code, status, label) in [
            ("gateFailed", "exclude", "门禁未通过"),
            ("gatePending", "pending", "门禁待处理"),
        ] {
            let names = listed(&gates, status);
            if !names.is_empty() {
                add(code, format!("{label}：{names}。"));
            }
        }
        for view in score.iter().filter(|view| view.status != "pass") {
            add(
                "score",
                format!("综合评分未通过：{}", view.reasons.join("")),
            );
        }
        if let Err(reason) = &self.template {
            add("template", reason.clone());
        }
        match plan {
            None => add("planMissing", handoff::MISSING.into()),
            Some(plan) => {
                if plan.stale {
                    add(
                        "planStale",
                        "首批备货方案保存后数据或参数有变化，请重新保存方案。".into(),
                    );
                }
                // 币种不同时无法比较，同样不放行。
                if plan.peak.currency != plan.cap.currency || plan.peak.amount > plan.cap.amount {
                    add(
                        "planOverCap",
                        format!(
                            "首批资金占用最高点 {} 超过上限 {}，不能定款。",
                            amount(plan.peak),
                            amount(plan.cap)
                        ),
                    );
                } else if !plan.finalizable {
                    add(
                        "planNotFinalizable",
                        format!("首批备货方案还不能定款：{}", plan.reasons.join("；")),
                    );
                }
            }
        }
        blockers
    }
}

fn amount(money: Money) -> String {
    format!("{} {}", d(money.amount), money.currency)
}

/// 处于某个状态的门禁名称。
fn listed(gates: &[GateView], status: &str) -> String {
    let names: Vec<String> = gates
        .iter()
        .filter(|view| view.status == status)
        .map(|view| format!("{} {}", view.gate, view.label))
        .collect();
    names.join("、")
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompetitorInput {
    pub asin: String,
    pub reason: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FinalizeInput {
    pub report_id: String,
    /// 读取时的任务版本。
    pub task_version: i64,
    pub competitors: Vec<CompetitorInput>,
    pub reason: String,
    pub owner_confirmed: bool,
}

/// 对标竞品只能从本版的样本里选，每个写明理由。
fn pick_competitors(
    template: &Template,
    sample: &Value,
    chosen: &[CompetitorInput],
) -> std::result::Result<Value, String> {
    let (min, max) = (template.competitor_min, template.competitor_max);
    if !(min..=max).contains(&chosen.len()) {
        return Err(format!(
            "请选 {min} 到 {max} 个对标竞品，现在是 {} 个。",
            chosen.len()
        ));
    }
    let known = sample["competitors"].as_array();
    let mut seen = BTreeSet::new();
    chosen
        .iter()
        .map(|item| {
            let row = known
                .into_iter()
                .flatten()
                .find(|row| row["asin"] == item.asin.as_str())
                .ok_or("有竞品不在本版的样本里，请重新选择。")?;
            if !seen.insert(&item.asin) {
                return Err("对标竞品不能重复。".into());
            }
            Ok(json!({
                "asin": item.asin,
                "title": row["title"],
                "reason": review_reason(&item.reason, "竞品的入选理由")?,
            }))
        })
        .collect()
}

/// 核对全部条件后定款，保存对标竞品和首批备货方案。
pub fn finalize(
    conn: &mut Connection,
    store: &impl OwnerStore,
    actor: &Actor,
    input: &FinalizeInput,
) -> Result<()> {
    transact(conn, |tx| {
        let candidate_id = super::find(tx, &input.report_id)?.candidate_id;
        let plan = handoff::first_batch(tx, &candidate_id)?;
        finalize_in(tx, actor, access(tx, store)?, input, plan.as_ref())
    })
}

pub(crate) fn finalize_in(
    tx: &Transaction<'_>,
    actor: &Actor,
    access: Access,
    input: &FinalizeInput,
    plan: Option<&FirstBatch>,
) -> Result<()> {
    actor.require_human("定款").map_err(blocked)?;
    require_owner(access, input.owner_confirmed)?;
    let reason = review_reason(&input.reason, "定款理由").map_err(blocked)?;
    let target = Target::read(tx, &input.report_id)?;
    same_task(&target.task, input.task_version)?;
    let score = scored(tx, &target.task.id, &target.report.id)?;
    let gates = all_gates(&target.report, score.as_ref());
    let state = State::read(tx, &target, &gates)?;
    let messages: Vec<String> = state
        .blockers(plan)
        .into_iter()
        .map(|blocker| blocker.message)
        .collect();
    let (true, Some(plan), Ok(template)) = (messages.is_empty(), plan, &state.template) else {
        return Err(blocked(format!("还不能定款：{}", messages.join(""))));
    };
    let sample = &target.report.content["sample"];
    let competitors = pick_competitors(template, sample, &input.competitors).map_err(blocked)?;
    let Target { report, task, .. } = target;
    record_finalization(tx, actor, &report.id, plan, &competitors, &reason)?;
    settle(tx, actor, &task)
}

/// 只保存交接内容，条件由 [`finalize_in`] 核对。
pub(crate) fn record_finalization(
    tx: &Transaction<'_>,
    actor: &Actor,
    report_id: &str,
    plan: &FirstBatch,
    competitors: &Value,
    reason: &str,
) -> Result<()> {
    let candidate_id = super::find(tx, report_id)?.candidate_id;
    require_reference(tx, "ops_calculations", Some(&plan.calculation_id))?;
    let id = new_id();
    tx.execute(
        "INSERT INTO ops_finalizations
            (uid, candidate_id, report_id, plan_calculation_id, competitors, plan, reason,
             updated_by, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            id,
            candidate_id,
            report_id,
            plan.calculation_id,
            competitors.to_string(),
            plan.view().to_string(),
            reason,
            actor.to_string(),
            now()
        ],
    )?;
    let detail = json!({
        "candidateId": candidate_id,
        "reportId": report_id,
        "planCalculationId": plan.calculation_id,
        "competitors": competitors,
        "reason": reason,
    });
    audit::created_with(tx, actor, ("ops_finalizations", &id, 1), &detail)?;
    Ok(())
}

pub(super) fn finalization(conn: &Connection, candidate_id: &str) -> Result<Option<Value>> {
    let row = conn
        .query_row(
            "SELECT f.report_id, r.report_no, f.reason, f.competitors, f.plan, f.updated_by,
                    f.updated_at
             FROM ops_finalizations f JOIN ops_reports r ON r.uid = f.report_id
             WHERE f.candidate_id = ?1 AND f.deleted = 0",
            [candidate_id],
            |r| {
                Ok((
                    json!({
                        "reportId": r.get::<_, String>(0)?,
                        "reportNo": r.get::<_, i64>(1)?,
                        "reason": r.get::<_, String>(2)?,
                        "finalizedBy": r.get::<_, String>(5)?,
                        "finalizedAt": r.get::<_, String>(6)?,
                    }),
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            },
        )
        .optional()?;
    let Some((mut view, competitors, plan)) = row else {
        return Ok(None);
    };
    view["competitors"] = serde_json::from_str(&competitors).map_err(crate::json_error)?;
    view["plan"] = serde_json::from_str(&plan).map_err(crate::json_error)?;
    Ok(Some(view))
}

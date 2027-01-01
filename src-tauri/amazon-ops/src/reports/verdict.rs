//! 留/砍/待定、定款前排雷清单和定款交接（需求-01 F4）。
//!
//! 能不能选「留」、能不能定款由 [`State`] 统一计算：读取报告时列给人看，提交时在写事务里再算一遍。
//! 任务阶段由 [`settle`] 统一推进：保存结论、定款和风险排除结果变化都走这一处。

use std::collections::BTreeSet;

use amazon_core::ParamSnapshot;
use chrono::NaiveDate;
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::handoff;
use super::template::{self, Template, RECALCULATE};
use super::{
    access, all_gates, changed, content, finalized, is_stale, latest, risks, scored, task_lock,
    transact, Access, Error, GateView, Result, Stored, Target, RESCORE,
};
use crate::candidates::{self, Candidate};
use crate::params as param_store;
use crate::rates::OwnerStore;
use crate::replenish::Finalizable;
use crate::shortlist::{review_reason, RiskReview};
use crate::tasks::{self, Stage, Task};
use crate::tools::text_ok;
use crate::{audit, expect_current, new_id, now, require_reference, Actor};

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
    let refused = |message: &str| Error::new("OPS_OWNER_REQUIRED", message);
    Err(match access {
        Access::Owner => return Ok(()),
        Access::Unbound if confirmed => return Ok(()),
        Access::Unbound => {
            refused("本机还没有绑定负责人，请先确认你是负责人。").at("ownerConfirmed")
        }
        Access::Member => refused("本机不是绑定的负责人，不能给结论和定款。"),
        Access::Unavailable => refused("读不到负责人身份，请检查系统钥匙串后重试。"),
    })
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
    /// 读取时的结论，还没有结论时为空。
    pub decision_id: Option<String>,
    pub owner_confirmed: bool,
}

/// 负责人给出留/砍/待定。「留」同时生成排雷清单；任务阶段随全部产品的结论变化。
pub fn conclude(
    conn: &mut Connection,
    store: &impl OwnerStore,
    actor: &Actor,
    input: &ConcludeInput,
    today: NaiveDate,
) -> Result<()> {
    transact(conn, |tx| {
        conclude_in(tx, actor, access(tx, store)?, input, today)
    })
}

pub(crate) fn conclude_in(
    tx: &Transaction<'_>,
    actor: &Actor,
    access: Access,
    input: &ConcludeInput,
    today: NaiveDate,
) -> Result<()> {
    actor.require_human("评审结论").map_err(rejected)?;
    require_owner(access, input.owner_confirmed)?;
    let reason = review_reason(&input.reason, "结论理由")
        .map_err(|message| rejected(message).at("reason"))?;
    let target = Target::open(tx, &input.report_id)?;
    let previous = active(tx, &target.report.candidate_id)?;
    let unchanged = previous.as_ref().is_some_and(|last| {
        last.report_id == target.report.id
            && last.decision == input.decision
            && last.reason == reason
    });
    if !unchanged {
        same_task(&target.task, input.task_version)?;
        // 结论没有带动任务阶段时任务版本不变，另一个窗口刚给的结论要单独核对。
        if previous.as_ref().map(|last| &last.id) != input.decision_id.as_ref() {
            return Err(changed("结论已被更新，请刷新后重试。"));
        }
    }
    if input.decision == Verdict::Keep {
        let score = scored(tx, &target.task.id, &target.report.id)?;
        let blockers = State::read(tx, &target, score.as_ref(), today)?.keep_blockers();
        if !blockers.is_empty() {
            return Err(rejected(sentences(&blockers)).at("decision"));
        }
    }
    let Target { report, task, .. } = target;
    if unchanged {
        // 不另存结论。风险规则可能在这之后换了生效期，任务阶段仍要核对一次。
        return settle(tx, actor, &task, today);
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
        let last_keep = history(tx, &report.candidate_id)?
            .into_iter()
            .find(|last| last.decision == Verdict::Keep);
        create_checklist(tx, actor, &template, (&id, &report.id), last_keep.as_ref())?;
    }
    settle(tx, actor, &task, today)
}

/// 任务里各产品的结论。
struct Tally {
    /// 计入阶段的结论，以及是否已定款。
    verdicts: Vec<(Verdict, bool)>,
    /// 还有产品没有在最新版上给出结论。
    open: bool,
    /// 有产品在评审中被排除，之后还能重新放行，负责人也没有对它选「砍」。
    waiting: bool,
}

fn tally(conn: &Connection, task: &Task, risks: &RiskReview) -> Result<Tally> {
    let mut tally = Tally {
        verdicts: Vec::new(),
        open: false,
        waiting: false,
    };
    for Candidate { id, .. } in candidates::list(conn, &task.id)? {
        // 先看定款：定款后才被排除的产品，结论不再变。
        if finalized(conn, &id)? {
            tally.verdicts.push((Verdict::Keep, true));
            continue;
        }
        let report = latest(conn, &id)?.map(|report| report.id);
        let decision = active(conn, &id)?
            .filter(|last| report.as_ref() == Some(&last.report_id))
            .map(|last| last.decision);
        match decision {
            Some(Verdict::Drop) => tally.verdicts.push((Verdict::Drop, false)),
            _ if risks.excludes(&id) => tally.waiting |= report.is_some() && !risks.rules_out(&id),
            Some(verdict) => tally.verdicts.push((verdict, false)),
            None => tally.open = true,
        }
    }
    Ok(tally)
}

/// 任务阶段跟随各产品在最新版上的结论，未被排除的都给出结论后才离开评审。
/// 任务已暂停、有异常或不在评审时不动，恢复时再核对。
pub(super) fn settle(
    tx: &Transaction<'_>,
    actor: &Actor,
    task: &Task,
    today: NaiveDate,
) -> Result<()> {
    if task_lock(task).is_some() {
        return Ok(());
    }
    let Tally {
        verdicts,
        open,
        waiting,
    } = tally(tx, task, &risks(tx, &task.id, today)?)?;
    if open {
        return Ok(());
    }
    let any = |verdict| verdicts.iter().any(|(known, _)| *known == verdict);
    let path: &[Stage] = if any(Verdict::Keep) {
        &[Stage::Kept, Stage::Vetting]
    } else if any(Verdict::Undecided) {
        &[Stage::Undecided]
    } else if waiting || verdicts.is_empty() {
        // 已砍不能撤回。产品只是被排除、还能重新放行时，等负责人明确选「砍」。
        &[]
    } else {
        &[Stage::Dropped]
    };
    let mut task = task.clone();
    for stage in path {
        if task.status.next().contains(stage) {
            task = tasks::advance_in(tx, actor, &task.id, task.version, *stage)?;
        }
    }
    // 留下的都已定款，且没有待定或还能重新放行的产品，任务才结束。
    let done = verdicts
        .iter()
        .all(|(verdict, finalized)| *verdict == Verdict::Drop || *finalized);
    if any(Verdict::Keep) && done && !waiting {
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

/// 从最近一次「留」带上已完成的项，中间改过「待定」「砍」也一样。
/// 重算利润针对具体一版，换了版本须重新完成。
fn create_checklist(
    tx: &Transaction<'_>,
    actor: &Actor,
    template: &Template,
    (decision_id, report_id): (&str, &str),
    last_keep: Option<&DecisionView>,
) -> Result<()> {
    let carried = checklist(tx, last_keep)?;
    let same_report = last_keep.is_some_and(|last| last.report_id == report_id);
    for item in &template.items {
        // 同一项的要求也可能提高，例如从三家拿样改为五家，旧备注和勾选不能作为新依据。
        let kept = carried.iter().find(|old| {
            old.code == item.code
                && old.label == item.label
                && (same_report || item.code != RECALCULATE)
        });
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
        return Err(vetting_rejected("备注不能超过 1000 字或包含凭据。").at("note"));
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
            "SELECT d.report_id FROM ops_report_decisions d
             JOIN ops_vetting_items i ON i.decision_id = d.uid
             WHERE i.uid = ?1",
            [&input.id],
            |r| r.get(0),
        )?;
        Target::open(tx, &report)?;
        if before.version != input.version {
            return Err(changed("清单已更新，请刷新后重试。"));
        }
        if input.done && before.code == RECALCULATE && note.is_empty() {
            let message = "请填写备注，写明按哪一版报告核对了利润。";
            return Err(vetting_rejected(message).at("note"));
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

fn sentences(blockers: &[Blocker]) -> String {
    blockers.iter().map(|b| b.message.as_str()).collect()
}

/// 选「留」和定款要用的报告状态。读出来之后规则不再访问数据库。
pub(super) struct State {
    report_id: String,
    latest: bool,
    finalized: bool,
    lock: Option<&'static str>,
    stage: Stage,
    /// 当天的风险规则排除了该产品。
    excluded: bool,
    /// 发货日的门禁通过后，今天的规则仍可能要求人工判定。
    risk_pending: bool,
    pub(super) ship_passed: bool,
    pub(super) stale: bool,
    /// 见 [`Target::rescore`]。
    pub(super) rescore: bool,
    /// 任务里还有产品没有在最新版上给出结论。
    open: bool,
    pub(super) decision: Option<DecisionView>,
    pub(super) vetting: Vec<VettingItem>,
    pub(super) template: std::result::Result<Template, String>,
    /// G1–G9。
    pub(super) gates: Vec<GateView>,
}

impl State {
    pub(super) fn read(
        tx: &Transaction<'_>,
        target: &Target,
        score: Option<&param_store::CalculationRecord>,
        today: NaiveDate,
    ) -> Result<Self> {
        let Target { report, task, .. } = target;
        let records = param_store::records(tx)?;
        let snapshot = ParamSnapshot::resolve(&records, report.options.ship_on);
        let decision = active(tx, &report.candidate_id)?;
        let rescore = target.rescore(score, &snapshot);
        let risks = risks(tx, &task.id, today)?;
        Ok(Self {
            report_id: report.id.clone(),
            latest: target.latest,
            finalized: target.finalized,
            lock: target.lock(),
            stage: task.status,
            excluded: target.changing() && risks.excludes(&report.candidate_id),
            risk_pending: target.changing() && risks.pending_for(&report.candidate_id),
            ship_passed: target.changing() && report.options.ship_on < today,
            stale: is_stale(tx, target)?,
            rescore,
            open: tally(tx, task, &risks)?.open,
            vetting: checklist(tx, decision.as_ref())?,
            decision,
            template: template::load(&records, &snapshot),
            gates: all_gates(report, score, rescore),
        })
    }

    /// 选「留」和定款共同的前提。产品被排除后不再生成新版本，所以不提示另外两条。
    fn limits(&self, action: &str) -> Vec<Blocker> {
        let mut limits = Vec::new();
        let mut add = |code, message: String| limits.push(Blocker { code, message });
        if self.excluded {
            let message = format!("该产品已被风险规则排除，不能{action}。");
            add("excluded", message);
            return limits;
        }
        if self.risk_pending {
            add(
                "riskPending",
                format!("按今天的规则还有风险待处理，请先在选品简化表核对后再{action}。"),
            );
        }
        if self.ship_passed {
            let message = "计划发货日已过，请按新的发货日生成新版本。";
            add("shipPassed", message.into());
        }
        if self.stale {
            add("stale", "数据或参数已变化，请先生成新版本。".into());
        }
        limits
    }

    /// 现在不能选「留」的原因。整张结论表单都不能用时见 `lock`。
    pub(super) fn keep_blockers(&self) -> Vec<Blocker> {
        if self.lock.is_some() {
            return Vec::new();
        }
        let mut blockers = self.limits("选「留」");
        let mut add = |code, message: String| blockers.push(Blocker { code, message });
        if self.rescore {
            add("score", RESCORE.into());
        }
        let failed = listed(&self.gates, "exclude");
        if !failed.is_empty() {
            let message = format!("门禁未通过，不能选「留」：{failed}。");
            add("gateFailed", message);
        }
        if let Err(reason) = &self.template {
            add("template", reason.clone());
        }
        blockers
    }

    /// 还不能定款的原因，空列表才能定款。`plan` 是首批方案不能用的原因。
    /// 对标竞品在提交时另外核对。
    pub(super) fn blockers(&self, plan: Option<Blocker>) -> Vec<Blocker> {
        let mut blockers = Vec::new();
        if let Some(reason) = self.lock {
            blockers.push(Blocker {
                code: "locked",
                message: reason.into(),
            });
            // 旧版上什么都做不了，其余原因要到最新版上看；已定款的产品不再核对条件。
            if !self.latest || self.finalized {
                return blockers;
            }
        }
        blockers.extend(self.limits("定款"));
        let mut add = |code, message: String| blockers.push(Blocker { code, message });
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
            Some(_) if self.stage != Stage::Vetting && !self.excluded => {
                // 风险规则换到下一段生效期时没有写入，其余产品被排除后阶段还没核对过。
                let next = if self.open {
                    "请先给其余产品的最新版给出结论"
                } else {
                    "请再保存一次本产品的结论"
                };
                add("stage", format!("任务还没有进入排雷，{next}。"));
            }
            Some(_) => {}
            None => add("notKept", "还没有给出「留」的结论。".into()),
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
        blockers.extend(plan);
        blockers
    }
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
    /// 负责人在页面上看到的那份首批方案。
    pub plan_calculation_id: String,
    pub competitors: Vec<CompetitorInput>,
    pub reason: String,
    pub owner_confirmed: bool,
}

/// 对标竞品只能从本版的样本里选，每个写明理由。
fn pick_competitors(
    template: &Template,
    sample: &Value,
    chosen: &[CompetitorInput],
) -> Result<Value> {
    let refused = |message: &str| blocked(message).at("competitors");
    let (min, max) = (template.competitor_min, template.competitor_max);
    if !(min..=max).contains(&chosen.len()) {
        return Err(refused(&format!(
            "请选 {min} 到 {max} 个对标竞品，现在是 {} 个。",
            chosen.len()
        )));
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
                .ok_or_else(|| refused("有竞品不在本版的样本里，请重新选择。"))?;
            if !seen.insert(&item.asin) {
                return Err(refused("对标竞品不能重复。"));
            }
            let reason = review_reason(&item.reason, "竞品的入选理由")
                .map_err(|message| blocked(message).at(format!("{}-reason", item.asin)))?;
            Ok(json!({ "asin": item.asin, "title": row["title"], "reason": reason }))
        })
        .collect()
}

/// 全部条件都满足时，定款要写入的内容。
struct Ready {
    report: Stored,
    task: Task,
    plan: Value,
    competitors: Value,
    reason: String,
}

/// 逐条核对定款条件。首批方案只看保存的结果，按当天重算见 [`Finalizable`]。
fn ready(
    tx: &Transaction<'_>,
    actor: &Actor,
    access: Access,
    input: &FinalizeInput,
    today: NaiveDate,
) -> Result<Ready> {
    actor.require_human("定款").map_err(blocked)?;
    require_owner(access, input.owner_confirmed)?;
    let reason = review_reason(&input.reason, "定款理由")
        .map_err(|message| blocked(message).at("reason"))?;
    let target = Target::read(tx, &input.report_id)?;
    same_task(&target.task, input.task_version)?;
    let score = scored(tx, &target.task.id, &target.report.id)?;
    let state = State::read(tx, &target, score.as_ref(), today)?;
    let Target { report, task, .. } = target;
    let (plan, blocker) = handoff::first_batch(tx, &task, &report.candidate_id, today)?;
    // 负责人按页面上的数字确认，之后另存的方案要先看过。
    let current = plan.as_ref().map(|plan| &plan["calculationId"]);
    if current.is_some_and(|id| *id != input.plan_calculation_id) {
        return Err(changed("首批方案已另存一份，请核对最新的方案后再定款。"));
    }
    let blockers = state.blockers(blocker);
    let (true, Some(plan), Ok(template)) = (blockers.is_empty(), plan, &state.template) else {
        return Err(blocked(format!("还不能定款：{}", sentences(&blockers))));
    };
    let sample = &content(tx, &report.id)?["sample"];
    let competitors = pick_competitors(template, sample, &input.competitors)?;
    Ok(Ready {
        report,
        task,
        plan,
        competitors,
        reason,
    })
}

/// 核对全部条件后定款，保存对标竞品和首批方案。
/// 方案按当天重算可能要几秒，所以放在事务外；写入前在同一事务里再核对一遍。
/// `today` 取本地日期，写入前重新取一次，重算期间过了零点就按新的一天核对。
pub fn finalize(
    conn: &mut Connection,
    store: &impl OwnerStore,
    actor: &Actor,
    input: &FinalizeInput,
    today: impl Fn() -> NaiveDate,
) -> Result<()> {
    let started = today();
    let Ready { report, task, .. } = {
        let tx = conn.transaction()?;
        ready(&tx, actor, access(&tx, store)?, input, started)?
    };
    let checked = Finalizable::check(conn, &task.id, &report.candidate_id, started)?;
    transact(conn, |tx| {
        finalize_in(tx, actor, access(tx, store)?, input, &checked, today())
    })
}

/// `checked` 是同一候选在事务外重算过的方案，之后有更新就不写入。
pub(crate) fn finalize_in(
    tx: &Transaction<'_>,
    actor: &Actor,
    access: Access,
    input: &FinalizeInput,
    checked: &Finalizable,
    today: NaiveDate,
) -> Result<()> {
    let ready = ready(tx, actor, access, input, today)?;
    let calculation_id = checked.confirm(tx, today)?;
    record_finalization(
        tx,
        actor,
        &ready.report.id,
        &calculation_id,
        &ready.plan,
        &ready.competitors,
        &ready.reason,
    )?;
    settle(tx, actor, &ready.task, today)
}

/// 只保存交接内容，条件由 [`finalize_in`] 核对。
pub(crate) fn record_finalization(
    tx: &Transaction<'_>,
    actor: &Actor,
    report_id: &str,
    calculation_id: &str,
    plan: &Value,
    competitors: &Value,
    reason: &str,
) -> Result<()> {
    let candidate_id = super::find(tx, report_id)?.candidate_id;
    require_reference(tx, "ops_calculations", Some(calculation_id))?;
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
            calculation_id,
            competitors.to_string(),
            plan.to_string(),
            reason,
            actor.to_string(),
            now()
        ],
    )?;
    let detail = json!({
        "candidateId": candidate_id,
        "reportId": report_id,
        "planCalculationId": calculation_id,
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

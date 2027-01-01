//! 报告段落作为待人工审阅的建议保存，每次重跑独立留存。仅保存分析文字、
//! 六项理由和可核对的引用；渲染报告时由平台提取数字。

use super::{
    cache, evidence_missing, invalid, playbook::SECTIONS, submit, text_ok, work, Caller, Input,
    Result, ToolError,
};
use crate::{
    suggestions::{self, Basis, NewSuggestion, Suggestion},
    tasks::{Stage, Task},
};
use rusqlite::{params, OptionalExtension, Transaction};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub(super) use crate::shortlist::CHECK_CODES as CHECKS;

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Section {
    task_id: String,
    lease_id: String,
    candidate_id: String,
    /// product、cost、competition、lifecycle、ip 或 reviews。
    section: String,
    /// 仅分析文字，最多 3000 字。数字通过引用由平台呈现。
    analysis: String,
    /// 与候选相关的证据编号，1–20 条。
    evidence_ids: Vec<String>,
    /// 该候选的有效成本试算编号。cost 段至少引用一条，还可以同时引用首批方案，其他段可选。
    #[serde(default)]
    calculation_ids: Vec<String>,
    /// 仅 product 必填，键为 essential、lowPrice、niche、lightSmall、singleFunction、imagination。
    checks: Option<BTreeMap<String, Check>>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Check {
    pub(super) passed: bool,
    pub(super) reason: String,
}

pub(super) fn valid_checks(checks: &BTreeMap<String, Check>) -> bool {
    checks.len() == CHECKS.len()
        && CHECKS
            .iter()
            .all(|k| checks.get(*k).is_some_and(|c| prose(&c.reason, 300)))
}

fn prose(value: &str, limit: usize) -> bool {
    text_ok(value, limit) && !value.chars().any(char::is_numeric)
}

// 同一轮报告中的暂停、恢复或租约交接不能使已写的段落丢失；重跑进入报告时另起一轮。
const ROUND: &str = "SELECT max(entity_version) FROM ops_audit_log
        WHERE entity='ops_tasks' AND entity_id=?1 AND action='update'
          AND json_extract(detail,'$.before.status')='shortlisted'
          AND json_extract(detail,'$.after.status')='reporting'";

fn version(tx: &Transaction<'_>, id: &str) -> Result<i64> {
    Ok(tx.query_row(ROUND, [id], |r| r.get(0))?)
}

/// 当前轮次。任务从没进入过报告阶段时为空。
pub(crate) fn round(tx: &Transaction<'_>, id: &str) -> Result<Option<i64>> {
    Ok(tx.query_row(ROUND, [id], |r| r.get(0))?)
}

/// 一个候选在该轮各段落的最新稿；被驳回的不算，也不退回更早的稿子。
pub(crate) fn drafts(
    tx: &Transaction<'_>,
    task_id: &str,
    candidate_id: &str,
    round: i64,
) -> Result<BTreeMap<String, Suggestion>> {
    let mut query = tx.prepare(
        "SELECT max(uid) FROM ops_suggestions
         WHERE task_id=?1 AND kind='selection.reportSection' AND deleted=0
           AND json_extract(params,'$.candidateId')=?2
           AND json_extract(params,'$.reportVersion')=?3
         GROUP BY json_extract(params,'$.section')",
    )?;
    let ids = query
        .query_map(params![task_id, candidate_id, round], |r| {
            r.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut drafts = BTreeMap::new();
    for id in ids {
        let draft = suggestions::get(tx, &id)?;
        if draft.status != "rejected" {
            if let Some(section) = draft.params["section"].as_str() {
                drafts.insert(section.to_string(), draft);
            }
        }
    }
    Ok(drafts)
}

fn calculation_missing() -> ToolError {
    ToolError::new(
        "calculation_missing",
        "请引用该候选至少一份含有效结果的成本试算。",
    )
}

// 兼容只有部分渠道能算出成本的矩阵，拒绝历史上整张表都缺价的记录。
fn has_usable_cost(output: &Value) -> bool {
    let Some(rows) = output["rows"].as_array() else {
        return false;
    };
    rows.iter()
        .flat_map(|row| [&row["offPeak"], &row["peak"]])
        .any(|cell| {
            cell.get("error").is_none()
                && cell["grossMargin"]
                    .as_str()
                    .is_some_and(|value| rust_decimal::Decimal::from_str_exact(value).is_ok())
        })
}

fn validate_basis(
    tx: &Transaction<'_>,
    task_id: &str,
    candidate_id: &str,
    section: &str,
    basis: &Basis,
) -> Result<()> {
    if basis.evidence.is_empty() || basis.evidence.len() > 20 || basis.calculations.len() > 20 {
        return Err(invalid(
            "evidenceIds 需要 1–20 条，calculationIds 最多 20 条。",
        ));
    }
    for id in &basis.evidence {
        submit::linked(tx, task_id, candidate_id, id)?;
        cache::verified(tx, task_id, id)?;
    }
    let mut estimated = false;
    for id in &basis.calculations {
        // 首批方案只补充成本段，不能代替成本试算。
        let (kind, input, output): (String, String, String) = tx
            .query_row(
                "SELECT kind, input, output FROM ops_calculations WHERE uid=?1 AND task_id=?2
                   AND (kind='cost.estimate' OR (kind='replenish.firstBatch' AND ?4='cost'))
                   AND deleted=0 AND json_extract(input,'$.candidateId')=?3",
                params![id, task_id, candidate_id, section],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?
            .ok_or_else(evidence_missing)?;
        if kind == "cost.estimate" {
            let output: Value = serde_json::from_str(&output).map_err(|_| calculation_missing())?;
            if !has_usable_cost(&output) {
                return Err(calculation_missing());
            }
            estimated = true;
        }
        // 复核试算当时引用的原始证据，不使用后来覆盖的指标或最新费率替代。
        let input: Value = serde_json::from_str(&input).map_err(|_| evidence_missing())?;
        let metrics = input["metrics"]
            .as_array()
            .filter(|m| !m.is_empty())
            .ok_or_else(evidence_missing)?;
        let mut verified = std::collections::BTreeSet::new();
        for metric in metrics {
            let source = metric["origin"]["evidenceId"]
                .as_str()
                .ok_or_else(evidence_missing)?;
            if verified.insert(source) {
                cache::verified(tx, task_id, source)?;
            }
        }
    }
    if section == "cost" && !estimated {
        return Err(calculation_missing());
    }
    Ok(())
}

pub(super) fn require_complete(
    tx: &Transaction<'_>,
    task: &Task,
    excluded: &BTreeSet<String>,
) -> Result<()> {
    let version = version(tx, &task.id)?;
    // 同一候选、同一段落只认当前轮最新稿。不能用已驳回稿之前的版本凑齐段落。
    let mut query = tx.prepare(
        "WITH latest AS (
            SELECT json_extract(params,'$.candidateId') candidate_id,
                   json_extract(params,'$.section') section, max(uid) draft_id
            FROM ops_suggestions
            WHERE task_id=?1 AND kind='selection.reportSection' AND deleted=0
              AND json_extract(params,'$.reportVersion')=?2
            GROUP BY candidate_id,section
         )
         SELECT c.uid, l.section, l.draft_id FROM ops_candidates c
         LEFT JOIN latest l ON l.candidate_id=c.uid
         WHERE c.task_id=?1 AND c.deleted=0",
    )?;
    let mut rows = query.query(params![task.id, version])?;
    let mut counts = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let candidate: String = row.get(0)?;
        if excluded.contains(&candidate) {
            continue;
        }
        let count = counts.entry(candidate.clone()).or_insert(0usize);
        let Some(section) = row.get::<_, Option<String>>(1)? else {
            continue;
        };
        let draft = suggestions::get(tx, &row.get::<_, String>(2)?)?;
        if draft.status != "rejected" && SECTIONS.contains(&section.as_str()) {
            validate_basis(tx, &task.id, &candidate, &section, &draft.basis)?;
            *count += 1;
        }
    }
    if counts.is_empty() || counts.values().any(|&n| n != SECTIONS.len()) {
        return Err(ToolError::new(
            "report_incomplete",
            "请为未被风险排除的候选补齐本轮报告的六个段落。",
        ));
    }
    Ok(())
}

impl Input for Section {
    fn run(self, tx: &Transaction<'_>, caller: &Caller) -> Result<Value> {
        let (task, _) = work::check(tx, caller, &self.task_id, &self.lease_id)?;
        if task.status != Stage::Reporting {
            return Err(ToolError::new(
                "stage_invalid",
                "请在报告生成阶段提交段落。",
            ));
        }
        if work::report_exclusions(tx, &task.id)?.contains(&self.candidate_id) {
            return Err(ToolError::new(
                "candidate_excluded",
                "该候选已被风险规则排除，不能提交报告。",
            ));
        }
        if !SECTIONS.contains(&self.section.as_str()) || !prose(&self.analysis, 3000) {
            return Err(invalid(
                "按模板填写 section，analysis 只允许不含数字的分析文字。",
            ));
        }
        match (&self.checks, self.section.as_str()) {
            (Some(checks), "product") if valid_checks(checks) => {}
            (None, "product") | (Some(_), _) => {
                return Err(invalid(
                    "仅 product 必须完整填写六项判断，每项附不含数字的理由。",
                ))
            }
            (None, _) => {}
        }
        let basis = Basis {
            evidence: self.evidence_ids,
            calculations: self.calculation_ids,
        };
        validate_basis(tx, &task.id, &self.candidate_id, &self.section, &basis)?;
        let version = version(tx, &task.id)?;
        let input = NewSuggestion {
            task_id: Some(task.id),
            kind: "selection.reportSection".into(),
            params: json!({
                "candidateId":self.candidate_id,"section":self.section,"analysis":self.analysis,
                "checks":self.checks,"reportVersion":version,"templateVersion":1
            }),
            basis,
        };
        let actor = caller.actor();
        // 只对该段落的最新稿去重。修改后再改回原文，要留下新的修订。
        let previous: Option<String> = tx
            .query_row(
                "SELECT uid FROM ops_suggestions
                 WHERE task_id=?1 AND kind=?2 AND deleted=0
                   AND json_extract(params,'$.candidateId')=?3
                   AND json_extract(params,'$.reportVersion')=?4
                   AND json_extract(params,'$.section')=?5
                 ORDER BY uid DESC LIMIT 1",
                params![
                    input.task_id,
                    input.kind,
                    self.candidate_id,
                    version,
                    self.section
                ],
                |r| r.get(0),
            )
            .optional()?;
        let latest = previous.map(|id| suggestions::get(tx, &id)).transpose()?;
        let draft = match latest {
            Some(draft)
                if draft.status == "pending"
                    && draft.updated_by == actor.to_string()
                    && draft.params == input.params
                    && draft.basis == input.basis =>
            {
                draft
            }
            _ => suggestions::insert(tx, &actor, input)?,
        };
        Ok(json!({"draftId":draft.id,"status":draft.status,"reportVersion":version}))
    }
}

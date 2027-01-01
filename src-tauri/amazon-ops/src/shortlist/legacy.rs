//! schema 16 的 P2 建议没有风险行。保留原单和依据，人工明确归属后才允许处理。
//! 新版风险始终使用风险行的版本和参数分级，不能从此入口改判。
use super::{
    candidate_task, db_error, review, review_reason, suggestions, write, Actor, Decision,
    DecisionInput, NewSuggestion, P2Decision, P2DecisionInput, RuleCell, P2_REVIEW_KIND,
};
use rusqlite::{params, Connection};
use serde::Serialize;
use serde_json::json;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyP2 {
    #[serde(skip)]
    pub(super) task_id: String,
    pub id: String,
    pub version: i64,
    pub inconsistent: bool,
    pub candidate_id: Option<String>,
    pub label: String,
    pub evidence_id: Option<String>,
    pub decision: Option<P2Decision>,
    pub reason: Option<String>,
}

// 旧版建议参数允许任意 JSON。没有填写文本编号时，归属以人审时选择的候选为准。
fn assignment(original: Option<&str>) -> Option<&str> {
    original.filter(|id| !id.trim().is_empty())
}

pub(super) fn list(conn: &Connection, task_id: Option<&str>) -> Result<Vec<LegacyP2>, String> {
    // 补资料会生成一张待处理的后续单。只取待处理和明确终判的旧单，不重复计算其历史。
    let mut stmt = conn.prepare(
        "SELECT s.task_id,s.uid,s.version,c.uid,
                CASE WHEN json_type(s.params,'$.code')='text' THEN nullif(trim(json_extract(s.params,'$.code')),'') END,
                e.uid,s.status,s.final_params,s.reason,
                CASE WHEN json_type(s.params,'$.candidateId')='text' THEN json_extract(s.params,'$.candidateId') END,
                coalesce(s.decided_by GLOB 'human:?*' AND length(trim(s.reason))>0,0)
         FROM ops_suggestions s
         LEFT JOIN ops_candidates c ON c.task_id=s.task_id AND c.deleted=0
           AND c.uid=CASE WHEN s.status='modified' THEN json_extract(s.final_params,'$.candidateId')
                         WHEN json_type(s.params,'$.candidateId')='text' THEN json_extract(s.params,'$.candidateId') END
         LEFT JOIN ops_evidence e ON e.task_id=s.task_id AND e.deleted=0
           AND e.uid=json_extract(s.basis,'$.evidence[0]')
         WHERE s.kind=?2 AND s.deleted=0 AND s.task_id IS NOT NULL
           AND (?1 IS NULL OR s.task_id=?1)
           AND (s.status='pending' OR (s.status='modified' AND json_extract(s.final_params,'$.legacyP2')=1
                AND json_extract(s.final_params,'$.decision') IS NOT 'needMoreInfo'))
           AND NOT EXISTS (SELECT 1 FROM ops_candidate_risks r WHERE r.suggestion_id=s.uid)
         ORDER BY s.uid"
    ).map_err(db_error)?;
    let rows = stmt
        .query_map(params![task_id, P2_REVIEW_KIND], |r| {
            let code: Option<String> = r.get(4)?;
            let modified = r.get::<_, String>(6)? == "modified";
            let final_params: Option<String> = r.get(7)?;
            let candidate_id: Option<String> = r.get(3)?;
            let original: Option<String> = r.get(9)?;
            // 导入库可能存在错链。无法核对的旧单阻断报告，不能提示用户覆盖已有终判。
            let mismatch = assignment(original.as_deref())
                .is_some_and(|id| Some(id) != candidate_id.as_deref());
            let decision =
                if modified && !mismatch && candidate_id.is_some() && r.get::<_, bool>(10)? {
                    super::p2_decision(final_params.as_deref())
                } else {
                    None
                };
            let inconsistent = mismatch || (modified && decision.is_none());
            Ok(LegacyP2 {
                task_id: r.get(0)?,
                id: r.get(1)?,
                version: r.get(2)?,
                inconsistent,
                candidate_id: if inconsistent { None } else { candidate_id },
                label: code
                    .as_deref()
                    .map(review::risk_label)
                    .unwrap_or("未记录分类")
                    .into(),
                evidence_id: r.get(5)?,
                decision,
                reason: if inconsistent { None } else { r.get(8)? },
            })
        })
        .map_err(db_error)?;
    rows.collect::<rusqlite::Result<_>>().map_err(db_error)
}

pub(super) fn apply(reviews: &[LegacyP2], candidate_id: &str, cell: &mut RuleCell) {
    for review in reviews
        .iter()
        .filter(|r| r.candidate_id.as_deref() == Some(candidate_id))
    {
        match review.decision {
            Some(P2Decision::Exclude) => {
                cell.status = "exclude";
                cell.reasons
                    .push(format!("历史 P2 已排除：{}", review.label));
            }
            Some(P2Decision::ContinueWithConditions) => {}
            _ => {
                if cell.status == "pass" {
                    cell.status = "pending";
                }
                cell.reasons.push("历史 P2 待判定".into());
            }
        }
    }
}

pub fn decide_legacy_p2(
    conn: &mut Connection,
    actor: &Actor,
    input: P2DecisionInput,
    candidate_id: &str,
) -> Result<suggestions::Suggestion, String> {
    actor.require_human("判定历史 P2 风险")?;
    let reason = review_reason(&input.reason, "判定理由")?;
    write(conn, |tx| {
        let task_id = candidate_task(tx, candidate_id)?;
        let old = suggestions::get(tx, &input.risk_id)?;
        let linked: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM ops_candidate_risks WHERE suggestion_id=?1)",
                [&old.id],
                |r| r.get(0),
            )
            .map_err(db_error)?;
        if linked
            || old.task_id.as_deref() != Some(&task_id)
            || old.kind != P2_REVIEW_KIND
            || old.status != "pending"
            || old.version != input.version
            || assignment(old.params["candidateId"].as_str()).is_some_and(|id| id != candidate_id)
        {
            return Err("历史判定单已处理或与候选不符，请刷新后重试。".into());
        }
        let updated = suggestions::decide_in(
            tx,
            actor,
            DecisionInput {
                id: old.id,
                version: old.version,
                reason,
                decision: Decision::Modify {
                    params: json!({"candidateId":candidate_id,"legacyP2":true,"decision":input.decision}),
                },
            },
        )?;
        if input.decision == P2Decision::NeedMoreInfo {
            suggestions::insert(
                tx,
                actor,
                NewSuggestion {
                    task_id: old.task_id,
                    kind: old.kind,
                    params: json!({"candidateId":candidate_id,"code":old.params["code"],"previousId":updated.id}),
                    basis: old.basis,
                },
            )?;
        }
        crate::reports::recheck_stage(tx, actor, &task_id)?;
        Ok(updated)
    })
}

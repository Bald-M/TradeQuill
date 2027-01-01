//! 看板按当天的规则计数。报告、交审、补价共用同一套风险判定，已排除的候选仍保留在简化表中。
use super::{db_error, level_of, level_text, p2_decision, review_key, snapshot, P2Decision};
use amazon_core::{ParamKey, ParamSnapshot};
use chrono::NaiveDate;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// 只核对参与此次放行的 P0/P1 及规则版本。日期变化没有改变分级依据时，放行仍有效。
#[derive(Default)]
pub(super) struct ReleaseBasis(BTreeMap<String, (&'static str, i64)>);
impl ReleaseBasis {
    pub(super) fn add(&mut self, id: &str, level: Option<&'static str>, version: i64) {
        if let Some(level @ ("P0" | "P1")) = level {
            self.0.insert(id.to_string(), (level, version));
        }
    }

    pub(super) fn key(&self, candidate: &str, params: &ParamSnapshot) -> String {
        let rule = params
            .get(&ParamKey::new("screen_rule", "risk_levels"))
            .ok()
            .map(|r| (&r.id, r.version));
        review_key(json!([candidate, self.0, rule]))
    }

    pub(super) fn covered(
        &self,
        candidate: &str,
        params: &ParamSnapshot,
        released: &Value,
    ) -> bool {
        released["reviewKey"] == self.key(candidate, params)
            && self.0.iter().all(|(id, (level, _))| {
                (*level != "P0" || released["ownerConfirmed"] == true)
                    && (*level != "P1" || released["accessoryConfirmed"] == true)
                    && released["risks"]
                        .as_array()
                        .is_some_and(|ids| ids.iter().any(|rid| rid == id.as_str()))
            })
    }
}

#[derive(Default)]
pub(crate) struct RiskReview {
    pub pending: i64,
    pending_candidates: BTreeSet<String>,
    /// 无法对应到具体产品的历史 P2，须先处理才能判断影响范围。
    unassigned: bool,
    /// 被排除的候选和逐条原因。
    excluded: BTreeMap<String, BTreeSet<String>>,
    /// 人已把 P2 判为「排除」，不能再改判。P0/P1 没有放行时之后还能放行，不在此列。
    ruled_out: BTreeSet<String>,
}

impl RiskReview {
    fn add_pending(&mut self, candidate: Option<String>) {
        self.pending += 1;
        if let Some(id) = candidate {
            self.pending_candidates.insert(id);
        } else {
            self.unassigned = true;
        }
    }

    pub(crate) fn pending_for(&self, candidate_id: &str) -> bool {
        self.unassigned || self.pending_candidates.contains(candidate_id)
    }

    pub(crate) fn allows_pricing(&self, candidate_id: &str) -> bool {
        self.pending == 0 && !self.excludes(candidate_id)
    }

    pub(crate) fn excludes(&self, candidate_id: &str) -> bool {
        self.excluded.contains_key(candidate_id)
    }

    /// 被排除的原因，写明是哪条风险。没有被排除时为空。
    pub(crate) fn reasons(&self, candidate_id: &str) -> Vec<String> {
        let reasons = self.excluded.get(candidate_id);
        reasons.into_iter().flatten().cloned().collect()
    }

    pub(crate) fn rules_out(&self, candidate_id: &str) -> bool {
        self.ruled_out.contains(candidate_id)
    }

    fn exclude(&mut self, candidate_id: String, reason: String) {
        self.excluded
            .entry(candidate_id)
            .or_default()
            .insert(reason);
    }

    fn rule_out(&mut self, candidate_id: String, risk: &str, reason: &str) {
        self.ruled_out.insert(candidate_id.clone());
        self.exclude(
            candidate_id,
            format!("{risk}：判为「排除」，理由：{reason}"),
        );
    }
}

/// 简化表、看板和报告只采信确属这条风险的人审结果。导入库中同一任务的两张判定单
/// 可能有相同的风险代码，核对编号存在还不够，必须同时核对候选、原始证据和最终参数。
pub(super) const DECISION_JOIN: &str = "
    LEFT JOIN ops_suggestions s ON s.uid=r.suggestion_id AND s.task_id=c.task_id
      AND s.kind='selection.p2Review' AND s.deleted=0 AND s.status='modified'
      AND s.decided_by GLOB 'human:?*' AND length(trim(s.reason))>0
      AND json_extract(s.params,'$.candidateId')=r.candidate_id
      AND json_extract(s.params,'$.code')=r.code
      AND json_extract(s.final_params,'$.candidateId')=r.candidate_id
      AND json_extract(s.final_params,'$.code')=r.code
      AND EXISTS (SELECT 1 FROM json_each(s.basis,'$.evidence') b WHERE b.value=r.evidence_id)";

pub(crate) fn risk_reviews(
    conn: &Connection,
    task_id: Option<&str>,
) -> Result<BTreeMap<String, RiskReview>, String> {
    risk_reviews_on(conn, task_id, chrono::Local::now().date_naive())
}

/// 按 `today` 当天生效的风险规则判定。
pub(crate) fn risk_reviews_on(
    conn: &Connection,
    task_id: Option<&str>,
    today: NaiveDate,
) -> Result<BTreeMap<String, RiskReview>, String> {
    let mut reviews = BTreeMap::<String, RiskReview>::new();
    for item in super::legacy::list(conn, task_id)? {
        let review = reviews.entry(item.task_id).or_default();
        match (item.decision, item.candidate_id) {
            (Some(P2Decision::Exclude), Some(id)) => {
                let risk = format!("历史 P2 {}", item.label);
                review.rule_out(id, &risk, item.reason.as_deref().unwrap_or_default());
            }
            (Some(P2Decision::ContinueWithConditions), Some(_)) => {}
            (_, candidate) => review.add_pending(candidate),
        }
    }
    let mut stmt = conn
        .prepare(&format!(
            "SELECT c.task_id,r.code,s.final_params,c.uid,r.uid,r.version,o.released,r.note,s.reason
         FROM ops_candidate_risks r JOIN ops_candidates c ON c.uid=r.candidate_id AND c.deleted=0
         {DECISION_JOIN}
         LEFT JOIN ops_rule_overrides o ON o.candidate_id=c.uid AND o.rule='risk' AND o.deleted=0
         WHERE r.deleted=0 AND (?1 IS NULL OR c.task_id=?1)",
        ))
        .map_err(db_error)?;
    let mut rows = stmt.query(params![task_id]).map_err(db_error)?;
    let mut rules = None;
    let mut releases: BTreeMap<(String, String), (ReleaseBasis, Value, Vec<String>)> =
        BTreeMap::new();
    while let Some(row) = rows.next().map_err(db_error)? {
        let task: String = row.get(0).map_err(db_error)?;
        let review = reviews.entry(task.clone()).or_default();
        let code: String = row.get(1).map_err(db_error)?;
        let params = match &rules {
            Some(params) => params,
            None => rules.insert(snapshot(conn, today)?),
        };
        let candidate: String = row.get(3).map_err(db_error)?;
        let level = level_of(params, &code).ok().map(level_text);
        let risk = format!("{} {}", level.unwrap_or_default(), risk_label(&code));
        match level {
            Some("P0" | "P1") => {
                let note: Option<String> = row.get(7).map_err(db_error)?;
                let note = note
                    .filter(|note| !note.trim().is_empty())
                    .map(|note| format!("，备注：{note}"))
                    .unwrap_or_default();
                let released: Option<String> = row.get(6).map_err(db_error)?;
                let Some(released) = released else {
                    review.exclude(candidate, format!("{risk}：没有放行{note}"));
                    continue;
                };
                let (basis, _, lapsed) = releases.entry((task, candidate)).or_insert_with(|| {
                    (
                        ReleaseBasis::default(),
                        serde_json::from_str(&released).unwrap_or(Value::Null),
                        Vec::new(),
                    )
                });
                lapsed.push(format!("{risk}：原放行已失效，须重新核对{note}"));
                basis.add(
                    &row.get::<_, String>(4).map_err(db_error)?,
                    level,
                    row.get(5).map_err(db_error)?,
                );
            }
            Some("P2") => {
                let decision: Option<String> = row.get(2).map_err(db_error)?;
                match p2_decision(decision.as_deref()) {
                    Some(P2Decision::ContinueWithConditions) => {}
                    Some(P2Decision::Exclude) => {
                        let reason: Option<String> = row.get(8).map_err(db_error)?;
                        review.rule_out(candidate, &risk, reason.as_deref().unwrap_or_default());
                    }
                    _ => review.add_pending(Some(candidate)),
                }
            }
            Some("P3") => {}
            // 不能确认风险级别时也不能静默推进。
            _ => review.add_pending(Some(candidate)),
        }
    }
    if let Some(params) = rules {
        for ((task, candidate), (basis, released, lapsed)) in releases {
            if !basis.covered(&candidate, &params, &released) {
                let review = reviews.entry(task).or_default();
                for reason in lapsed {
                    review.exclude(candidate.clone(), reason);
                }
            }
        }
    }
    Ok(reviews)
}

/// 已被风险规则或人工判定排除的候选。待判定的 P2 不算排除。
pub fn excluded(conn: &Connection, task_id: &str) -> Result<BTreeSet<String>, String> {
    let review = risk_reviews(conn, Some(task_id))?.remove(task_id);
    Ok(review.unwrap_or_default().excluded.into_keys().collect())
}

pub(crate) fn report_exclusions(
    conn: &Connection,
    task_id: &str,
) -> Result<BTreeSet<String>, String> {
    let Some(review) = risk_reviews(conn, Some(task_id))?.remove(task_id) else {
        return Ok(BTreeSet::new());
    };
    if review.pending > 0 {
        return Err("仍有风险待分级、判定或补资料，请先在选品简化表中处理 P2 风险。".into());
    }
    if !review.excluded.is_empty() {
        let candidates: i64 = conn
            .query_row(
                "SELECT count(*) FROM ops_candidates WHERE task_id=?1 AND deleted=0",
                [task_id],
                |r| r.get(0),
            )
            .map_err(db_error)?;
        if candidates <= review.excluded.len() as i64 {
            return Err("当前候选均被风险规则排除，不能进入报告。".into());
        }
    }
    Ok(review.excluded.into_keys().collect())
}

// 只翻译显示名称；级别和处理规则始终取自有效参数。允许团队增加自定义代码。
pub(super) fn risk_label(code: &str) -> &str {
    match code {
        "baby" => "母婴",
        "toys_games" => "玩具与游戏",
        "apparel_shoes_bags_jewelry" => "服饰鞋包与珠宝",
        "beauty_personal_care" => "美妆个护",
        "grocery" => "食品杂货",
        "electronics" => "电子产品",
        "computers_accessories" => "电脑及配件",
        "cell_phones_accessories" => "手机及配件",
        "multi_certification_3c" => "多认证电子产品",
        "medical_device" => "医疗器械",
        "ppe" => "个人防护",
        "liquid_paste_powder" => "液体、膏体或粉末",
        "magnet_battery_laser" => "磁体、电池或激光",
        "restricted_chemicals" => "受限化学物质",
        "fragile_perishable" => "易碎或易变质",
        "oversize_installation" => "大件超重或需安装",
        "high_certification_or_ip_risk" => "高认证门槛或侵权风险",
        "head_concentration" => "头部集中",
        "multi_store_dominance" => "多店铺霸屏",
        "high_cpc" => "CPC 偏高",
        "review_barrier" => "评论壁垒",
        "high_return" => "高退货率",
        "strong_seasonality" => "季节性强",
        "hard_new_entry" => "新品难进入",
        _ => code,
    }
}

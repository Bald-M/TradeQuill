//! 选品简化表（需求-01 F2，#67）：六项打勾、风险标记、人工放行，以及按参数快照现算的
//! 市场与竞争硬门槛。
//!
//! - 六项打勾和风险标记由 Agent 提交（[`set_check`]、[`flag_risk`]），附理由或证据。
//! - 门槛结论不存表，读取时由 `amazon-core` 的选品规则按计划发货日期的参数快照计算，
//!   明细带参数版本。
//! - 放行、P2 判定、载入默认规则只能由人操作，每次写入都进审计。

mod cost;
mod finance;
mod legacy;
mod product;
mod review;
pub use cost::{Options, Preview as CostPreview};
pub(crate) use finance::{plan_key, planned_ad_cost, sensitivity_input};
pub use legacy::{decide_legacy_p2, LegacyP2};
pub use product::ProductInfo;
pub use review::excluded;
pub(crate) use review::{report_exclusions, risk_reviews, risk_reviews_on, RiskReview};

use std::collections::BTreeMap;

use amazon_core::replenish::default_replenish_rules;
use amazon_core::selection::{
    amazon_retail, concentration, cpc, default_screen_rules, market_tier, risk_screen,
    AmazonRetailInput, ConcentrationBand, ConcentrationInput, CpcInput, MarketInput, MarketTier,
    RiskDecision, RiskFlag, RiskLevel, RuleStatus, Share, SCREEN_RULE_TABLE,
};
use amazon_core::{
    Breakdown, Calculation, CoreError, Currency, Money, ParamRecord, ParamRef, ParamSnapshot,
    ParamSource, ParamStatus,
};
use chrono::{Local, NaiveDate};
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::candidates::{self, Metric};
use crate::suggestions::{self, Basis, Decision, DecisionInput, NewSuggestion};
use crate::tasks::P2_REVIEW_KIND;
use crate::{
    audit, db_error, expect_current, new_id, now, params as param_store, replenish, required,
    write, Actor,
};

/// 手册六项（需求-01 F2），由 Agent 判断并给一句理由。
pub const CHECK_CODES: [&str; 6] = [
    "essential",
    "lowPrice",
    "niche",
    "lightSmall",
    "singleFunction",
    "imagination",
];

/// 可以人工放行的门槛。
pub const RULES: [&str; 6] = [
    "market",
    "concentration",
    "cpc",
    "amazonRetail",
    "risk",
    "finance",
];

/// 简化表读取的指标名。Agent 工具（#64）按这些名字写入 `ops_metrics`。
pub mod metric {
    pub const PURCHASE_PRICE: &str = "purchase_price";
    pub const MONTHLY_UNITS: &str = "monthly_units";
    pub const PRICE: &str = "price";
    pub const WEIGHT: &str = "weight";
    pub const LENGTH: &str = "length";
    pub const WIDTH: &str = "width";
    pub const HEIGHT: &str = "height";
    pub const TOP100_MONTHLY_UNITS: &str = "top100_monthly_units";
    pub const RANK5_MONTHLY_UNITS: &str = "rank5_monthly_units";
    pub const LISTING_TOP3: &str = "listing_top3_units";
    pub const LISTING_TOP100: &str = "listing_top100_units";
    pub const BRAND_TOP3: &str = "brand_top3_units";
    pub const BRAND_TOP100: &str = "brand_top100_units";
    pub const SELLER_TOP3: &str = "seller_top3_units";
    pub const SELLER_TOP100: &str = "seller_top100_units";
    pub const CORE_KEYWORD_CPC: &str = "core_keyword_cpc";
    pub const AMAZON_RETAIL_TOP5: &str = "amazon_retail_top5";
    pub const AMAZON_BASICS_IN_HEAD: &str = "amazon_basics_in_head";
    pub const VC_IN_HEAD: &str = "vc_in_head";
}

const DEFAULT_RULES_DOCUMENT: &str = "需求-01 第 6 节（选品约束 V1.1）默认值";

// ---------- 写入 ----------

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub id: String,
    pub code: String,
    pub passed: bool,
    pub reason: String,
    pub version: i64,
    pub updated_by: String,
    pub updated_at: String,
}

fn check_row(r: &Row<'_>) -> rusqlite::Result<Check> {
    Ok(Check {
        id: r.get(0)?,
        code: r.get(1)?,
        passed: r.get(2)?,
        reason: r.get(3)?,
        version: r.get(4)?,
        updated_by: r.get(5)?,
        updated_at: r.get(6)?,
    })
}

const CHECK_COLUMNS: &str = "uid, code, passed, reason, version, updated_by, updated_at";

pub(crate) fn review_reason(reason: &str, label: &str) -> Result<String, String> {
    let reason = required(reason, label)?;
    if !crate::tools::text_ok(&reason, 1000) {
        return Err(format!("{label}不能超过 1000 字或包含凭据。"));
    }
    Ok(reason)
}

/// 写入或更新一项打勾；内容不变时不写入。
pub fn set_check(
    conn: &mut Connection,
    actor: &Actor,
    candidate_id: &str,
    code: &str,
    passed: bool,
    reason: &str,
) -> Result<Check, String> {
    write(conn, |tx| {
        set_check_in(tx, actor, candidate_id, code, passed, reason)
    })
}

pub(crate) fn set_check_in(
    tx: &Transaction<'_>,
    actor: &Actor,
    candidate_id: &str,
    code: &str,
    passed: bool,
    reason: &str,
) -> Result<Check, String> {
    if !CHECK_CODES.contains(&code) {
        return Err(format!("未知的打勾项：{code}。"));
    }
    let reason = review_reason(reason, "打勾理由")?;
    candidate_task(tx, candidate_id)?;
    let read = || {
        tx.query_row(
            &format!(
                "SELECT {CHECK_COLUMNS} FROM ops_candidate_checks
                     WHERE candidate_id = ?1 AND code = ?2 AND deleted = 0"
            ),
            params![candidate_id, code],
            check_row,
        )
        .optional()
        .map_err(db_error)
    };
    let before = read()?;
    if let Some(before) = &before {
        if before.passed == passed && before.reason == reason {
            return Ok(before.clone());
        }
    }
    tx.execute(
        "INSERT INTO ops_candidate_checks
                (uid, candidate_id, code, passed, reason, updated_by, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (candidate_id, code) DO UPDATE SET
                passed = excluded.passed, reason = excluded.reason, version = version + 1,
                updated_by = excluded.updated_by, updated_at = excluded.updated_at, deleted = 0",
        params![
            new_id(),
            candidate_id,
            code,
            passed,
            reason,
            actor.to_string(),
            now()
        ],
    )
    .map_err(db_error)?;
    let after = read()?.ok_or("运营数据操作失败，请重试。")?;
    match before {
        None => audit::created(tx, actor, "ops_candidate_checks", &after.id, after.version)?,
        Some(before) => {
            let entity = ("ops_candidate_checks", after.id.as_str(), after.version);
            audit::updated(tx, actor, entity, &before, &after)?;
        }
    }
    Ok(after)
}

pub struct NewRisk {
    pub candidate_id: String,
    pub code: String,
    pub evidence_id: String,
    pub note: Option<String>,
}

pub(crate) fn candidate_task(conn: &Connection, candidate_id: &str) -> Result<String, String> {
    conn.query_row(
        "SELECT c.task_id FROM ops_candidates c JOIN ops_tasks t ON t.uid = c.task_id
         WHERE c.uid = ?1 AND c.deleted = 0 AND t.deleted = 0 AND t.module = 'selection'",
        [candidate_id],
        |r| r.get(0),
    )
    .optional()
    .map_err(db_error)?
    .ok_or_else(|| "找不到该候选产品。".to_string())
}

fn snapshot(conn: &Connection, as_of: NaiveDate) -> Result<ParamSnapshot, String> {
    Ok(ParamSnapshot::resolve(&param_store::records(conn)?, as_of))
}

fn level_of(params: &ParamSnapshot, code: &str) -> Result<RiskLevel, String> {
    let flag = RiskFlag {
        code: code.into(),
        decision: RiskDecision::Undecided,
    };
    let calc = risk_screen(&[flag], params).map_err(|error| error.to_string())?;
    Ok(calc.result.items[0].level)
}

/// Agent 标记一条风险，必须附证据。风险级别按 `as_of` 当天生效的 `risk_levels` 判断；
/// P2 风险在同一事务里生成一条待人判定的 `selection.p2Review` 建议。
pub fn flag_risk(
    conn: &mut Connection,
    actor: &Actor,
    input: NewRisk,
    as_of: NaiveDate,
) -> Result<(), String> {
    write(conn, |tx| flag_risk_in(tx, actor, input, as_of))
}

pub(crate) fn flag_risk_in(
    tx: &Transaction<'_>,
    actor: &Actor,
    input: NewRisk,
    as_of: NaiveDate,
) -> Result<(), String> {
    let code = required(&input.code, "风险代码")?;
    let level = level_of(&snapshot(tx, as_of)?, &code)?;
    let task_id = candidate_task(tx, &input.candidate_id)?;
    let evidence_task: Option<Option<String>> = tx
        .query_row(
            "SELECT task_id FROM ops_evidence WHERE uid = ?1 AND deleted = 0",
            [&input.evidence_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(db_error)?;
    if evidence_task.flatten().as_deref() != Some(task_id.as_str()) {
        return Err("风险证据须是该选品任务下的证据。".into());
    }
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM ops_candidate_risks
                    WHERE candidate_id = ?1 AND code = ?2 AND deleted = 0)",
            params![input.candidate_id, code],
            |r| r.get(0),
        )
        .map_err(db_error)?;
    if exists {
        return Err(format!("该候选产品已标记风险 {code}。"));
    }
    let suggestion_id = match level {
        RiskLevel::P2 => Some(
            suggestions::insert(
                tx,
                actor,
                NewSuggestion {
                    task_id: Some(task_id),
                    kind: P2_REVIEW_KIND.into(),
                    params: json!({ "candidateId": input.candidate_id, "code": code }),
                    basis: Basis {
                        evidence: vec![input.evidence_id.clone()],
                        calculations: Vec::new(),
                    },
                },
            )?
            .id,
        ),
        _ => None,
    };
    let id = new_id();
    tx.execute(
        "INSERT INTO ops_candidate_risks
                (uid, candidate_id, code, note, evidence_id, suggestion_id, updated_by, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id,
            input.candidate_id,
            code,
            input
                .note
                .as_deref()
                .map(str::trim)
                .filter(|n| !n.is_empty()),
            input.evidence_id,
            suggestion_id,
            actor.to_string(),
            now()
        ],
    )
    .map_err(db_error)?;
    audit::created(tx, actor, "ops_candidate_risks", &id, 1)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Override {
    pub id: String,
    pub rule: String,
    pub reason: String,
    /// 放行时看到的门槛明细；风险门槛为 `{ "risks": [风险行 id] }`。
    pub released: Value,
    /// 数据或规则已变化，放行不再生效，须撤销后重新判断。
    pub stale: bool,
    pub version: i64,
    pub updated_by: String,
    pub updated_at: String,
}

// 只比较放行所依据的输入和规则，避免其他列的刷新影响人工决定。
pub(crate) fn review_key(basis: Value) -> String {
    format!("{:x}", Sha256::digest(basis.to_string()))
}

fn override_row(r: &Row<'_>) -> rusqlite::Result<(String, Override, bool)> {
    let released: String = r.get(4)?;
    Ok((
        r.get(0)?,
        Override {
            id: r.get(1)?,
            rule: r.get(2)?,
            reason: r.get(3)?,
            released: serde_json::from_str(&released).unwrap_or(Value::Null),
            stale: false,
            version: r.get(5)?,
            updated_by: r.get(6)?,
            updated_at: r.get(7)?,
        },
        r.get(8)?,
    ))
}

const OVERRIDE_COLUMNS: &str =
    "candidate_id, uid, rule, reason, released, version, updated_by, updated_at, deleted";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OverrideInput {
    pub candidate_id: String,
    pub rule: String,
    pub reason: String,
    pub review_key: String,
    pub owner_confirmed: bool,
    pub accessory_confirmed: bool,
}

/// 人对一条当前标红（排除或需人工判断）的门槛手动放行，必须写理由。门槛按 `as_of` 的
/// 参数快照判断；放行记下当时的门槛明细，风险门槛只放行当时的 P0/P1 风险。
pub fn override_rule(
    conn: &mut Connection,
    actor: &Actor,
    input: OverrideInput,
    as_of: NaiveDate,
) -> Result<Override, String> {
    override_with_options(conn, actor, input, as_of, &Options::default())
}

pub fn override_with_options(
    conn: &mut Connection,
    actor: &Actor,
    input: OverrideInput,
    as_of: NaiveDate,
    options: &Options,
) -> Result<Override, String> {
    actor.require_human("放行门槛")?;
    if !RULES.contains(&input.rule.as_str()) {
        return Err(format!("未知的门槛：{}。", input.rule));
    }
    let reason = review_reason(&input.reason, "放行理由")?;
    write(conn, |tx| {
        let task_id = candidate_task(tx, &input.candidate_id)?;
        let view = view_with_options(tx, &task_id, as_of, options)?;
        let row = view
            .rows
            .into_iter()
            .find(|row| row.id == input.candidate_id)
            .ok_or("找不到该候选产品。")?;
        let cell = row.rules.get(&input.rule);
        if cell.review_key != input.review_key {
            return Err("门槛依据已变化，请刷新后重新核对。".into());
        }
        if cell.override_.is_some() {
            return Err("该门槛已有放行记录，请刷新后查看；失效的放行须先撤销。".into());
        }
        let mut released = if input.rule == "risk" {
            let ids: Vec<&str> = row
                .risks
                .iter()
                .filter(|r| matches!(r.level, Some("P0" | "P1")) && r.status == Some("exclude"))
                .map(|r| r.id.as_str())
                .collect();
            if ids.is_empty() {
                return Err("没有需要放行的 P0/P1 风险；P2 风险请逐条判定。".into());
            }
            if row.risks.iter().any(|r| r.level == Some("P0")) && !input.owner_confirmed {
                return Err("P0 风险须由负责人明确确认。".into());
            }
            if row.risks.iter().any(|r| r.level == Some("P1")) && !input.accessory_confirmed {
                return Err("P1 仅可放行已核实不带电的低认证配件。".into());
            }
            json!({ "risks": ids, "ownerConfirmed": input.owner_confirmed,
                "accessoryConfirmed": input.accessory_confirmed })
        } else {
            if !matches!(cell.status, "exclude" | "review") {
                return Err("该门槛当前没有标红，不需要放行。".into());
            }
            cell.details.clone()
        };
        released["reviewKey"] = json!(cell.review_key);
        released["asOf"] = json!(as_of.to_string());
        let id = new_id();
        tx.execute(
            "INSERT INTO ops_rule_overrides
                (uid, candidate_id, rule, reason, released, updated_by, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                id,
                input.candidate_id,
                input.rule,
                reason,
                released.to_string(),
                actor.to_string(),
                now()
            ],
        )
        .map_err(db_error)?;
        let detail = json!({
            "candidateId": input.candidate_id,
            "rule": input.rule,
            "reason": reason,
            "asOf": as_of.to_string(),
            "released": released,
        });
        audit::created_with(tx, actor, ("ops_rule_overrides", &id, 1), &detail)?;
        if input.rule == "risk" {
            crate::reports::recheck_stage(tx, actor, &task_id)?;
        }
        read_override(tx, &id).map(|(_, o, _)| o)
    })
}

fn read_override(tx: &Transaction<'_>, id: &str) -> Result<(String, Override, bool), String> {
    tx.query_row(
        &format!("SELECT {OVERRIDE_COLUMNS} FROM ops_rule_overrides WHERE uid = ?1"),
        [id],
        override_row,
    )
    .optional()
    .map_err(db_error)?
    .ok_or_else(|| "找不到该放行记录。".to_string())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RevokeInput {
    pub id: String,
    /// 读取时的版本。
    pub version: i64,
}

/// 撤销放行。审计保留撤销前后的内容。
pub fn revoke_override(
    conn: &mut Connection,
    actor: &Actor,
    input: RevokeInput,
) -> Result<(), String> {
    actor.require_human("撤销放行")?;
    if input.version < 1 {
        return Err("放行版本无效，请刷新后重试。".into());
    }
    write(conn, |tx| {
        let (candidate_id, before, _) = read_override(tx, &input.id)?;
        let changed = tx
            .execute(
                "UPDATE ops_rule_overrides SET deleted = 1, version = version + 1,
                    updated_by = ?3, updated_at = ?4
                 WHERE uid = ?1 AND version = ?2 AND deleted = 0",
                params![input.id, input.version, actor.to_string(), now()],
            )
            .map_err(db_error)?;
        expect_current(changed)?;
        let (_, after, _) = read_override(tx, &input.id)?;
        let entity = ("ops_rule_overrides", after.id.as_str(), after.version);
        audit::updated(tx, actor, entity, &before, &after)?;
        if before.rule == "risk" {
            crate::reports::recheck_stage(tx, actor, &candidate_task(tx, &candidate_id)?)?;
        }
        Ok(())
    })
}

/// P2 风险的人工判定（需求-01 第 6.4 节）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum P2Decision {
    Exclude,
    ContinueWithConditions,
    NeedMoreInfo,
}

impl From<P2Decision> for RiskDecision {
    fn from(decision: P2Decision) -> Self {
        match decision {
            P2Decision::Exclude => Self::Exclude,
            P2Decision::ContinueWithConditions => Self::ContinueWithConditions,
            P2Decision::NeedMoreInfo => Self::NeedMoreInfo,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct P2DecisionInput {
    pub risk_id: String,
    /// 读取时风险标记的版本。
    pub version: i64,
    pub decision: P2Decision,
    pub reason: String,
}

/// 判定一条 P2 风险：排除 / 有条件继续 / 补资料。风险须在 `as_of` 的参数下为 P2。
/// 有待处理的判定单时处理它；没有（标记后级别才变成 P2）或上次判为「补资料」时，
/// 新开一张判定单再处理。风险标记升版本并指向这张单，审计记前后内容。
pub fn decide_p2(
    conn: &mut Connection,
    actor: &Actor,
    input: P2DecisionInput,
    as_of: NaiveDate,
) -> Result<suggestions::Suggestion, String> {
    actor.require_human("判定 P2 风险")?;
    if input.version < 1 {
        return Err("风险版本无效，请刷新后重试。".into());
    }
    let reason = review_reason(&input.reason, "判定理由")?;
    write(conn, |tx| {
        let before = read_risk(tx, &input.risk_id)?;
        if before.version != input.version {
            return Err("这条风险已被他人修改，请刷新后重试。".into());
        }
        if level_of(&snapshot(tx, as_of)?, &before.code)? != RiskLevel::P2 {
            return Err(format!("{} 在 {as_of} 不是 P2 风险。", before.code));
        }
        let task_id = candidate_task(tx, &before.candidate_id)?;
        let pending = match &before.suggestion_id {
            Some(id) => {
                let s = suggestions::get(tx, id)?;
                if s.task_id.as_deref() != Some(&task_id)
                    || s.kind != P2_REVIEW_KIND
                    || s.params["candidateId"] != before.candidate_id
                    || s.params["code"] != before.code
                    || !s.basis.evidence.contains(&before.evidence_id)
                {
                    return Err("判定单与当前风险不一致，请核对风险依据。".into());
                }
                if s.status == "pending" {
                    Some(s)
                } else if s.status == "modified"
                    && s.final_params
                        .as_ref()
                        .is_some_and(|p| p["decision"] == "needMoreInfo")
                {
                    None
                } else {
                    return Err("该风险已完成判定，请刷新。".into());
                }
            }
            None => None,
        };
        let suggestion = match pending {
            Some(suggestion) => suggestion,
            None => suggestions::insert(
                tx,
                actor,
                NewSuggestion {
                    task_id: Some(task_id.clone()),
                    kind: P2_REVIEW_KIND.into(),
                    params: json!({ "candidateId": before.candidate_id, "code": before.code }),
                    basis: Basis {
                        evidence: vec![before.evidence_id.clone()],
                        calculations: Vec::new(),
                    },
                },
            )?,
        };
        let mut params = suggestion.params;
        params["decision"] = serde_json::to_value(input.decision).map_err(crate::json_error)?;
        let decided = suggestions::decide_in(
            tx,
            actor,
            DecisionInput {
                id: suggestion.id,
                version: suggestion.version,
                decision: Decision::Modify { params },
                reason,
            },
        )?;
        tx.execute(
            "UPDATE ops_candidate_risks SET suggestion_id = ?2, version = version + 1,
                updated_by = ?3, updated_at = ?4
             WHERE uid = ?1 AND version = ?5 AND deleted = 0",
            params![
                input.risk_id,
                decided.id,
                actor.to_string(),
                now(),
                input.version
            ],
        )
        .map_err(db_error)
        .and_then(expect_current)?;
        let after = read_risk(tx, &input.risk_id)?;
        let entity = ("ops_candidate_risks", after.id.as_str(), after.version);
        audit::updated(tx, actor, entity, &before, &after)?;
        crate::reports::recheck_stage(tx, actor, &task_id)?;
        Ok(decided)
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RiskRecord {
    id: String,
    candidate_id: String,
    code: String,
    note: Option<String>,
    evidence_id: String,
    suggestion_id: Option<String>,
    version: i64,
    updated_by: String,
    updated_at: String,
}

fn read_risk(tx: &Transaction<'_>, id: &str) -> Result<RiskRecord, String> {
    tx.query_row(
        "SELECT uid, candidate_id, code, note, evidence_id, suggestion_id, version, updated_by,
                updated_at
         FROM ops_candidate_risks WHERE uid = ?1 AND deleted = 0",
        [id],
        |r| {
            Ok(RiskRecord {
                id: r.get(0)?,
                candidate_id: r.get(1)?,
                code: r.get(2)?,
                note: r.get(3)?,
                evidence_id: r.get(4)?,
                suggestion_id: r.get(5)?,
                version: r.get(6)?,
                updated_by: r.get(7)?,
                updated_at: r.get(8)?,
            })
        },
    )
    .optional()
    .map_err(db_error)?
    .ok_or_else(|| "找不到该风险标记。".to_string())
}

fn p2_decision(text: Option<&str>) -> Option<P2Decision> {
    let value = serde_json::from_str::<Value>(text?).ok()?;
    serde_json::from_value(value["decision"].clone()).ok()
}

/// 参数表里还没有的默认规则：选品约束 V1.1 和首批补货参数。已作废的键视为没有。
pub(crate) fn missing_defaults(records: &[ParamRecord], from: NaiveDate) -> Vec<ParamRecord> {
    let source = |document: &str| ParamSource {
        document: Some(document.into()),
        entered_by: String::new(),
        confirmed_by: None,
        confirmed_at: None,
    };
    default_screen_rules(from, source(DEFAULT_RULES_DOCUMENT))
        .into_iter()
        .chain(default_replenish_rules(from, source))
        .filter(|default| {
            !latest_by_id(records).any(|r| r.key == default.key && r.status != ParamStatus::Voided)
        })
        .collect()
}

/// 把默认规则以「已生效」写入参数表，只补参数表里还没有的键。
/// 返回写入的条数。
pub fn load_default_rules(
    conn: &mut Connection,
    actor: &Actor,
    today: NaiveDate,
) -> Result<usize, String> {
    actor.require_human("载入默认规则")?;
    let confirmed_at = param_store::confirmed_now();
    write(conn, |tx| {
        let missing = missing_defaults(&param_store::records(tx)?, today);
        let loaded = missing.len();
        for mut record in missing {
            record.id = new_id();
            record.source.entered_by = actor.to_string();
            record.source.confirmed_by = Some(actor.to_string());
            record.source.confirmed_at = Some(confirmed_at);
            param_store::insert_version(tx, actor, record, false)?;
        }
        Ok(loaded)
    })
}

fn latest_by_id(records: &[ParamRecord]) -> impl Iterator<Item = &ParamRecord> {
    let mut latest: BTreeMap<&str, &ParamRecord> = BTreeMap::new();
    for record in records {
        let slot = latest.entry(record.id.as_str()).or_insert(record);
        if record.version > slot.version {
            *slot = record;
        }
    }
    latest.into_values()
}

// ---------- 读取与门槛判断 ----------

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParamRefView {
    pub id: String,
    pub version: u32,
    pub table: String,
    pub key: String,
    pub effective_from: String,
    pub effective_to: Option<String>,
}

impl From<&ParamRef> for ParamRefView {
    fn from(param: &ParamRef) -> Self {
        Self {
            id: param.id.clone(),
            version: param.version,
            table: param.key.table.clone(),
            key: param.key.key.clone(),
            effective_from: param.effective_from.to_string(),
            effective_to: param.effective_to.map(|to| to.to_string()),
        }
    }
}

impl TryFrom<&ParamRefView> for ParamRef {
    type Error = chrono::ParseError;

    fn try_from(view: &ParamRefView) -> Result<Self, Self::Error> {
        Ok(Self {
            id: view.id.clone(),
            version: view.version,
            key: amazon_core::ParamKey::new(&view.table, &view.key),
            effective_from: view.effective_from.parse()?,
            effective_to: view.effective_to.as_deref().map(str::parse).transpose()?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineView {
    pub item: String,
    pub value: String,
    pub unit: String,
    pub params: Vec<ParamRefView>,
}

pub(crate) fn lines(breakdown: &Breakdown) -> Vec<LineView> {
    breakdown
        .lines
        .iter()
        .map(|line| LineView {
            item: line.item.clone(),
            value: line.value.to_string(),
            unit: line.unit.clone(),
            params: line.params.iter().map(ParamRefView::from).collect(),
        })
        .collect()
}

/// 单条门槛的结论。`status` 为规则本身的结论；有放行时 `override` 非空，未失效的放行
/// 按通过计。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleCell {
    /// pass / review / pending / exclude，或 missing（缺指标）、error（指标不合法）、
    /// unavailable（规则参数不可用）、notApplicable（不适用）
    pub status: &'static str,
    pub details: Value,
    pub reasons: Vec<String>,
    pub missing: Vec<String>,
    pub lines: Vec<LineView>,
    pub review_key: String,
    pub inputs: Vec<String>,
    #[serde(rename = "override")]
    pub override_: Option<Override>,
}

impl RuleCell {
    fn bare(status: &'static str, reasons: Vec<String>) -> Self {
        Self {
            status,
            details: Value::Null,
            reasons,
            missing: Vec::new(),
            lines: Vec::new(),
            review_key: String::new(),
            inputs: Vec::new(),
            override_: None,
        }
    }

    /// 放行后的结论。失效的放行不算。风险的放行只解除放行时的 P0/P1，已在规则里按放行
    /// 计算，新标记的风险和 P2 仍须处理，所以不再整体按通过计。
    pub(crate) fn effective(&self, rule: &str) -> &'static str {
        match self.status {
            "review" | "exclude"
                if rule != "risk" && self.override_.as_ref().is_some_and(|o| !o.stale) =>
            {
                "pass"
            }
            "missing" | "error" | "unavailable" => "pending",
            "notApplicable" => "pass",
            status => status,
        }
    }
}

fn status_text(status: RuleStatus) -> &'static str {
    match status {
        RuleStatus::Pass => "pass",
        RuleStatus::Review => "review",
        RuleStatus::Pending => "pending",
        RuleStatus::Exclude => "exclude",
    }
}

fn band_text(band: ConcentrationBand) -> &'static str {
    match band {
        ConcentrationBand::Preferred => "preferred",
        ConcentrationBand::Acceptable => "acceptable",
        ConcentrationBand::Review => "review",
        ConcentrationBand::Exclude => "exclude",
    }
}

fn tier_text(tier: MarketTier) -> &'static str {
    match tier {
        MarketTier::MidLarge => "midLarge",
        MarketTier::Small => "small",
        MarketTier::Micro => "micro",
    }
}

fn level_text(level: RiskLevel) -> &'static str {
    match level {
        RiskLevel::P0 => "P0",
        RiskLevel::P1 => "P1",
        RiskLevel::P2 => "P2",
        RiskLevel::P3 => "P3",
    }
}

fn decision_text(decision: RiskDecision) -> &'static str {
    match decision {
        RiskDecision::Undecided => "undecided",
        RiskDecision::Release => "release",
        RiskDecision::Exclude => "exclude",
        RiskDecision::ContinueWithConditions => "continueWithConditions",
        RiskDecision::NeedMoreInfo => "needMoreInfo",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RiskView {
    pub id: String,
    pub label: String,
    pub code: String,
    pub level: Option<&'static str>,
    pub decision: &'static str,
    pub status: Option<&'static str>,
    pub note: Option<String>,
    pub evidence_id: String,
    pub suggestion_id: Option<String>,
    pub decided_reason: Option<String>,
    pub version: i64,
    pub updated_by: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rules {
    pub market: RuleCell,
    pub concentration: RuleCell,
    pub cpc: RuleCell,
    pub amazon_retail: RuleCell,
    pub risk: RuleCell,
    pub finance: RuleCell,
}

impl Rules {
    pub(crate) fn get(&self, rule: &str) -> &RuleCell {
        match rule {
            "market" => &self.market,
            "concentration" => &self.concentration,
            "cpc" => &self.cpc,
            "amazonRetail" => &self.amazon_retail,
            "risk" => &self.risk,
            _ => &self.finance,
        }
    }

    fn get_mut(&mut self, rule: &str) -> &mut RuleCell {
        match rule {
            "market" => &mut self.market,
            "concentration" => &mut self.concentration,
            "cpc" => &mut self.cpc,
            "amazonRetail" => &mut self.amazon_retail,
            "risk" => &mut self.risk,
            _ => &mut self.finance,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conclusion {
    /// pass / review / pending / exclude，取各门槛放行后最严重的一条
    pub status: &'static str,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortlistRow {
    pub id: String,
    pub asin: String,
    pub marketplace: String,
    pub title: String,
    pub product: ProductInfo,
    pub cost: CostPreview,
    pub metrics: BTreeMap<String, Metric>,
    pub checks: Vec<Check>,
    pub risks: Vec<RiskView>,
    pub rules: Rules,
    pub conclusion: Conclusion,
    /// 最近一次由人保存的首批方案（#61），没有时为空。
    pub first_batch: Option<replenish::Brief>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortlistView {
    pub task_id: String,
    pub as_of: String,
    /// 生效日未就绪的规则参数，仅影响实际使用它们的门槛。
    pub rules_unavailable: Vec<String>,
    /// 参数表里还没有某些选品规则的键，可以一键载入。补货参数不影响简化表，在补货计划页提示。
    pub can_load_defaults: bool,
    pub channels: Vec<String>,
    pub legacy_p2: Vec<LegacyP2>,
    pub rows: Vec<ShortlistRow>,
}

pub(crate) const RULE_LABELS: [(&str, &str); 6] = [
    ("market", "市场分层"),
    ("concentration", "垄断系数"),
    ("cpc", "CPC"),
    ("amazonRetail", "Amazon 自营"),
    ("risk", "风险分级"),
    ("finance", "微小市场财务"),
];

struct Metrics<'a> {
    values: &'a BTreeMap<String, Metric>,
}

enum Value3 {
    Ok(Vec<Decimal>),
    Missing(Vec<String>),
    Invalid(String),
}

impl Metrics<'_> {
    fn get(&self, names: &[&str]) -> Value3 {
        let missing: Vec<String> = names
            .iter()
            .filter(|name| !self.values.contains_key(**name))
            .map(|name| (*name).to_string())
            .collect();
        if !missing.is_empty() {
            return Value3::Missing(missing);
        }
        let mut out = Vec::new();
        for name in names {
            let metric = &self.values[*name];
            let usd = [metric::PRICE, metric::CORE_KEYWORD_CPC].contains(name);
            if usd && !matches!(metric.unit.as_str(), "" | "USD") {
                return Value3::Invalid(format!(
                    "指标 {name} 的单位应为 USD，实际为 {}",
                    metric.unit
                ));
            }
            match metric.value.parse::<Decimal>() {
                Ok(value) => out.push(value),
                Err(_) => return Value3::Invalid(format!("指标 {name} 不是有效数字")),
            }
        }
        Value3::Ok(out)
    }
}

/// 参数缺失、过期、未生效或内容不可用时没有计算，与数据本身有误分开。
pub(crate) fn error_status(error: &CoreError) -> &'static str {
    match error {
        CoreError::MissingParam { .. }
        | CoreError::ExpiredParam { .. }
        | CoreError::NotYetEffective { .. }
        | CoreError::ConflictingParams { .. }
        | CoreError::InvalidParamValue { .. } => "unavailable",
        _ => "error",
    }
}

fn evaluated<T>(
    calc: Result<Calculation<T>, CoreError>,
    status: impl Fn(&T) -> RuleStatus,
    details: impl Fn(&T) -> Value,
    reasons: impl Fn(&T) -> Vec<String>,
) -> RuleCell {
    match calc {
        Ok(calc) => RuleCell {
            status: status_text(status(&calc.result)),
            details: details(&calc.result),
            reasons: reasons(&calc.result),
            missing: Vec::new(),
            lines: lines(&calc.breakdown),
            review_key: String::new(),
            inputs: Vec::new(),
            override_: None,
        },
        Err(error) => RuleCell::bare(error_status(&error), vec![error.to_string()]),
    }
}

fn with_metrics(
    metrics: &Metrics<'_>,
    names: &[&str],
    evaluate: impl FnOnce(Vec<Decimal>) -> RuleCell,
) -> RuleCell {
    let mut cell = match metrics.get(names) {
        Value3::Ok(values) => evaluate(values),
        Value3::Missing(missing) => RuleCell {
            missing,
            ..RuleCell::bare("missing", vec!["缺少指标".into()])
        },
        Value3::Invalid(reason) => RuleCell::bare("error", vec![reason]),
    };
    cell.inputs = names.iter().map(|name| name.to_string()).collect();
    cell
}

fn count(value: Decimal, name: &str) -> Result<u32, CoreError> {
    if value.fract().is_zero() && value >= Decimal::ZERO {
        if let Ok(count) = u32::try_from(value.mantissa() / 10i128.pow(value.scale())) {
            return Ok(count);
        }
    }
    Err(CoreError::InvalidInput {
        field: name.into(),
        reason: format!("需要非负整数，实际为 {value}"),
    })
}

fn usd(amount: Decimal) -> Money {
    Money::new(amount, Currency::Usd)
}

pub(crate) fn d(value: Decimal) -> String {
    value.normalize().to_string()
}

fn evaluate_rules(
    params: &ParamSnapshot,
    metrics: &Metrics<'_>,
    risks: &[(RiskView, Option<RiskDecision>)],
    released: &[String],
) -> (Rules, Option<MarketTier>) {
    use metric::*;
    let mut tier = None;
    let market = with_metrics(metrics, &[TOP100_MONTHLY_UNITS, RANK5_MONTHLY_UNITS], |v| {
        let calc = market_tier(
            &MarketInput {
                top100_monthly_units: v[0],
                rank5_monthly_units: v[1],
            },
            params,
        );
        if let Ok(calc) = &calc {
            tier = Some(calc.result.tier);
        }
        evaluated(
            calc,
            |r| r.status,
            |r| {
                json!({
                    "tier": tier_text(r.tier),
                    "top100Units": d(v[0]),
                    "targetUnits": d(r.target_monthly_units),
                    "scenarios": {
                        "conservative": d(r.scenarios.conservative),
                        "target": d(r.scenarios.target),
                        "upside": d(r.scenarios.upside),
                    },
                })
            },
            |r| match r.tier {
                MarketTier::MidLarge => vec!["中大市场不研究".into()],
                _ => Vec::new(),
            },
        )
    });

    let concentration = with_metrics(
        metrics,
        &[
            LISTING_TOP3,
            LISTING_TOP100,
            BRAND_TOP3,
            BRAND_TOP100,
            SELLER_TOP3,
            SELLER_TOP100,
        ],
        |v| {
            let share = |i: usize| Share {
                top3_units: v[i],
                top100_units: v[i + 1],
            };
            let input = ConcentrationInput {
                listing: share(0),
                brand: share(2),
                seller: share(4),
            };
            evaluated(
                concentration(&input, params),
                |r| r.status,
                |r| {
                    let one = |s: &amazon_core::selection::ShareResult| json!({ "ratio": d(s.ratio), "band": band_text(s.band) });
                    json!({ "listing": one(&r.listing), "brand": one(&r.brand), "seller": one(&r.seller) })
                },
                |r| {
                    [
                        ("Listing", &r.listing),
                        ("品牌", &r.brand),
                        ("卖家", &r.seller),
                    ]
                    .into_iter()
                    .filter_map(|(name, s)| match s.band {
                        ConcentrationBand::Exclude => Some(format!("{name}口径超过上限")),
                        ConcentrationBand::Review => Some(format!("{name}口径需人工判断")),
                        _ => None,
                    })
                    .collect()
                },
            )
        },
    );

    let cpc_cell = with_metrics(metrics, &[PRICE, CORE_KEYWORD_CPC], |v| {
        let input = CpcInput {
            price: usd(v[0]),
            suggested_cpc: usd(v[1]),
        };
        evaluated(
            cpc(&input, params),
            |r| r.status,
            |r| {
                json!({
                    "price": d(v[0]),
                    "cpc": d(v[1]),
                    "cpcMultiple": d(r.cpc_multiple),
                    "multiplier": params.number(&amazon_core::ParamKey::new("screen_rule","cpc_price_multiple")).ok().map(|(n,_)|d(n)),
                    "withinPrice": r.within_price,
                    "lowPriceCapApplies": r.low_price_cap_applies,
                    "withinLowPriceCap": r.within_low_price_cap,
                })
            },
            |r| {
                let mut reasons = Vec::new();
                if !r.within_price {
                    reasons.push("CPC × 倍数不低于售价".into());
                }
                if !r.within_low_price_cap {
                    reasons.push("低价品 CPC 超过上限".into());
                }
                reasons
            },
        )
    });

    let retail = with_metrics(
        metrics,
        &[AMAZON_RETAIL_TOP5, AMAZON_BASICS_IN_HEAD, VC_IN_HEAD],
        |v| {
            let input = (|| {
                Ok(AmazonRetailInput {
                    retail_in_top5: count(v[0], AMAZON_RETAIL_TOP5)?,
                    amazon_basics_in_head: count(v[1], AMAZON_BASICS_IN_HEAD)? > 0,
                    vc_in_head: count(v[2], VC_IN_HEAD)?,
                })
            })();
            evaluated(
                input.and_then(|input| amazon_retail(&input, params)),
                |r| r.status,
                |_| json!({ "retailInTop5": d(v[0]), "vcInHead": d(v[2]), "basicsInHead": v[1] > Decimal::ZERO }),
                |r| r.reasons.clone(),
            )
        },
    );

    // 规则换版可能移除个别代码。已知项仍按原判定计算，未知项单独留待核对。
    let flags: Vec<RiskFlag> = risks
        .iter()
        .filter(|(risk, _)| risk.level.is_some())
        .map(|(risk, p2)| RiskFlag {
            code: risk.code.clone(),
            decision: match (risk.level, p2) {
                (Some("P0" | "P1"), _) if released.contains(&risk.id) => RiskDecision::Release,
                (Some("P2"), Some(decision)) => *decision,
                _ => RiskDecision::Undecided,
            },
        })
        .collect();
    let mut risk = evaluated(
        risk_screen(&flags, params),
        |r| r.status,
        |r| {
            Value::from(
                r.items
                    .iter()
                    .map(|item| {
                        json!({
                            "code": item.code,
                            "level": level_text(item.level),
                            "decision": decision_text(item.decision),
                            "status": status_text(item.status),
                        })
                    })
                    .collect::<Vec<_>>(),
            )
        },
        |r| {
            r.items
                .iter()
                .filter(|item| item.status != RuleStatus::Pass)
                .map(|item| match item.status {
                    RuleStatus::Pending => {
                        format!(
                            "{} {} 待人判定",
                            level_text(item.level),
                            review::risk_label(&item.code)
                        )
                    }
                    _ => format!(
                        "{} {}",
                        level_text(item.level),
                        review::risk_label(&item.code)
                    ),
                })
                .collect()
        },
    );

    for (unknown, _) in risks.iter().filter(|(r, _)| r.level.is_none()) {
        if risk.status == "pass" {
            risk.status = "pending";
        }
        risk.reasons
            .push(format!("{} 缺少有效的风险分级", unknown.label));
    }

    let finance = match tier {
        Some(MarketTier::Micro) => RuleCell::bare(
            "pending",
            vec!["请先核对计划发货日的成本、渠道与财务假设".into()],
        ),
        Some(_) => RuleCell::bare("notApplicable", vec!["非微小市场不套用".into()]),
        None => RuleCell::bare("pending", vec!["市场分层未算出".into()]),
    };

    (
        Rules {
            market,
            concentration,
            cpc: cpc_cell,
            amazon_retail: retail,
            risk,
            finance,
        },
        tier,
    )
}

fn conclude(rules: &Rules) -> Conclusion {
    let cells = [
        ("market", &rules.market),
        ("concentration", &rules.concentration),
        ("cpc", &rules.cpc),
        ("amazonRetail", &rules.amazon_retail),
        ("risk", &rules.risk),
        ("finance", &rules.finance),
    ];
    let rank = |status: &str| match status {
        "pass" => 0,
        "review" => 1,
        "pending" => 2,
        _ => 3,
    };
    let status = cells
        .iter()
        .map(|(rule, cell)| cell.effective(rule))
        .max_by_key(|status| rank(status))
        .unwrap_or("pass");
    let reasons = cells
        .iter()
        .filter(|(rule, cell)| cell.effective(rule) != "pass")
        .map(|(rule, cell)| {
            let label = RULE_LABELS
                .iter()
                .find(|(key, _)| key == rule)
                .map_or(*rule, |(_, label)| label);
            let detail = match cell.status {
                "missing" => format!("缺少 {} 项指标", cell.missing.len()),
                _ => cell.reasons.join("；"),
            };
            if detail.is_empty() {
                label.to_string()
            } else {
                format!("{label}：{detail}")
            }
        })
        .collect();
    Conclusion { status, reasons }
}

/// 规则参数是否齐全：每个默认规则键都要在计算日期有唯一生效版本。
fn rules_unavailable(params: &ParamSnapshot, as_of: NaiveDate) -> Vec<String> {
    default_screen_rules(
        as_of,
        ParamSource {
            document: None,
            entered_by: String::new(),
            confirmed_by: None,
            confirmed_at: None,
        },
    )
    .into_iter()
    .filter_map(|record| params.get(&record.key).err().map(|error| error.to_string()))
    .collect()
}

/// 读取一个选品任务的简化表，门槛按 `as_of`（计划发货日期）的参数快照计算。
pub fn view(conn: &Connection, task_id: &str, as_of: NaiveDate) -> Result<ShortlistView, String> {
    view_with_options(conn, task_id, as_of, &Options::default())
}

pub fn view_with_options(
    conn: &Connection,
    task_id: &str,
    as_of: NaiveDate,
    options: &Options,
) -> Result<ShortlistView, String> {
    let selection = options.validate()?;
    let task = crate::tasks::get(conn, task_id)?;
    if task.module != crate::tasks::Module::Selection {
        return Err("请选择选品任务。".into());
    }
    let records = param_store::records(conn)?;
    let params = ParamSnapshot::resolve(&records, as_of);
    let unavailable = rules_unavailable(&params, as_of);
    let can_load_defaults = missing_defaults(&records, as_of)
        .iter()
        .any(|rule| rule.key.table == SCREEN_RULE_TABLE);

    // 方案是否过期看当天的参数，和计划发货日期无关。
    let today = Local::now().date_naive();
    let candidates = candidates::list(conn, task_id)?;
    let mut checks = by_candidate(
        conn,
        task_id,
        &format!(
            "SELECT c.candidate_id, {} FROM ops_candidate_checks c
         JOIN ops_candidates p ON p.uid = c.candidate_id
         WHERE p.task_id = ?1 AND c.deleted = 0 ORDER BY c.code",
            CHECK_COLUMNS
                .split(", ")
                .map(|c| format!("c.{c}"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                Check {
                    id: r.get(1)?,
                    code: r.get(2)?,
                    passed: r.get(3)?,
                    reason: r.get(4)?,
                    version: r.get(5)?,
                    updated_by: r.get(6)?,
                    updated_at: r.get(7)?,
                },
            ))
        },
    )?;
    let mut overrides = by_candidate(
        conn,
        task_id,
        &format!(
            "SELECT {} FROM ops_rule_overrides o JOIN ops_candidates p ON p.uid = o.candidate_id
         WHERE p.task_id = ?1 AND o.deleted = 0 ORDER BY o.rule",
            OVERRIDE_COLUMNS
                .split(", ")
                .map(|c| format!("o.{c}"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        |r| override_row(r).map(|(candidate, o, _)| (candidate, o)),
    )?;
    let mut risks = by_candidate(
        conn,
        task_id,
        &format!(
            "SELECT r.candidate_id, r.uid, r.code, r.note, r.evidence_id, r.suggestion_id,
                    r.updated_by, r.updated_at, s.final_params, s.reason, r.version
             FROM ops_candidate_risks r JOIN ops_candidates c ON c.uid = r.candidate_id
             {}
             WHERE c.task_id = ?1 AND r.deleted = 0 ORDER BY r.code",
            review::DECISION_JOIN
        ),
        |r| {
            let code: String = r.get(2)?;
            let final_params: Option<String> = r.get(8)?;
            let p2 = p2_decision(final_params.as_deref()).map(RiskDecision::from);
            Ok((
                r.get::<_, String>(0)?,
                (
                    RiskView {
                        id: r.get(1)?,
                        label: review::risk_label(&code).into(),
                        code,
                        level: None,
                        decision: "undecided",
                        status: None,
                        note: r.get(3)?,
                        evidence_id: r.get(4)?,
                        suggestion_id: r.get(5)?,
                        decided_reason: r.get(9)?,
                        version: r.get(10)?,
                        updated_by: r.get(6)?,
                        updated_at: r.get(7)?,
                    },
                    p2,
                ),
            ))
        },
    )?;

    let legacy_p2 = legacy::list(conn, Some(task_id))?;
    let mut channels = std::collections::BTreeSet::new();
    let rows = candidates
        .into_iter()
        .map(|candidate| {
            let mut metrics: BTreeMap<String, Metric> = candidate
                .metrics
                .into_iter()
                .map(|m| (m.name.clone(), m))
                .collect();
            let (mut product, sources) =
                product::read(conn, task_id, &candidate.id, &candidate.asin, &mut metrics);
            if product.category.is_none() && task.input["source"] == "category" {
                product.category = task.input["value"].as_str().map(String::from);
            }
            let overrides = overrides.remove(&candidate.id).unwrap_or_default();
            let row_checks = checks.remove(&candidate.id).unwrap_or_default();
            let mut risks = risks.remove(&candidate.id).unwrap_or_default();
            for (risk, _) in risks.iter_mut() {
                risk.level = level_of(&params, &risk.code).ok().map(level_text);
                if risk.level != Some("P2") {
                    risk.decided_reason = None;
                }
            }
            let mut basis = review::ReleaseBasis::default();
            for (risk, _) in &risks {
                basis.add(&risk.id, risk.level, risk.version);
            }
            let risk_key = basis.key(&candidate.id, &params);
            let released: Vec<String> = overrides
                .iter()
                .filter(|o| o.rule == "risk" && basis.covered(&candidate.id, &params, &o.released))
                .flat_map(|o| o.released["risks"].as_array().cloned().unwrap_or_default())
                .filter_map(|id| id.as_str().map(str::to_string))
                .collect();
            let mut rules =
                evaluate_rules(&params, &Metrics { values: &metrics }, &risks, &released).0;
            let cost = cost::Request {
                asin: &candidate.asin,
                params: &params,
                metrics: &metrics,
                sources: &sources,
                selection: &selection,
            }
            .preview(&mut channels, &mut rules);
            if let Value::Array(items) = &rules.risk.details {
                for ((risk, _), item) in risks
                    .iter_mut()
                    .filter(|(risk, _)| risk.level.is_some())
                    .zip(items)
                {
                    risk.decision = match item["decision"].as_str() {
                        Some("release") => "release",
                        Some("exclude") => "exclude",
                        Some("continueWithConditions") => "continueWithConditions",
                        Some("needMoreInfo") => "needMoreInfo",
                        _ => "undecided",
                    };
                    risk.status = item["status"].as_str().map(|s| match s {
                        "pass" => "pass",
                        "review" => "review",
                        "pending" => "pending",
                        _ => "exclude",
                    });
                }
            }
            rules.risk.review_key = risk_key;
            for rule in RULES.into_iter().filter(|rule| *rule != "risk") {
                let cell = rules.get_mut(rule);
                if matches!(cell.status, "review" | "exclude") {
                    let sources: Vec<_> = cell
                        .inputs
                        .iter()
                        .filter_map(|name| metrics.get(name))
                        .map(|m| (&m.id, m.version))
                        .collect();
                    cell.review_key = review_key(json!([
                        candidate.id,
                        rule,
                        as_of.to_string(),
                        sources,
                        cell.details,
                        cell.lines
                    ]));
                }
            }
            for mut o in overrides {
                let cell = rules.get_mut(&o.rule);
                // 门槛明细与放行时不同（指标、规则版本或日期变了），放行失效。
                o.stale = if o.rule == "risk" {
                    !basis.covered(&candidate.id, &params, &o.released)
                } else {
                    cell.review_key.is_empty() || o.released["reviewKey"] != cell.review_key
                };
                cell.override_ = Some(o);
            }
            legacy::apply(&legacy_p2, &candidate.id, &mut rules.risk);
            let conclusion = conclude(&rules);
            let first_batch = replenish::brief(conn, task_id, &candidate.id, &records, today)
                .map_err(|error| error.message)?;
            Ok(ShortlistRow {
                id: candidate.id,
                asin: candidate.asin,
                marketplace: candidate.marketplace,
                title: candidate.title,
                product,
                cost,
                metrics,
                checks: row_checks,
                risks: risks.into_iter().map(|(risk, _)| risk).collect(),
                rules,
                conclusion,
                first_batch,
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(ShortlistView {
        task_id: task_id.into(),
        as_of: as_of.to_string(),
        rules_unavailable: unavailable,
        can_load_defaults,
        channels: channels.into_iter().collect(),
        legacy_p2,
        rows,
    })
}

fn by_candidate<T>(
    conn: &Connection,
    task_id: &str,
    sql: &str,
    row: impl FnMut(&Row<'_>) -> rusqlite::Result<(String, T)>,
) -> Result<BTreeMap<String, Vec<T>>, String> {
    let mut stmt = conn.prepare(sql).map_err(db_error)?;
    let rows = stmt.query_map([task_id], row).map_err(db_error)?;
    let mut out: BTreeMap<String, Vec<T>> = BTreeMap::new();
    for row in rows {
        let (candidate, value) = row.map_err(db_error)?;
        out.entry(candidate).or_default().push(value);
    }
    Ok(out)
}

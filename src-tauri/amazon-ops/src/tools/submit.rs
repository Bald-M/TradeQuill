//! 商品只能引用平台保存的来源，不接受 Agent 传入指标名、单位、值或结论。
//! 1688 是手工摘录的例外，原始链接与价阶单独留证，不当作已核准的报价。

use super::{
    asin, cache, evidence_missing, invalid, text_ok, work, Caller, Input, Result, ToolError,
};
use crate::{
    candidates::{self, MetricInput, NewCandidate, Provenance},
    evidence::{self, NewEvidence},
    tasks::Stage,
};
use rusqlite::{params, OptionalExtension, Transaction};
use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, value::RawValue, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Candidates {
    task_id: String,
    lease_id: String,
    /// 每批 1–50 个 ASIN，同一批不可重复。
    items: Vec<Product>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Product {
    asin: String,
    /// cache_lookup 返回的本任务 asin_list 或 asin_detail 证据。
    evidence_id: String,
}

fn stage_invalid() -> ToolError {
    ToolError::new("stage_invalid", "当前选品阶段不允许这项提交。")
}

fn decimal(text: &str) -> Result<Decimal> {
    if text.is_empty() || text.len() > 32 || !text.bytes().all(|c| c.is_ascii_digit() || c == b'.')
    {
        return Err(invalid("请输入非负十进制文本。"));
    }
    Decimal::from_str_exact(text).map_err(|_| invalid("十进制文本无效或超出范围。"))
}

// 只识别有明确单位的字段；未返回的指标不补零，不从标题、推算月销或父体销量猜测。
const FIELDS: &[(&str, &str, &str)] = &[
    ("price", "price", "USD"),
    ("monthlyUnits", "monthly_units", "件"),
    ("weightG", "weight", "g"),
    ("lengthCm", "length", "cm"),
    ("widthCm", "width", "cm"),
    ("heightCm", "height", "cm"),
    ("bsr", "bsr", "名"),
    ("rating", "rating", "星"),
    ("coreKeywordCpcUsd", "core_keyword_cpc", "USD"),
    ("top100MonthlyUnits", "top100_monthly_units", "件"),
    ("rank5MonthlyUnits", "rank5_monthly_units", "件"),
    ("listingTop3Units", "listing_top3_units", "件"),
    ("listingTop100Units", "listing_top100_units", "件"),
    ("brandTop3Units", "brand_top3_units", "件"),
    ("brandTop100Units", "brand_top100_units", "件"),
    ("sellerTop3Units", "seller_top3_units", "件"),
    ("sellerTop100Units", "seller_top100_units", "件"),
    ("amazonRetailTop5", "amazon_retail_top5", "个"),
    ("amazonBasicsInHead", "amazon_basics_in_head", "个"),
    ("vcInHead", "vc_in_head", "个"),
];

fn value_for(name: &str, unit: &str, raw: &RawValue) -> Result<Decimal> {
    // 数据源既可返回十进制文本，也可返回 JSON 数字。直接读取原始数字，避免经 f64 丢失末位。
    let text = raw.get();
    let value = if text.starts_with('"') {
        decimal(&serde_json::from_str::<String>(text).map_err(|_| evidence_missing())?)
    } else {
        decimal(text)
    }
    .map_err(|_| ToolError::new("invalid_evidence", "请核对证据中的十进制指标。"))?;
    let valid = match name {
        "rating" => value <= Decimal::from(5),
        "amazon_basics_in_head" => value == Decimal::ZERO || value == Decimal::ONE,
        "amazon_retail_top5" => value.fract().is_zero() && value <= Decimal::from(5),
        "bsr" => value > Decimal::ZERO && value.fract().is_zero(),
        "core_keyword_cpc" => true,
        _ if matches!(unit, "件" | "个") => value.fract().is_zero(),
        _ => value > Decimal::ZERO,
    };
    if !valid || value > Decimal::from(1_000_000_000_000_i64) {
        return Err(ToolError::new(
            "invalid_evidence",
            "证据中的原始指标超出有效范围。",
        ));
    }
    Ok(value)
}

type Fields<'a> = BTreeMap<String, &'a RawValue>;

fn content<'a>(json: &'a str, key: &str) -> Result<&'a str> {
    if !json.starts_with('{') {
        return Ok(json);
    }
    let fields: Fields = serde_json::from_str(json).map_err(|_| evidence_missing())?;
    Ok(fields.get(key).map_or(json, |v| v.get()))
}

fn text(fields: &Fields<'_>, key: &str) -> Option<String> {
    serde_json::from_str(fields.get(key)?.get()).ok()
}

// 详情只归属于请求中指定的商品。不能把源站返回的其他商品误当作查询目标。
fn product<'a>(row: &'a evidence::Evidence, asin: &str) -> Result<Fields<'a>> {
    let args = &row.arguments;
    let requested = match row.tool.as_str() {
        "asin_list" => true,
        "asin_detail" => match (args.get("asin"), args.get("asins")) {
            (Some(id), None) => id == asin,
            (None, Some(Value::Array(ids))) => ids.iter().any(|id| id == asin),
            _ => false,
        },
        _ => false,
    };
    if row.source != "sellersprite" || args["marketplace"] != "US" || !requested {
        return Err(evidence_missing());
    }
    let data = content(row.response.trim(), "data")?;
    let json = content(data, "items")?;
    let items: Vec<Fields> = if json.starts_with('[') {
        serde_json::from_str(json)
    } else {
        serde_json::from_str(json).map(|item| vec![item])
    }
    .map_err(|_| evidence_missing())?;
    let mut matches = items
        .into_iter()
        .filter(|item| text(item, "asin").as_deref() == Some(asin));
    let item = matches.next().ok_or_else(evidence_missing)?;
    if matches.next().is_some() {
        return Err(evidence_missing());
    }
    Ok(item)
}

impl Input for Candidates {
    fn run(self, tx: &Transaction<'_>, caller: &Caller) -> Result<Value> {
        let (task, _) = work::check(tx, caller, &self.task_id, &self.lease_id)?;
        if task.status != Stage::Screening {
            return Err(stage_invalid());
        }
        if self.items.is_empty() || self.items.len() > 50 {
            return Err(invalid("items 需要 1–50 个候选。"));
        }
        let actor = caller.actor();
        let mut seen = BTreeSet::new();
        let mut ids = Vec::new();
        for submission in self.items {
            let asin = asin(&submission.asin)?;
            if !seen.insert(asin.clone()) {
                return Err(invalid("同批 ASIN 不能重复。"));
            }
            let row = cache::verified(tx, &task.id, &submission.evidence_id)?;
            let item = product(&row, &asin)?;
            let title = text(&item, "title")
                .filter(|t| text_ok(t, 512))
                .ok_or_else(evidence_missing)?;
            let current: Option<String> = tx
                .query_row(
                    "SELECT id FROM ops_candidates
                 WHERE task_id=?1 AND marketplace='US' AND asin=?2 AND deleted=0",
                    params![task.id, asin],
                    |r| r.get(0),
                )
                .optional()?;
            let id = match current {
                Some(id) => id,
                None => candidates::create_in(
                    tx,
                    &actor,
                    NewCandidate {
                        task_id: task.id.clone(),
                        marketplace: "US".into(),
                        asin,
                        title,
                    },
                )?,
            };
            let mut count = 0;
            for &(field, name, unit) in FIELDS {
                let Some(raw) = item.get(field).filter(|v| v.get() != "null") else {
                    continue;
                };
                let value = value_for(name, unit, raw)?;
                candidates::set_metric_in(
                    tx,
                    &actor,
                    MetricInput {
                        candidate_id: id.clone(),
                        name: name.into(),
                        value,
                        unit: unit.into(),
                        provenance: Provenance::Evidence(row.id.clone()),
                    },
                )?;
                count += 1;
            }
            if count == 0 {
                return Err(evidence_missing());
            }
            ids.push(id);
        }
        Ok(json!({"candidateIds":ids}))
    }
}

pub(super) fn linked(
    tx: &Transaction<'_>,
    task: &str,
    candidate: &str,
    evidence: &str,
) -> Result<String> {
    tx.query_row(
        &format!(
            "SELECT c.asin FROM ops_candidates c JOIN ops_evidence e ON {}
             WHERE c.task_id=?1 AND c.id=?2 AND e.id=?3 AND c.deleted=0 AND e.deleted=0",
            cache::RELATED
        ),
        params![task, candidate, evidence],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(evidence_missing)
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Price {
    task_id: String,
    lease_id: String,
    candidate_id: String,
    /// 该候选对应的商品证据编号。
    evidence_id: String,
    /// 不带跟踪参数的 https://detail.1688.com/offer/数字.html。
    url: String,
    /// 起订量对应的人民币单价，正十进制文本。
    price_cny: String,
    moq: u32,
    /// 起订量以上的阶梯，按最少件数递增。
    #[serde(default)]
    tiers: Vec<Tier>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Tier {
    min_quantity: u32,
    price_cny: String,
}

fn price(text: &str) -> Result<Decimal> {
    let amount = decimal(text)?;
    if amount.is_zero() || amount > Decimal::from(100_000_000) || amount.scale() > 6 {
        return Err(invalid("priceCny 应为正数，最多六位小数。"));
    }
    Ok(amount)
}

impl Input for Price {
    fn run(self, tx: &Transaction<'_>, caller: &Caller) -> Result<Value> {
        let (task, _) = work::check(tx, caller, &self.task_id, &self.lease_id)?;
        if !matches!(task.status, Stage::Screening | Stage::Pricing) {
            return Err(stage_invalid());
        }
        let asin = linked(tx, &task.id, &self.candidate_id, &self.evidence_id)?;
        let origin = cache::verified(tx, &task.id, &self.evidence_id)?;
        product(&origin, &asin)?;
        if !self
            .url
            .strip_prefix("https://detail.1688.com/offer/")
            .and_then(|s| s.strip_suffix(".html"))
            .is_some_and(|id| {
                (1..=24).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
            })
        {
            return Err(invalid("url 应为不含查询参数的 1688 商品详情页。"));
        }
        if self.moq == 0 || self.tiers.len() > 20 {
            return Err(invalid("moq 应为正整数，tiers 最多 20 项。"));
        }
        let amount = price(&self.price_cny)?;
        let mut previous = self.moq;
        for tier in &self.tiers {
            if tier.min_quantity <= previous {
                return Err(invalid("各阶梯的起订量必须依次增加。"));
            }
            price(&tier.price_cny)?;
            previous = tier.min_quantity;
        }
        let actor = caller.actor();
        let arguments = json!({"candidateId":self.candidate_id,"evidenceId":self.evidence_id});
        let response = json!({
            "url":self.url,"priceCny":self.price_cny,"moq":self.moq,"tiers":self.tiers
        })
        .to_string();
        if let Some(metric) = candidates::metric(tx, &self.candidate_id, "purchase_price")? {
            if let Some(eid) = &metric.evidence_id {
                let previous = cache::verified(tx, &task.id, eid)?;
                if previous.source == "1688"
                    && previous.requested_by == actor.to_string()
                    && previous.arguments == arguments
                    && previous.response == response
                {
                    return Ok(json!({"evidenceId":eid,"metric":metric}));
                }
            }
        }
        let eid = evidence::record_in(
            tx,
            &actor,
            NewEvidence {
                task_id: Some(task.id),
                source: "1688".into(),
                tool: "price_1688_submit".into(),
                arguments,
                response,
                device: "local".into(),
                quota_used: 0,
            },
        )?;
        let metric = candidates::set_metric_in(
            tx,
            &actor,
            MetricInput {
                candidate_id: self.candidate_id,
                name: "purchase_price".into(),
                unit: "CNY".into(),
                value: amount,
                provenance: Provenance::Evidence(eid.clone()),
            },
        )?;
        Ok(json!({"evidenceId":eid,"metric":metric}))
    }
}

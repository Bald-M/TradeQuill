//! 商品只能引用平台保存的来源，不接受 Agent 传入指标名、单位、值或结论。
//! 1688 是手工摘录的例外，原始链接与价阶单独留证，不当作已核准的报价。

use super::{
    asin, cache, evidence_missing, invalid, report, text_ok, work, Caller, Input, Result, ToolError,
};
use crate::{
    candidates::{self, MetricInput, NewCandidate, Provenance},
    evidence::{self, NewEvidence},
    tasks::Stage,
};
use rusqlite::{params, OptionalExtension, Transaction};
use rust_decimal::{prelude::ToPrimitive, Decimal};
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
    /// 可选。按报告模板提交完整六项及理由，不能自填评分。
    checks: Option<BTreeMap<String, report::Check>>,
    /// 仅提交风险代码和文字依据。级别与处理结果由平台和人决定。
    #[serde(default)]
    risks: Vec<Risk>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Risk {
    code: String,
    note: String,
}

fn stage_invalid() -> ToolError {
    ToolError::new("stage_invalid", "当前选品阶段不允许这项提交。")
}

pub(super) fn decimal(text: &str) -> Result<Decimal> {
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

fn measurement(raw: &RawValue) -> Result<Decimal> {
    // 数据源既可返回十进制文本，也可返回 JSON 数字。直接读取原始数字，避免经 f64 丢失末位。
    let text = raw.get();
    if text.starts_with('"') {
        decimal(&serde_json::from_str::<String>(text).map_err(|_| evidence_missing())?)
    } else {
        decimal(text)
    }
    .map_err(|_| ToolError::new("invalid_evidence", "请核对证据中的十进制指标。"))
}

pub(crate) fn value_for(name: &str, unit: &str, raw: &RawValue) -> Result<Decimal> {
    let value = measurement(raw)?;
    let valid = match name {
        "rating" => value <= Decimal::from(5),
        "amazon_basics_in_head" => value == Decimal::ZERO || value == Decimal::ONE,
        "amazon_retail_top5" => value.fract().is_zero() && value <= Decimal::from(5),
        "bsr" => value > Decimal::ZERO && value.fract().is_zero(),
        "core_keyword_cpc" => true,
        "keyword_concentration" => value <= Decimal::ONE,
        _ if matches!(unit, "件" | "个" | "次") => value.fract().is_zero(),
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

pub(crate) type Fields<'a> = BTreeMap<String, &'a RawValue>;

fn content<'a>(json: &'a str, key: &str) -> Result<&'a str> {
    if !json.starts_with('{') {
        return Ok(json);
    }
    let fields: Fields = serde_json::from_str(json).map_err(|_| evidence_missing())?;
    Ok(fields.get(key).map_or(json, |v| v.get()))
}

pub(crate) fn text(fields: &Fields<'_>, key: &str) -> Option<String> {
    serde_json::from_str(fields.get(key)?.get()).ok()
}

// 详情只归属于请求中指定的商品。不能把源站返回的其他商品误当作查询目标。
pub(crate) fn product<'a>(row: &'a evidence::Evidence, asin: &str) -> Result<Fields<'a>> {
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

/// Top100 样本里的一个商品，按月销量从高到低排列。
pub(crate) struct SampleRow {
    pub(crate) asin: String,
    pub(crate) title: Option<String>,
    /// 只认美元售价，没有或币种不符时为空。
    pub(crate) price: Option<Decimal>,
    pub(crate) monthly_sales: u32,
    /// 补充字段缺失和格式错误须分别显示，都不影响已核验的月销量。
    pub(crate) bsr: Option<Result<u64>>,
    pub(crate) retail: Option<Result<bool>>,
}

// 只从同一精准类目的完整首页计算。缺项、乱序或混用销量口径时不生成市场指标。
fn market_sample(row: &evidence::Evidence, task_input: &Value) -> Option<(Decimal, Decimal)> {
    let rows = market_rows(row, task_input)?;
    let total: u64 = rows.iter().map(|item| u64::from(item.monthly_sales)).sum();
    Some((Decimal::from(total), Decimal::from(rows[4].monthly_sales)))
}

/// 市场指标和报告的竞品样本共用同一份校验。
pub(crate) fn market_rows(row: &evidence::Evidence, task_input: &Value) -> Option<Vec<SampleRow>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Sample {
        data_mode: String,
        page: Page,
        items: Vec<Item>,
    }
    #[derive(Deserialize)]
    struct Page {
        cursor: u32,
        size: u32,
        truncated: bool,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Item {
        asin: String,
        monthly_sales: u32,
        monthly_sales_scope: String,
        node_id_path: String,
        // 只用于展示，缺少或格式不对时不影响市场指标。
        title: Option<Value>,
        price: Option<Box<RawValue>>,
        currency: Option<Value>,
        bsr: Option<Box<RawValue>>,
        is_amazon_retail: Option<Value>,
    }
    let args = &row.arguments;
    let category = args["categoryId"].as_str()?;
    if row.tool != "asin_list"
        || args.get("keyword").is_some()
        || args["categoryIdExact"] != true
        || !cache::category_path(category)
        || (task_input["source"] == "category"
            && task_input["value"]
                .as_str()
                .is_some_and(cache::category_path)
            && task_input["value"] != category)
        || args["orderField"] != "total_units"
        || args["desc"] != true
        || args["bestSellingVariant"] != true
        || args["page"]["size"] != 100
    {
        return None;
    }
    let sample: Sample = serde_json::from_str(&row.response).ok()?;
    if sample.data_mode != "NEAR_30_DAYS"
        || sample.page.cursor != 0
        || sample.page.truncated
        || sample.page.size != 100
        || sample.items.len() != 100
    {
        return None;
    }
    let mut seen = BTreeSet::new();
    let mut previous = u32::MAX;
    let mut rows = Vec::with_capacity(sample.items.len());
    for item in sample.items {
        let asin = asin(&item.asin).ok()?;
        if item.node_id_path != category
            || item.monthly_sales_scope != "representative_variant"
            || !seen.insert(asin.clone())
            || item.monthly_sales > previous
        {
            return None;
        }
        previous = item.monthly_sales;
        let usd = item.currency.is_none_or(|currency| currency == "USD");
        rows.push(SampleRow {
            asin,
            title: item
                .title
                .and_then(|title| title.as_str().map(str::to_string))
                .filter(|title| text_ok(title, 512)),
            price: item
                .price
                .filter(|_| usd)
                .and_then(|raw| value_for("price", "USD", &raw).ok()),
            monthly_sales: item.monthly_sales,
            bsr: item.bsr.map(|raw| {
                value_for("bsr", "名", &raw)?
                    .to_u64()
                    .ok_or_else(evidence_missing)
            }),
            retail: item
                .is_amazon_retail
                .map(|value| value.as_bool().ok_or_else(evidence_missing)),
        });
    }
    Some(rows)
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
            let id = candidates::upsert_in(
                tx,
                &actor,
                NewCandidate {
                    task_id: task.id.clone(),
                    marketplace: "US".into(),
                    asin,
                    title,
                },
            )?;
            if item.contains_key("currency") && text(&item, "currency").as_deref() != Some("USD") {
                return Err(evidence_missing());
            }
            let mut metrics = super::package::measurements(&item);
            if let Some((total, fifth)) = market_sample(&row, &task.input) {
                metrics.push(("top100_monthly_units", "件", total));
                metrics.push(("rank5_monthly_units", "件", fifth));
            }
            // 畅销代表变体的估算不混入普通月销量，详情缺少口径时不猜测。
            if text(&item, "monthlySalesScope").as_deref() == Some("representative_variant") {
                if let Some(raw) = item.get("monthlySales").filter(|v| v.get() != "null") {
                    let name = "representative_monthly_units";
                    metrics.push((name, "件", value_for(name, "件", raw)?));
                }
            }
            for &(field, name, unit) in FIELDS {
                let Some(raw) = item.get(field).filter(|v| v.get() != "null") else {
                    continue;
                };
                metrics.push((name, unit, value_for(name, unit, raw)?));
            }
            if metrics.is_empty() {
                return Err(evidence_missing());
            }
            let mut distinct = BTreeSet::new();
            for (name, unit, value) in metrics {
                if !distinct.insert(name) {
                    return Err(evidence_missing());
                }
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
            }
            if let Some(checks) = submission.checks {
                if !report::valid_checks(&checks) {
                    return Err(invalid("请按模板填写完整六项判断和不含数字的理由。"));
                }
                for (code, check) in checks {
                    crate::shortlist::set_check_in(
                        tx,
                        &actor,
                        &id,
                        &code,
                        check.passed,
                        &check.reason,
                    )?;
                }
            }
            if submission.risks.len() > 32 {
                return Err(invalid("每个候选一次最多提交 32 项风险。"));
            }
            let mut flags = BTreeSet::new();
            for risk in submission.risks {
                if !text_ok(&risk.code, 80)
                    || !text_ok(&risk.note, 300)
                    || risk.note.chars().any(char::is_numeric)
                    || !flags.insert(risk.code.clone())
                {
                    return Err(invalid("风险代码须唯一，备注须为不含数字的文字。"));
                }
                // 重试只接受依据完全相同的标记，不允许用新证据覆盖已有人工判定。
                let existing: Option<(String,Option<String>)> = tx.query_row(
                    "SELECT evidence_id, note FROM ops_candidate_risks WHERE candidate_id=?1 AND code=?2 AND deleted=0",
                    params![id, risk.code], |r|Ok((r.get(0)?,r.get(1)?))
                ).optional()?;
                if let Some((source, note)) = existing {
                    if source == row.id && note.as_deref() == Some(risk.note.trim()) {
                        continue;
                    }
                    return Err(ToolError::new(
                        "risk_conflict",
                        "该风险已有不同的依据，请人核对。",
                    ));
                }
                crate::shortlist::flag_risk_in(
                    tx,
                    &actor,
                    crate::shortlist::NewRisk {
                        candidate_id: id.clone(),
                        code: risk.code,
                        note: Some(risk.note),
                        evidence_id: row.id.clone(),
                    },
                    chrono::Local::now().date_naive(),
                )
                .map_err(|_| {
                    ToolError::new(
                        "risk_unavailable",
                        "请核对风险代码和当天生效的风险分级参数。",
                    )
                })?;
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
             WHERE c.task_id=?1 AND c.uid=?2 AND e.uid=?3 AND c.deleted=0 AND e.deleted=0",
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

pub(crate) fn valid_offer(url: &str) -> bool {
    url.strip_prefix("https://detail.1688.com/offer/")
        .and_then(|s| s.strip_suffix(".html"))
        .is_some_and(|id| (1..=24).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()))
}

impl Input for Price {
    fn run(self, tx: &Transaction<'_>, caller: &Caller) -> Result<Value> {
        let (task, _) = work::check(tx, caller, &self.task_id, &self.lease_id)?;
        if !matches!(task.status, Stage::Screening | Stage::Pricing)
            && !work::late_prices(tx, &task)?.contains(&self.candidate_id)
        {
            return Err(stage_invalid());
        }
        let asin = linked(tx, &task.id, &self.candidate_id, &self.evidence_id)?;
        let origin = cache::verified(tx, &task.id, &self.evidence_id)?;
        product(&origin, &asin)?;
        if !valid_offer(&self.url) {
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
            None,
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

//! 费率、装箱和销售假设都由负责人维护。调用方只指定候选和发货日，
//! 重量、尺寸、售价和采购价取自本次事务中的证据，试算与历史查询共用输出。

use super::{
    evidence_missing, invalid, query, text_ok, untrusted, Caller, Input, Result, ToolError,
};
use crate::params;
use amazon_core::{
    cost::{
        self, Carton, Cost, CostInput, CostMatrix, Declaration, Inventory, Product, Season, Seller,
    },
    BreakdownLine, Calculation, CoreError, Currency, Dimensions, Length, Money, ParamKey,
    ParamSnapshot, Weight,
};
use chrono::NaiveDate;
use rusqlite::{OptionalExtension, Transaction};
use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Estimate {
    candidate_id: String,
    /// 计划发货日期 YYYY-MM-DD。
    ship_on: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
enum Period {
    OffPeak,
    Peak,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Quote {
    channel: String,
    /// 计划发货日期 YYYY-MM-DD。
    ship_on: String,
    season: Period,
}

fn date(s: &str) -> Result<NaiveDate> {
    s.parse::<NaiveDate>()
        .ok()
        .filter(|day| s.len() == 10 && day.to_string() == s)
        .ok_or_else(|| invalid("请使用有效的 YYYY-MM-DD 发货日期。"))
}

impl Input for Quote {
    fn run(self, tx: &Transaction<'_>, _: &Caller) -> Result<Value> {
        if !text_ok(&self.channel, 128) {
            return Err(invalid("channel 需要渠道键。"));
        }
        let snapshot = ParamSnapshot::resolve(&params::records(tx)?, date(&self.ship_on)?);
        let period = match self.season {
            Period::OffPeak => "off_peak",
            Period::Peak => "peak",
        };
        let key = ParamKey::new("freight_quote", format!("{}/{period}", self.channel));
        let (quote, reference) = snapshot.json(&key).map_err(|_| {
            ToolError::new(
                "quote_unavailable",
                "该渠道、时段和日期没有可用的已确认报价。",
            )
        })?;
        if !quote.is_object() || super::contains_credential(&quote.to_string()) {
            return Err(ToolError::new(
                "quote_unavailable",
                "请负责人核对该条报价。",
            ));
        }
        Ok(
            json!({"asOf":self.ship_on,"parameter":params::reference(&reference),"quote":untrusted(quote)}),
        )
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Plan {
    pub(crate) channels: Vec<String>,
    fee_group: String,
    category: String,
    boxing_cny: String,
    labeling_and_packing_cny: String,
    factory_labeled: bool,
    customs: Option<Customs>,
    cartons: Vec<Packing>,
    placement: String,
    seller: Account,
    hold_days: Option<u16>,
    daily_sales: String,
    turnover_days: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Customs {
    hts: String,
    value_usd: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Packing {
    count: u32,
    units: u32,
    dimensions_cm: [String; 3],
    gross_weight_g: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Account {
    professional: bool,
    first_received_on: Option<String>,
    daily_volume_ft3: String,
    utilization_weeks: String,
    supply_days30: String,
    supply_days90: String,
}

pub(super) fn bad_plan() -> ToolError {
    ToolError::new(
        "cost_plan_unavailable",
        "请负责人核对该 ASIN 的已生效装箱、销售和渠道方案。",
    )
}

fn amount(text: &str) -> Result<Decimal> {
    Decimal::from_str_exact(text)
        .ok()
        .filter(|v| *v >= Decimal::ZERO && *v <= Decimal::from(1_000_000_000u32))
        .ok_or_else(bad_plan)
}

fn dimensions([length, width, height]: [Decimal; 3]) -> Dimensions {
    Dimensions {
        length: Length::from_cm(length),
        width: Length::from_cm(width),
        height: Length::from_cm(height),
    }
}

// 桌面简化表和 Agent 试算共享输入顺序、单位、来源与经人确认的装箱方案。
pub(crate) const COST_METRICS: [(&str, &str, &str); 6] = [
    ("weight", "g", "sellersprite"),
    ("length", "cm", "sellersprite"),
    ("width", "cm", "sellersprite"),
    ("height", "cm", "sellersprite"),
    ("price", "USD", "sellersprite"),
    ("purchase_price", "CNY", "1688"),
];

/// 成本口径的一项原始数据：名称、单位和来源都要对上，且为正数。
pub(crate) fn cost_metric<'a>(
    metrics: &'a [query::Metric],
    (name, unit, source): (&str, &str, &str),
) -> Option<&'a query::Metric> {
    metrics.iter().find(|m| {
        m.name == name
            && m.unit == unit
            && m.data["origin"]["source"] == source
            && m.value > Decimal::ZERO
    })
}

pub(crate) fn valid_channel(key: &str) -> bool {
    text_ok(key, 128) && key.trim() == key
}

pub(crate) fn plan_for(
    snapshot: &ParamSnapshot,
    asin: &str,
) -> Result<(Plan, amazon_core::ParamRef)> {
    let key = ParamKey::new("selection.costPlan", format!("US/{asin}"));
    let (config, reference) = snapshot.json(&key).map_err(|_| bad_plan())?;
    let plan: Plan = serde_json::from_value(config.clone()).map_err(|_| bad_plan())?;
    // 简化表只试算所选渠道，须在缩小范围前校验整份方案，和多渠道重算保持一致。
    let mut seen = std::collections::BTreeSet::new();
    if plan.channels.is_empty()
        || plan.channels.len() > 16
        || plan
            .channels
            .iter()
            .any(|k| !valid_channel(k) || !seen.insert(k))
    {
        return Err(bad_plan());
    }
    Ok((plan, reference))
}

impl Plan {
    pub(crate) fn build(self, ship_on: NaiveDate, raw: [Decimal; 6]) -> Result<CostInput> {
        let [weight, length, width, height, price, purchase] = raw;
        if self.cartons.len() > 100 {
            return Err(bad_plan());
        }
        let cartons = self
            .cartons
            .into_iter()
            .map(|b| {
                let [l, w, h] = b.dimensions_cm;
                Ok(Carton {
                    count: b.count,
                    units: b.units,
                    dimensions: dimensions([amount(&l)?, amount(&w)?, amount(&h)?]),
                    gross_weight: Weight::from_g(amount(&b.gross_weight_g)?),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let customs = self
            .customs
            .map(|c| -> Result<_> {
                Ok(Declaration {
                    hts: c.hts,
                    value: Money::new(amount(&c.value_usd)?, Currency::Usd),
                })
            })
            .transpose()?;
        let seller = self.seller;
        Ok(CostInput {
            ship_on,
            channels: self.channels,
            cartons,
            placement: self.placement,
            product: Product {
                dimensions: dimensions([length, width, height]),
                weight: Weight::from_g(weight),
                price: Money::new(price, Currency::Usd),
                purchase: Money::new(purchase, Currency::Cny),
                category: self.category,
                fee_group: self.fee_group,
                boxing: Money::new(amount(&self.boxing_cny)?, Currency::Cny),
                labeling_and_packing: Money::new(
                    amount(&self.labeling_and_packing_cny)?,
                    Currency::Cny,
                ),
                factory_labeled: self.factory_labeled,
                customs,
            },
            seller: Seller {
                professional: seller.professional,
                first_received_on: seller
                    .first_received_on
                    .map(|s| s.parse().map_err(|_| bad_plan()))
                    .transpose()?,
                daily_volume_ft3: amount(&seller.daily_volume_ft3)?,
                utilization_weeks: amount(&seller.utilization_weeks)?,
                supply_days_30: amount(&seller.supply_days30)?,
                supply_days_90: amount(&seller.supply_days90)?,
            },
            inventory: self
                .hold_days
                .map_or(Inventory::SellThrough, Inventory::HoldDays),
            daily_sales: amount(&self.daily_sales)?,
            turnover_days: self.turnover_days,
        })
    }
}

fn calculation_error(error: &CoreError) -> ToolError {
    match error {
        CoreError::InvalidInput { .. } | CoreError::CurrencyMismatch { .. } => bad_plan(),
        _ => ToolError::new(
            "rate_unavailable",
            "请核对计划发货日适用的费率、汇率及其版本。",
        ),
    }
}

pub(crate) fn money(m: Money) -> Value {
    json!({"amount":m.amount.normalize().to_string(),"currency":m.currency.to_string()})
}

fn cell(result: &std::result::Result<Cost, CoreError>) -> Value {
    let c = match result {
        Ok(c) => c,
        Err(e) => return json!({"error":calculation_error(e)}),
    };
    json!({
        "sizeTier":c.size_tier, "shippingWeightLb":c.shipping_weight_lb.normalize().to_string(),
        "lowPrice":c.low_price, "handling":money(c.handling),
        "freight":{"total":money(c.freight.total),"perUnit":money(c.freight.per_unit),
            "transitDays":c.freight.transit_days,"arrivalOn":c.freight.arrival_on.to_string()},
        "duty":money(c.duty),"baseFulfillment":money(c.base_fulfillment),
        "fulfillment":money(c.fulfillment),"fuel":money(c.fuel),"commission":money(c.commission),
        "storage":money(c.storage),"placement":money(c.placement),"lowInventory":money(c.low_inventory),
        "landed":money(c.landed),"complete":money(c.complete),"breakEven":money(c.break_even),
        "capitalCost":money(c.capital_cost),"cashTied":money(c.cash_tied),"purchaseCeiling":money(c.purchase_ceiling),
        "grossProfit":money(c.gross_profit),"grossMargin":c.gross_margin.normalize().to_string(),
        "roi":c.roi.normalize().to_string(),
    })
}

impl Input for Estimate {
    fn run(self, tx: &Transaction<'_>, caller: &Caller) -> Result<Value> {
        let ship_on = date(&self.ship_on)?;
        let snapshot = ParamSnapshot::resolve(&params::records(tx)?, ship_on);
        let trial = estimate(tx, &self.candidate_id, &snapshot)?;
        let id = trial.save(tx, &caller.actor())?;
        query::calculation(tx, &id)
    }
}

/// 费率变动预览只试算，确认重算时才与 MCP 走同一个保存入口。
pub(crate) struct Trial {
    task_id: String,
    /// 人另填了目标日销的试算单独归类，不当作该产品最新的成本试算。
    kind: &'static str,
    pub(crate) input: Value,
    pub(crate) calculation: Calculation<Value>,
    pub(crate) cost_input: CostInput,
    pub(crate) matrix: CostMatrix,
}

impl Trial {
    pub(crate) fn save(&self, tx: &Transaction<'_>, actor: &crate::Actor) -> Result<String> {
        Ok(params::record_calculation_in(
            tx,
            actor,
            Some(self.task_id.clone()),
            self.kind,
            &self.input,
            &self.calculation,
        )?)
    }

    /// 报告引用的试算。已有相同记录时不再另存。
    pub(crate) fn save_once(&self, tx: &Transaction<'_>, actor: &crate::Actor) -> Result<String> {
        Ok(params::record_once_in(
            tx,
            actor,
            &self.task_id,
            self.kind,
            &self.input,
            &self.calculation,
        )?)
    }
}

pub(crate) fn estimate(
    tx: &Transaction<'_>,
    candidate_id: &str,
    snapshot: &ParamSnapshot,
) -> Result<Trial> {
    estimate_with(tx, candidate_id, snapshot, None)
}

/// `daily_sales` 为空时用已确认方案的日销。
pub(crate) fn estimate_with(
    tx: &Transaction<'_>,
    candidate_id: &str,
    snapshot: &ParamSnapshot,
    daily_sales: Option<Decimal>,
) -> Result<Trial> {
    let ship_on = snapshot.as_of();
    let metrics = query::for_candidate(tx, candidate_id)?;
    let mut inputs = Vec::new();
    let mut raw = [Decimal::ZERO; 6];
    for (slot, key) in raw.iter_mut().zip(COST_METRICS) {
        let m = cost_metric(&metrics, key).ok_or_else(evidence_missing)?;
        inputs.push(&m.data);
        *slot = m.value;
    }
    let (task_id,asin):(String,String) = tx.query_row(
            "SELECT task_id,asin FROM ops_candidates WHERE uid=?1 AND marketplace='US' AND deleted=0",
            [candidate_id],|r|Ok((r.get(0)?,r.get(1)?)),
        ).optional()?.ok_or_else(evidence_missing)?;
    let (plan, reference) = plan_for(snapshot, &asin)?;
    let mut input = plan.build(ship_on, raw)?;
    if let Some(units) = daily_sales {
        input.daily_sales = units;
    }
    let Calculation {
        result,
        mut breakdown,
    } = cost::cost_matrix(&input, snapshot).map_err(|e| calculation_error(&e))?;
    // 单个渠道缺价时保留其余格子。整张表都没有结果时，不能生成可引用的试算编号。
    if !result
        .rows
        .iter()
        .any(|row| row.off_peak.is_ok() || row.peak.is_ok())
    {
        return Err(result
            .rows
            .first()
            .and_then(|row| row.off_peak.as_ref().err())
            .map(calculation_error)
            .unwrap_or_else(bad_plan));
    }
    breakdown.lines.push(BreakdownLine {
        item: if daily_sales.is_some() {
            "本次输入的目标日销"
        } else {
            "试算方案的日销假设"
        }
        .into(),
        value: input.daily_sales,
        unit: "件/日".into(),
        params: vec![reference],
    });
    let season = match result.planned_season {
        Season::OffPeak => "offPeak",
        Season::Peak => "peak",
    };
    let rows = result
        .rows
        .iter()
        .map(|row| {
            json!({
                "channel":row.channel,"offPeak":cell(&row.off_peak),"peak":cell(&row.peak)
            })
        })
        .collect::<Vec<_>>();
    let output = json!({"plannedSeason":season,"rows":rows,"warnings":result.warnings});
    let mut request =
        json!({"candidateId":candidate_id,"shipOn":ship_on.to_string(),"metrics":inputs});
    if let Some(units) = daily_sales {
        request["dailySales"] = json!(units.normalize().to_string());
    }
    Ok(Trial {
        task_id,
        kind: if daily_sales.is_some() {
            "selection.reportCost"
        } else {
            "cost.estimate"
        },
        input: request,
        calculation: Calculation {
            result: output,
            breakdown,
        },
        cost_input: input,
        matrix: result,
    })
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct QuoteDraft {
    task_id: String,
    lease_id: String,
    /// 报价原文（不接受文件路径或凭据）。
    original_text: String,
    forwarder: String,
    contact: String,
    channel: String,
    destination: String,
    effective_from: String,
    /// 结束日不含当天，未提供时由平台按生效期参数补全。
    effective_to: Option<String>,
    period: crate::rates::Period,
    /// 与 quote_get 返回的报价同构。billing 为 actual_kg、m3 或 {"kg":{"divisor_cm3":"6000"}}。
    /// minimum、bands（from/rate）、extra_flat、extra_per_carton、extra_rate 为非负十进制文本；
    /// currency 为 CNY/USD，transit_days 为整数，tax_included 为布尔值。
    quote: Value,
}

impl Input for QuoteDraft {
    fn run(self, tx: &Transaction<'_>, caller: &Caller) -> Result<Value> {
        use crate::rates::{self, Detail, Draft, Source};
        super::work::check(tx, caller, &self.task_id, &self.lease_id)?;
        if self.original_text.trim().is_empty() || super::credential_in_json(&json!(&self)) {
            return Err(invalid("请提供不含凭据的报价原文和报价字段。"));
        }
        let source = Source {
            name: "Agent 报价原文.txt".into(),
            tool: "text".into(),
            content: self.original_text.into_bytes(),
            mapping: None,
        };
        let draft = Draft {
            effective_from: self.effective_from,
            effective_to: self.effective_to,
            detail: Detail::Freight {
                forwarder: self.forwarder,
                contact: self.contact,
                channel: self.channel,
                destination: self.destination,
                period: self.period,
                quote: self.quote,
            },
        };
        let saved =
            rates::submit_in(tx, &caller.actor(), source, vec![draft]).map_err(
                |err| match err.code {
                    "rate_invalid" => {
                        invalid("请核对渠道、日期、十进制费用、档位、时效和包税字段。")
                    }
                    _ => ToolError::unavailable(),
                },
            )?;
        Ok(json!(saved[0]))
    }
}

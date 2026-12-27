//! 直接调用 #60 的确定性规则，不能从工具参数指定阈值或回填结果。
use super::{evidence_missing, query, Caller, Input, Result, ToolError};
use crate::params;
use amazon_core::{
    selection::{
        self, AmazonRetailInput, ConcentrationInput, CpcInput, MarketInput, MarketTier, RuleStatus,
        Share,
    },
    Currency, Money, ParamSnapshot,
};
use chrono::Local;
use rusqlite::Transaction;
use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
enum Rule {
    Market,
    Concentration,
    Cpc,
    AmazonRetail,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Evaluate {
    candidate_id: String,
    rule: Rule,
}

fn status(value: RuleStatus) -> &'static str {
    match value {
        RuleStatus::Pass => "pass",
        RuleStatus::Exclude => "exclude",
        RuleStatus::Review => "review",
        RuleStatus::Pending => "pending",
    }
}

impl Input for Evaluate {
    fn run(self, tx: &Transaction<'_>, caller: &Caller) -> Result<Value> {
        let metrics = query::for_candidate(tx, &self.candidate_id)?;
        let mut inputs = Vec::new();
        let mut get = |name: &str, unit: &str| -> Result<Decimal> {
            let metric = metrics
                .iter()
                .find(|m| m.name == name && m.unit == unit)
                .ok_or_else(evidence_missing)?;
            inputs.push(&metric.data);
            Ok(metric.value)
        };
        let snapshot = ParamSnapshot::resolve(&params::records(tx)?, Local::now().date_naive());
        let unavailable = |_| {
            ToolError::new(
                "rules_unavailable",
                "请核对所需指标及规则参数、版本和生效期。",
            )
        };
        let (output, details) = match self.rule {
            Rule::Market => {
                let input = MarketInput {
                    top100_monthly_units: get("top100_monthly_units", "件")?,
                    rank5_monthly_units: get("rank5_monthly_units", "件")?,
                };
                let result = selection::market_tier(&input, &snapshot).map_err(unavailable)?;
                let m = result.result;
                let tier = match m.tier {
                    MarketTier::MidLarge => "midLarge",
                    MarketTier::Small => "small",
                    MarketTier::Micro => "micro",
                };
                (
                    json!({"tier":tier,"status":status(m.status),"targetMonthlyUnits":m.target_monthly_units.normalize().to_string(),
                    "conservative":m.scenarios.conservative.normalize().to_string(),"upside":m.scenarios.upside.normalize().to_string()}),
                    result.breakdown,
                )
            }
            Rule::Cpc => {
                let input = CpcInput {
                    price: Money::new(get("price", "USD")?, Currency::Usd),
                    suggested_cpc: Money::new(get("core_keyword_cpc", "USD")?, Currency::Usd),
                };
                let result = selection::cpc(&input, &snapshot).map_err(unavailable)?;
                (
                    json!({"status":status(result.result.status),"multiple":result.result.cpc_multiple.normalize().to_string()}),
                    result.breakdown,
                )
            }
            Rule::Concentration => {
                let mut share = |scope: &str| -> Result<Share> {
                    Ok(Share {
                        top3_units: get(&format!("{scope}_top3_units"), "件")?,
                        top100_units: get(&format!("{scope}_top100_units"), "件")?,
                    })
                };
                let input = ConcentrationInput {
                    listing: share("listing")?,
                    brand: share("brand")?,
                    seller: share("seller")?,
                };
                let result = selection::concentration(&input, &snapshot).map_err(unavailable)?;
                let c = result.result;
                (
                    json!({"status":status(c.status),"listing":c.listing.ratio.normalize().to_string(),
                    "brand":c.brand.ratio.normalize().to_string(),"seller":c.seller.ratio.normalize().to_string()}),
                    result.breakdown,
                )
            }
            Rule::AmazonRetail => {
                let mut count = |key| -> Result<u32> {
                    get(key, "个")?
                        .normalize()
                        .to_string()
                        .parse()
                        .map_err(|_| evidence_missing())
                };
                let input = AmazonRetailInput {
                    retail_in_top5: count("amazon_retail_top5")?,
                    amazon_basics_in_head: count("amazon_basics_in_head")? != 0,
                    vc_in_head: count("vc_in_head")?,
                };
                let result = selection::amazon_retail(&input, &snapshot).map_err(unavailable)?;
                (
                    json!({"status":status(result.result.status),"reasons":result.result.reasons}),
                    result.breakdown,
                )
            }
        };
        Ok(
            json!({"candidateId":self.candidate_id,"rule":self.rule,"inputs":inputs,
            "tool":"rules_evaluate","calculatedAt":crate::now(),"calculatedBy":caller.actor().to_string(),
            "asOf":snapshot.as_of().to_string(),"output":output,"breakdown":params::lines(&details)}),
        )
    }
}

//! 选品规则引擎（需求-01 第 6.1–6.6 节，选品约束 V1.1）。
//!
//! 所有阈值都从参数表 `screen_rule` 读取，[`default_screen_rules`] 给出默认值；
//! 手册原口径（6.7）不作默认值。每个规则函数返回 [`Calculation`]，
//! 明细里列出用到的参数版本。规则只给出结论，留/砍等决定仍由人做。

#[cfg(test)]
mod cases;
mod competition;
mod finance;
mod market;
mod risk;
mod score;
mod sensitivity;
mod sku;
mod summary;

pub use competition::{
    amazon_retail, concentration, cpc, AmazonRetailInput, AmazonRetailResult, ConcentrationBand,
    ConcentrationInput, ConcentrationResult, CpcInput, CpcResult, Share, ShareResult,
};
pub use finance::{
    micro_finance, micro_investment, FinanceInput, FinanceResult, MarginInput, MarginResult,
};
pub use market::{market_tier, MarketInput, MarketResult, MarketTier, Scenarios};
pub use risk::{risk_screen, RiskDecision, RiskFlag, RiskItemResult, RiskLevel, RiskResult};
pub use score::{
    conclude, score, Conclusion, DimensionResult, DimensionScore, Gate, ScoreBand, ScoreResult,
};
pub use sensitivity::{sensitivity, SensitivityInput, SensitivityResult, UnitEconomics};
pub use sku::{sku_screen, LaunchSku, SkuResult};
pub use summary::{summarize, MetricSummary};

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde_json::json;

use crate::calc::BreakdownLine;
use crate::error::CoreError;
use crate::params::ParamValue;
use crate::params::{ParamKey, ParamRecord, ParamRef, ParamSnapshot, ParamSource, ParamStatus};

/// 选品规则所在的参数表。
pub const SCREEN_RULE_TABLE: &str = "screen_rule";

/// 规则结论。按严重程度排序，组合多条规则时取最严重的一条。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RuleStatus {
    /// 通过
    Pass,
    /// 需要人工判断
    Review,
    /// 等人处理（如 P2 未判定）后才能往下走
    Pending,
    /// 默认排除
    Exclude,
}

pub(crate) fn rule_key(key: &str) -> ParamKey {
    ParamKey::new(SCREEN_RULE_TABLE, key)
}

/// 取数值参数并记录引用。
pub(crate) fn rule_number(
    params: &ParamSnapshot,
    key: &str,
    refs: &mut Vec<ParamRef>,
) -> Result<Decimal, CoreError> {
    let (value, reference) = params.number(&rule_key(key))?;
    refs.push(reference);
    Ok(value)
}

pub(crate) fn line(item: &str, value: Decimal, unit: &str, params: Vec<ParamRef>) -> BreakdownLine {
    BreakdownLine {
        item: item.into(),
        value,
        unit: unit.into(),
        params,
    }
}

pub(crate) fn invalid(field: &str, reason: impl Into<String>) -> CoreError {
    CoreError::InvalidInput {
        field: field.into(),
        reason: reason.into(),
    }
}

fn invalid_rule(key: &str, reason: impl Into<String>) -> CoreError {
    CoreError::InvalidParamValue {
        key: rule_key(key),
        reason: reason.into(),
    }
}

/// 先逐项校验取值，再由各规则检查顺序，避免把越界错误归到相邻的参数。
fn rule_limit(
    params: &ParamSnapshot,
    key: &str,
    max: Option<Decimal>,
) -> Result<(Decimal, ParamRef), CoreError> {
    let (n, reference) = params.number(&rule_key(key))?;
    if n < Decimal::ZERO {
        return Err(invalid_rule(key, format!("不能为负数，实际为 {n}")));
    }
    if let Some(max) = max {
        if n > max {
            return Err(invalid_rule(key, format!("不能超过 {max}，实际为 {n}")));
        }
    }
    Ok((n, reference))
}

fn count_limit(params: &ParamSnapshot, key: &str) -> Result<(Decimal, ParamRef), CoreError> {
    let (n, reference) = rule_limit(params, key, None)?;
    if !n.fract().is_zero() {
        return Err(invalid_rule(key, "数量须为非负整数"));
    }
    Ok((n, reference))
}

pub(crate) fn non_negative(field: &str, value: Decimal) -> Result<(), CoreError> {
    if value < Decimal::ZERO {
        return Err(invalid(field, format!("不能为负数，实际为 {value}")));
    }
    Ok(())
}

/// 指标和参数都可能由外部录入，算术溢出时交给调用方纠正输入。
fn product(field: &str, value: Decimal, factor: Decimal) -> Result<Decimal, CoreError> {
    value
        .checked_mul(factor)
        .ok_or_else(|| invalid(field, "乘积超出可计算范围"))
}

/// 分子 ÷ 分母，分母必须为正。
pub(crate) fn ratio(
    field: &str,
    numerator: Decimal,
    denominator: Decimal,
) -> Result<Decimal, CoreError> {
    if denominator <= Decimal::ZERO {
        return Err(invalid(
            field,
            format!("分母必须为正，实际为 {denominator}"),
        ));
    }
    numerator
        .checked_div(denominator)
        .ok_or_else(|| invalid(field, "比值超出可计算范围"))
}

fn d(text: &str) -> Decimal {
    text.parse().expect("默认值是合法小数")
}

// 6.6 固定六个维度，满分与最低分可随参数版本调整。
const SCORE_DIMENSIONS: [(&str, u32, u32); 6] = [
    ("market_top5", 20, 12),
    ("demand_keywords", 15, 10),
    ("competition_entry", 15, 10),
    ("product_differentiation", 20, 12),
    ("economics_cash", 20, 12),
    ("execution_compliance", 10, 7),
];

/// 选品约束 V1.1 的默认参数（需求-01 第 6 节）。
///
/// 每条参数 id 为 `screen_rule.<键>`、版本 1、已生效、长期有效；负责人之后按生效期修改。
/// 比例用小数（0.60 = 60%），金额阈值的币种由键名标明。
pub fn default_screen_rules(effective_from: NaiveDate, source: ParamSource) -> Vec<ParamRecord> {
    let numbers = [
        // 6.1 市场分层与进入目标
        ("market_mid_large_min_units", "100000"),
        ("market_small_min_units", "30000"),
        ("top5_target_factor", "1.05"),
        ("scenario_conservative_factor", "0.7"),
        ("scenario_upside_factor", "1.3"),
        // 6.2 竞争硬指标
        ("concentration_preferred_below", "0.40"),
        ("concentration_acceptable_max", "0.50"),
        ("concentration_review_max", "0.60"),
        ("cpc_price_multiple", "10"),
        ("cpc_low_price_below_usd", "10"),
        ("cpc_low_price_max_usd", "1.20"),
        ("amazon_retail_review_min", "1"),
        ("amazon_retail_exclude_min", "2"),
        ("vc_head_review_min", "2"),
        // 6.3 微小市场财务门槛
        ("micro_investment_typical_min_cny", "12000"),
        ("micro_investment_standard_cny", "15000"),
        ("micro_investment_review_above_cny", "18000"),
        ("micro_gross_margin_min", "0.50"),
        ("micro_net_margin_min", "0.30"),
        ("micro_payback_days_max", "60"),
        // 6.3 敏感性测试，同时作用
        ("sensitivity_price_change", "-0.05"),
        ("sensitivity_ad_change", "0.20"),
        ("sensitivity_return_rate_pp", "0.02"),
        ("sensitivity_first_leg_change", "0.20"),
        ("sensitivity_purchase_change", "0.10"),
        ("sensitivity_fx_change", "-0.03"),
        ("sensitivity_volume_change", "-0.30"),
        // 6.5 首发确认线与公司可售子 SKU 总量上限
        ("launch_sku_review_above", "3"),
        ("company_sellable_sku_max", "4"),
        // 6.6 综合评分档位
        ("score_strong_min", "85"),
        ("score_conditional_min", "75"),
        ("score_evidence_min", "60"),
    ];
    let jsons = [
        (
            "risk_levels",
            json!({
                "P0": ["baby", "toys_games", "apparel_shoes_bags_jewelry", "beauty_personal_care", "grocery"],
                "P1": ["electronics", "computers_accessories", "cell_phones_accessories", "multi_certification_3c"],
                "P2": [
                    "medical_device", "ppe", "liquid_paste_powder", "magnet_battery_laser",
                    "restricted_chemicals", "fragile_perishable", "oversize_installation",
                    "high_certification_or_ip_risk"
                ],
                "P3": [
                    "head_concentration", "multi_store_dominance", "high_cpc", "review_barrier",
                    "high_return", "strong_seasonality", "hard_new_entry"
                ]
            }),
        ),
        (
            "score_dimensions",
            serde_json::Value::from(
                SCORE_DIMENSIONS
                    .map(|(code, max, min)| json!({ "code": code, "max": max, "min": min })),
            ),
        ),
    ];
    let values = numbers
        .into_iter()
        .map(|(key, value)| (key, ParamValue::Number(d(value))))
        .chain(
            jsons
                .into_iter()
                .map(|(key, value)| (key, ParamValue::Json(value))),
        );
    values
        .map(|(key, value)| ParamRecord {
            id: format!("{SCREEN_RULE_TABLE}.{key}"),
            version: 1,
            key: rule_key(key),
            value,
            effective_from,
            effective_to: None,
            status: ParamStatus::Active,
            source: source.clone(),
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::money::exchange_rate_key;
    use crate::params::tests::date;

    pub(crate) fn d(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    pub(crate) fn source() -> ParamSource {
        ParamSource {
            document: Some("需求-01 第 6 节".into()),
            entered_by: "负责人".into(),
            confirmed_by: Some("负责人".into()),
            confirmed_at: None,
        }
    }

    /// 默认规则加一条 7.2 的汇率。
    fn records() -> Vec<ParamRecord> {
        let mut records = default_screen_rules(date("2026-01-01"), source());
        records.push(ParamRecord {
            id: "fx".into(),
            version: 1,
            key: exchange_rate_key(),
            value: ParamValue::Number(d("7.2")),
            effective_from: date("2026-01-01"),
            effective_to: None,
            status: ParamStatus::Active,
            source: source(),
        });
        records
    }

    pub(crate) fn snapshot() -> ParamSnapshot {
        ParamSnapshot::resolve(&records(), date("2026-06-01"))
    }

    /// 把某个默认参数换成新值（模拟负责人按生效期改参数）。
    pub(crate) fn snapshot_with(key: &str, value: ParamValue) -> ParamSnapshot {
        let mut records = records();
        for record in records.iter_mut().filter(|r| r.key == rule_key(key)) {
            record.effective_to = Some(date("2026-06-01"));
        }
        records.push(ParamRecord {
            id: format!("{key}.new"),
            version: 1,
            key: rule_key(key),
            value,
            effective_from: date("2026-06-01"),
            effective_to: None,
            status: ParamStatus::Active,
            source: source(),
        });
        ParamSnapshot::resolve(&records, date("2026-06-01"))
    }

    #[test]
    fn defaults_are_valid_and_unique() {
        let records = default_screen_rules(date("2026-01-01"), source());
        let mut saved: Vec<ParamRecord> = Vec::new();
        for record in &records {
            crate::params::validate_save(&saved, record).unwrap();
            saved.push(record.clone());
        }
        assert!(records.iter().all(|r| r.key.table == SCREEN_RULE_TABLE));
    }

    #[test]
    fn status_order_takes_most_severe() {
        use RuleStatus::*;
        assert_eq!(
            [Pass, Review, Pending, Exclude].into_iter().max(),
            Some(Exclude)
        );
        assert_eq!(Pass.max(Review), Review);
        assert_eq!(Review.max(Pending), Pending);
    }
}

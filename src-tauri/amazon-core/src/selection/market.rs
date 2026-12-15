//! 6.1 市场分层与进入目标。

use rust_decimal::Decimal;

use super::{invalid, invalid_rule, line, non_negative, product, rule_limit, RuleStatus};
use crate::calc::{Breakdown, Calculation};
use crate::error::CoreError;
use crate::params::ParamSnapshot;

/// 最小精准类目 Top100 的 30 天销量（件），同一数据源和口径。
#[derive(Debug, Clone, PartialEq)]
pub struct MarketInput {
    pub top100_monthly_units: Decimal,
    pub rank5_monthly_units: Decimal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarketTier {
    /// 中大市场：不研究
    MidLarge,
    /// 小市场：优先研究
    Small,
    /// 微小市场：必须通过 6.3 的财务门槛
    Micro,
}

/// 三档销售情景（月销量）。
#[derive(Debug, Clone, PartialEq)]
pub struct Scenarios {
    pub conservative: Decimal,
    pub target: Decimal,
    pub upside: Decimal,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MarketResult {
    pub tier: MarketTier,
    pub status: RuleStatus,
    /// 进入 Top5 的目标月销量 = 第 5 名月销量 × 1.05
    pub target_monthly_units: Decimal,
    pub scenarios: Scenarios,
}

pub fn market_tier(
    input: &MarketInput,
    params: &ParamSnapshot,
) -> Result<Calculation<MarketResult>, CoreError> {
    non_negative("top100_monthly_units", input.top100_monthly_units)?;
    non_negative("rank5_monthly_units", input.rank5_monthly_units)?;
    // 前五名的销量都不低于第五名，合计不可能超过同口径的 Top100。
    if input.rank5_monthly_units > input.top100_monthly_units / Decimal::from(5) {
        return Err(invalid(
            "rank5_monthly_units",
            "第五名月销量的五倍不能超过 Top100 月销量",
        ));
    }
    let mut lines = Vec::new();

    let (mid_large_min, mid_ref) = rule_limit(params, "market_mid_large_min_units", None)?;
    let (small_min, small_ref) = rule_limit(params, "market_small_min_units", None)?;
    if small_min >= mid_large_min {
        return Err(invalid_rule(
            "market_small_min_units",
            format!("小市场起点 {small_min} 须低于中大市场起点 {mid_large_min}"),
        ));
    }
    let units = input.top100_monthly_units;
    let (tier, status) = if units >= mid_large_min {
        (MarketTier::MidLarge, RuleStatus::Exclude)
    } else if units >= small_min {
        (MarketTier::Small, RuleStatus::Pass)
    } else {
        (MarketTier::Micro, RuleStatus::Pass)
    };
    lines.push(line("Top100 月销量", units, "件", vec![mid_ref, small_ref]));

    let (target_factor, target_ref) = rule_limit(params, "top5_target_factor", None)?;
    let (conservative_factor, conservative_ref) =
        rule_limit(params, "scenario_conservative_factor", None)?;
    let (upside_factor, upside_ref) = rule_limit(params, "scenario_upside_factor", None)?;
    if conservative_factor > target_factor || target_factor > upside_factor {
        return Err(invalid_rule(
            "top5_target_factor",
            format!("情景系数须满足保守 {conservative_factor} ≤ 目标 {target_factor} ≤ 上行 {upside_factor}"),
        ));
    }
    let units_at = |factor| product("rank5_monthly_units", input.rank5_monthly_units, factor);
    let target = units_at(target_factor)?;
    let conservative = units_at(conservative_factor)?;
    let upside = units_at(upside_factor)?;
    lines.push(line(
        "目标月销量（第 5 名 × 系数）",
        target,
        "件",
        vec![target_ref.clone()],
    ));
    lines.push(line(
        "保守情景月销量",
        conservative,
        "件",
        vec![conservative_ref],
    ));
    lines.push(line("目标情景月销量", target, "件", vec![target_ref]));
    lines.push(line("上行情景月销量", upside, "件", vec![upside_ref]));

    Ok(Calculation {
        result: MarketResult {
            tier,
            status,
            target_monthly_units: target,
            scenarios: Scenarios {
                conservative,
                target,
                upside,
            },
        },
        breakdown: Breakdown {
            as_of: params.as_of(),
            lines,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::tests::{d, snapshot, snapshot_with};
    use crate::ParamValue;

    fn tier(units: &str) -> (MarketTier, RuleStatus) {
        let input = MarketInput {
            top100_monthly_units: d(units),
            rank5_monthly_units: Decimal::ZERO,
        };
        let result = market_tier(&input, &snapshot()).unwrap().result;
        (result.tier, result.status)
    }

    #[test]
    fn tier_boundaries() {
        assert_eq!(tier("100000"), (MarketTier::MidLarge, RuleStatus::Exclude));
        assert_eq!(tier("99999"), (MarketTier::Small, RuleStatus::Pass));
        assert_eq!(tier("30000"), (MarketTier::Small, RuleStatus::Pass));
        assert_eq!(tier("29999"), (MarketTier::Micro, RuleStatus::Pass));
        assert_eq!(tier("0"), (MarketTier::Micro, RuleStatus::Pass));
    }

    #[test]
    fn target_and_scenarios_from_rank5() {
        let input = MarketInput {
            top100_monthly_units: d("50000"),
            rank5_monthly_units: d("2000"),
        };
        let calc = market_tier(&input, &snapshot()).unwrap();
        assert_eq!(calc.result.target_monthly_units, d("2100"));
        assert_eq!(
            calc.result.scenarios,
            Scenarios {
                conservative: d("1400"),
                target: d("2100"),
                upside: d("2600"),
            }
        );
        let target_line = &calc.breakdown.lines[1];
        assert_eq!(target_line.params[0].key.key, "top5_target_factor");
    }

    #[test]
    fn rejects_negative_units() {
        let input = MarketInput {
            top100_monthly_units: d("-1"),
            rank5_monthly_units: d("0"),
        };
        assert!(matches!(
            market_tier(&input, &snapshot()),
            Err(CoreError::InvalidInput { .. })
        ));
    }

    #[test]
    fn top_five_cannot_outsell_the_whole_market() {
        let mut input = MarketInput {
            top100_monthly_units: d("5000"),
            rank5_monthly_units: d("1000"),
        };
        assert!(market_tier(&input, &snapshot()).is_ok());
        input.top100_monthly_units = d("4999");
        assert!(matches!(
            market_tier(&input, &snapshot()),
            Err(CoreError::InvalidInput { .. })
        ));
    }

    #[test]
    fn rejects_reversed_tiers_and_scenarios() {
        let input = MarketInput {
            top100_monthly_units: d("50000"),
            rank5_monthly_units: d("1000"),
        };
        for (key, value) in [
            ("market_small_min_units", "100000"),
            ("top5_target_factor", "1.4"),
            ("scenario_upside_factor", "1.0"),
        ] {
            let params = snapshot_with(key, ParamValue::Number(d(value)));
            assert!(
                matches!(
                    market_tier(&input, &params),
                    Err(CoreError::InvalidParamValue { .. })
                ),
                "{key}"
            );
        }
    }

    #[test]
    fn negative_limits_name_the_parameter_that_needs_correction() {
        let input = MarketInput {
            top100_monthly_units: d("20000"),
            rank5_monthly_units: d("500"),
        };
        for key in [
            "market_mid_large_min_units",
            "scenario_conservative_factor",
            "scenario_upside_factor",
        ] {
            let params = snapshot_with(key, ParamValue::Number(d("-0.1")));
            assert!(
                matches!(market_tier(&input, &params),
                Err(CoreError::InvalidParamValue { key: k, .. }) if k.key == key),
                "{key}"
            );
        }
    }

    #[test]
    fn oversized_sales_scenario_returns_an_error() {
        let params = snapshot_with("scenario_upside_factor", ParamValue::Number(Decimal::MAX));
        let input = MarketInput {
            top100_monthly_units: d("50000"),
            rank5_monthly_units: d("1000"),
        };
        assert!(market_tier(&input, &params).is_err());
    }
}

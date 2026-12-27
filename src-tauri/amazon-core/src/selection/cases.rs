//! #60 合成回归样例。成本项是假设输入，不能作为 #57 人工对账或 #59 费率验收。

use super::tests::{d, snapshot};
use super::*;
use crate::{Currency, Money};

fn usd(value: &str) -> Money {
    Money::new(d(value), Currency::Usd)
}

fn cny(value: &str) -> Money {
    Money::new(d(value), Currency::Cny)
}

struct Sample {
    top100: u32,
    rank5: u32,
    top3: [u32; 3],
    bid: Money,
    retail: u32,
    risk: RiskFlag,
    sku_count: u32,
    investment: Money,
    costs: SensitivityInput,
    net_sales: Money,
    landed: Money,
    break_even: Money,
}

struct Expected {
    scenarios: [u32; 3],
    base_profit: Money,
    stressed_profit: Money,
    stressed_monthly_profit: Money,
    workflow_margins: [Decimal; 2],
    break_even_margins: [Decimal; 2],
    finance_status: RuleStatus,
}

fn review(sample: Sample, expected: Expected) -> Conclusion {
    let params = snapshot();
    let market = market_tier(
        &MarketInput {
            top100_monthly_units: sample.top100.into(),
            rank5_monthly_units: sample.rank5.into(),
        },
        &params,
    )
    .unwrap()
    .result;
    assert_eq!(market.tier, MarketTier::Micro);
    let s = market.scenarios;
    assert_eq!(
        [s.conservative, s.target, s.upside],
        expected.scenarios.map(Decimal::from)
    );
    let [listing, brand, seller] = sample.top3.map(|units| Share {
        top3_units: units.into(),
        top100_units: sample.top100.into(),
    });
    let shares = concentration(
        &ConcentrationInput {
            listing,
            brand,
            seller,
        },
        &params,
    )
    .unwrap();
    let bid = cpc(
        &CpcInput {
            price: sample.costs.price,
            suggested_cpc: sample.bid,
        },
        &params,
    )
    .unwrap();
    // 非低价品也用到了低价分界线，规则更新后须能找到这次计算。
    assert!(bid
        .breakdown
        .lines
        .iter()
        .flat_map(|l| &l.params)
        .any(|r| r.key.key == "cpc_low_price_below_usd"));
    let retail = amazon_retail(
        &AmazonRetailInput {
            retail_in_top5: sample.retail,
            amazon_basics_in_head: false,
            vc_in_head: 1,
        },
        &params,
    )
    .unwrap();
    let risks = risk_screen(&[sample.risk], &params).unwrap();
    let launch: Vec<_> = (1..=sample.sku_count)
        .map(|n| LaunchSku {
            parent: "sample".into(),
            code: format!("sku-{n}"),
            evidence_id: Some(format!("demand-{n}")),
        })
        .collect();
    let skus = sku_screen(&launch, 0, &params).unwrap();
    let investment = micro_investment(market.tier, sample.investment, &params).unwrap();

    let costs = SensitivityInput {
        monthly_units: market.target_monthly_units,
        ..sample.costs
    };
    let economics = sensitivity(&costs, &params).unwrap().result;
    let net_profit = economics.base.unit_profit;
    assert_eq!(net_profit, expected.base_profit);
    // 仅比较时舍入。月利润不能用已舍入的单件利润相乘。
    assert_eq!(
        economics.stressed.unit_profit.amount.round_dp(8),
        expected.stressed_profit.amount
    );
    assert_eq!(
        economics.stressed.monthly_profit.amount.round_dp(8),
        expected.stressed_monthly_profit.amount
    );
    let finance = micro_finance(
        &FinanceInput {
            tier: market.tier,
            workflow: MarginInput {
                revenue: sample.net_sales,
                gross_cost: sample.landed,
                net_profit,
            },
            break_even: MarginInput {
                revenue: costs.price,
                gross_cost: sample.break_even,
                net_profit,
            },
            payback_days: d("60"),
        },
        &params,
    )
    .unwrap()
    .result;
    let margins = |r: MarginResult| [r.gross_margin, r.net_margin];
    assert_eq!(
        margins(finance.workflow.unwrap()),
        expected.workflow_margins
    );
    assert_eq!(
        margins(finance.break_even.unwrap()),
        expected.break_even_margins
    );
    assert_eq!(finance.status, expected.finance_status);

    let scores = [
        ("market_top5", 20),
        ("demand_keywords", 15),
        ("competition_entry", 15),
        ("product_differentiation", 15),
        ("economics_cash", 12),
        ("execution_compliance", 8),
    ]
    .map(|(code, points)| DimensionScore {
        code: code.into(),
        score: Decimal::from(points),
    });
    let rating = score(&scores, &params).unwrap().result;
    assert!(rating.g8_pass);
    assert_eq!(rating.total, d("85"));
    conclude(
        &[
            (Gate::G1, market.status),
            (Gate::G2, RuleStatus::Pass),
            (Gate::G3, bid.result.status),
            (Gate::G4, shares.result.status),
            (Gate::G4, retail.result.status),
            (Gate::G5, skus.result.status),
            (Gate::G6, risks.result.status),
            (Gate::G7, finance.status),
            (Gate::G7, investment.result),
            (Gate::G9, RuleStatus::Pending), // 评审时尚未测品
        ],
        &rating,
    )
}

#[test]
fn qualifying_product_reaches_testing_with_both_margin_definitions() {
    let sample = Sample {
        top100: 20000,
        rank5: 800,
        top3: [6000, 8000, 10000],
        bid: usd("1.99"),
        retail: 0,
        risk: RiskFlag {
            code: "strong_seasonality".into(),
            decision: RiskDecision::Undecided,
        },
        sku_count: 3,
        investment: cny("18000"),
        costs: SensitivityInput {
            price: usd("20"),
            monthly_units: Decimal::ZERO,
            referral_rate: d("0.15"),
            fba_fee: usd("3"),
            ad_cost_per_unit: usd("2"),
            return_rate: d("0.05"),
            loss_per_return: usd("10"),
            other_cost_per_unit: usd("0.50"),
            purchase_cost: cny("21.60"),
            first_leg_cost: cny("7.20"),
        },
        net_sales: usd("16"),
        landed: usd("4"),
        break_even: usd("10"),
    };
    let result = review(
        sample,
        Expected {
            scenarios: [560, 840, 1040],
            base_profit: usd("7"),
            stressed_profit: usd("4.91082474"),
            stressed_monthly_profit: usd("2887.56494845"),
            workflow_margins: [d("0.75"), d("0.4375")],
            break_even_margins: [d("0.50"), d("0.35")],
            finance_status: RuleStatus::Pass,
        },
    );
    assert_eq!(result.band, ScoreBand::Strong);
    assert!(result.failed_gates.is_empty());
    assert_eq!(result.open_gates, [Gate::G9]);
}

#[test]
fn high_score_cannot_override_cpc_or_seller_concentration() {
    let sample = Sample {
        top100: 25000,
        rank5: 600,
        top3: [7500, 12500, 15001],
        bid: usd("0.96"),
        retail: 1,
        risk: RiskFlag {
            code: "ppe".into(),
            decision: RiskDecision::NeedMoreInfo,
        },
        sku_count: 4,
        investment: cny("18000.01"),
        costs: SensitivityInput {
            price: usd("9.60"),
            monthly_units: Decimal::ZERO,
            referral_rate: d("0.15"),
            fba_fee: usd("1.60"),
            ad_cost_per_unit: usd("1"),
            return_rate: d("0.05"),
            loss_per_return: usd("4"),
            other_cost_per_unit: usd("0.36"),
            purchase_cost: cny("10.80"),
            first_leg_cost: cny("3.60"),
        },
        net_sales: usd("8"),
        landed: usd("2"),
        break_even: usd("5.04"),
    };
    let result = review(
        sample,
        Expected {
            scenarios: [420, 630, 780],
            base_profit: usd("3"),
            stressed_profit: usd("1.99241237"),
            stressed_monthly_profit: usd("878.65385567"),
            workflow_margins: [d("0.75"), d("0.375")],
            break_even_margins: [d("0.475"), d("0.3125")],
            finance_status: RuleStatus::Review,
        },
    );
    assert_eq!(result.band, ScoreBand::Eliminated);
    assert_eq!(result.failed_gates, [Gate::G3, Gate::G4]);
    assert_eq!(result.open_gates, [Gate::G5, Gate::G6, Gate::G7, Gate::G9]);
}

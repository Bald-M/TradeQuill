//! 6.3 敏感性测试：售价、广告、退货、头程、采购、汇率、销量同时按参数变动后的单位经济。
//!
//! 各项单件成本由成本引擎（02）算好后传入，这里只做冲击和汇总；
//! 人民币成本按快照里生效的汇率换成美元。

use rust_decimal::Decimal;

use super::{invalid, invalid_rule, line, non_negative, product, ratio, rule_number};
use crate::calc::{Breakdown, Calculation};
use crate::error::CoreError;
use crate::money::{exchange_rate_key, Currency, Money};
use crate::params::ParamSnapshot;

/// 单件经济的组成。美元项用 USD，采购和头程用 CNY。
#[derive(Debug, Clone, PartialEq)]
pub struct SensitivityInput {
    pub price: Money,
    pub monthly_units: Decimal,
    /// 佣金比例，按售价计
    pub referral_rate: Decimal,
    pub fba_fee: Money,
    pub ad_cost_per_unit: Money,
    /// 退货率（0.05 = 5%）
    pub return_rate: Decimal,
    /// 每发生一次退货的损失
    pub loss_per_return: Money,
    /// 其他单件费用（仓储分摊等）
    pub other_cost_per_unit: Money,
    pub purchase_cost: Money,
    pub first_leg_cost: Money,
}

/// 一种情景下的单件利润与月利润（美元）。
#[derive(Debug, Clone, PartialEq)]
pub struct UnitEconomics {
    pub price: Money,
    pub exchange_rate: Decimal,
    pub unit_cost: Money,
    pub unit_profit: Money,
    pub net_margin: Decimal,
    pub monthly_units: Decimal,
    pub monthly_profit: Money,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SensitivityResult {
    pub base: UnitEconomics,
    /// 七项冲击同时作用后的结果
    pub stressed: UnitEconomics,
}

/// 除退货率按百分点相加，其他冲击均已换算成乘数。
struct Factors {
    price: Decimal,
    ad: Decimal,
    return_pp: Decimal,
    first_leg: Decimal,
    purchase: Decimal,
    fx: Decimal,
    volume: Decimal,
}

impl Factors {
    const BASE: Self = Self {
        price: Decimal::ONE,
        ad: Decimal::ONE,
        return_pp: Decimal::ZERO,
        first_leg: Decimal::ONE,
        purchase: Decimal::ONE,
        fx: Decimal::ONE,
        volume: Decimal::ONE,
    };
}

fn amount(field: &str, money: Money, currency: Currency) -> Result<Decimal, CoreError> {
    if money.currency != currency {
        return Err(invalid(
            field,
            format!("需要 {currency}，实际为 {}", money.currency),
        ));
    }
    non_negative(field, money.amount)?;
    Ok(money.amount)
}

fn economics(
    input: &SensitivityInput,
    rate: Decimal,
    factors: &Factors,
) -> Result<UnitEconomics, CoreError> {
    let adjusted = |field: &str, money, currency, factor| {
        product(field, amount(field, money, currency)?, factor)
    };
    let price = adjusted("price", input.price, Currency::Usd, factors.price)?;
    let fba = amount("fba_fee", input.fba_fee, Currency::Usd)?;
    let ad = adjusted(
        "ad_cost_per_unit",
        input.ad_cost_per_unit,
        Currency::Usd,
        factors.ad,
    )?;
    let loss = amount("loss_per_return", input.loss_per_return, Currency::Usd)?;
    let other = amount(
        "other_cost_per_unit",
        input.other_cost_per_unit,
        Currency::Usd,
    )?;
    let purchase = adjusted(
        "purchase_cost",
        input.purchase_cost,
        Currency::Cny,
        factors.purchase,
    )?;
    let first_leg = adjusted(
        "first_leg_cost",
        input.first_leg_cost,
        Currency::Cny,
        factors.first_leg,
    )?;
    let return_rate = input
        .return_rate
        .checked_add(factors.return_pp)
        .filter(|rate| (Decimal::ZERO..=Decimal::ONE).contains(rate))
        .ok_or_else(|| invalid("return_rate", "冲击后退货率须在 0 到 1 之间"))?;
    let rate = product("exchange_rate", rate, factors.fx)?;
    let freight_and_purchase = purchase
        .checked_add(first_leg)
        .ok_or_else(|| invalid("purchase_cost", "采购与头程之和超出可计算范围"))?;
    let converted = ratio("exchange_rate", freight_and_purchase, rate)?;
    let referral = price * input.referral_rate;
    let unit_cost = [referral, fba, ad, return_rate * loss, other, converted]
        .into_iter()
        .try_fold(Decimal::ZERO, Decimal::checked_add)
        .ok_or_else(|| invalid("unit_cost", "单件成本超出可计算范围"))?;
    let unit_profit = price - unit_cost;
    let monthly_units = product("monthly_units", input.monthly_units, factors.volume)?;
    let monthly_profit = product("monthly_profit", unit_profit, monthly_units)?;
    Ok(UnitEconomics {
        price: Money::new(price, Currency::Usd),
        exchange_rate: rate,
        unit_cost: Money::new(unit_cost, Currency::Usd),
        unit_profit: Money::new(unit_profit, Currency::Usd),
        net_margin: ratio("price", unit_profit, price)?,
        monthly_units,
        monthly_profit: Money::new(monthly_profit, Currency::Usd),
    })
}

pub fn sensitivity(
    input: &SensitivityInput,
    params: &ParamSnapshot,
) -> Result<Calculation<SensitivityResult>, CoreError> {
    non_negative("monthly_units", input.monthly_units)?;
    for (field, value) in [
        ("referral_rate", input.referral_rate),
        ("return_rate", input.return_rate),
    ] {
        non_negative(field, value)?;
        if value > Decimal::ONE {
            return Err(invalid(field, format!("比例不能超过 1，实际为 {value}")));
        }
    }
    let (rate, rate_ref) = params.number(&exchange_rate_key())?;
    if rate <= Decimal::ZERO {
        return Err(CoreError::InvalidParamValue {
            key: exchange_rate_key(),
            reason: format!("汇率必须为正，实际为 {rate}"),
        });
    }

    let factor = |key: &str, allow_zero: bool, refs: &mut Vec<_>| {
        let change = rule_number(params, key, refs)?;
        Decimal::ONE
            .checked_add(change)
            .filter(|v| *v > Decimal::ZERO || (allow_zero && v.is_zero()))
            .ok_or_else(|| {
                invalid_rule(
                    key,
                    if allow_zero {
                        "变动后乘数须非负"
                    } else {
                        "变动后乘数须为正"
                    },
                )
            })
    };
    let mut price_refs = Vec::new();
    let mut fx_refs = vec![rate_ref.clone()];
    let mut unit_refs = Vec::new();
    let mut volume_refs = Vec::new();
    let factors = Factors {
        price: factor("sensitivity_price_change", false, &mut price_refs)?,
        ad: factor("sensitivity_ad_change", true, &mut unit_refs)?,
        return_pp: rule_number(params, "sensitivity_return_rate_pp", &mut unit_refs)?,
        first_leg: factor("sensitivity_first_leg_change", true, &mut unit_refs)?,
        purchase: factor("sensitivity_purchase_change", true, &mut unit_refs)?,
        fx: factor("sensitivity_fx_change", false, &mut fx_refs)?,
        volume: factor("sensitivity_volume_change", true, &mut volume_refs)?,
    };
    let base = economics(input, rate, &Factors::BASE)?;
    let stressed = economics(input, rate, &factors)?;

    // 销量冲击只参与月销量、月利润，不能作为单件成本或利润的来源。
    unit_refs.extend(price_refs.iter().chain(&fx_refs).cloned());
    let mut monthly_refs = unit_refs.clone();
    monthly_refs.extend_from_slice(&volume_refs);
    let base_refs = vec![rate_ref];
    let lines = vec![
        line("基准售价", base.price.amount, "USD", vec![]),
        line("基准汇率", base.exchange_rate, "CNY/USD", base_refs.clone()),
        line(
            "基准单件成本",
            base.unit_cost.amount,
            "USD",
            base_refs.clone(),
        ),
        line(
            "基准单件利润",
            base.unit_profit.amount,
            "USD",
            base_refs.clone(),
        ),
        line("基准净利率", base.net_margin, "比例", base_refs.clone()),
        line("基准月销量", base.monthly_units, "件", vec![]),
        line("基准月利润", base.monthly_profit.amount, "USD", base_refs),
        line("压力售价", stressed.price.amount, "USD", price_refs),
        line("压力汇率", stressed.exchange_rate, "CNY/USD", fx_refs),
        line(
            "压力单件成本（佣金、配送、广告、退货、其他、采购与头程）",
            stressed.unit_cost.amount,
            "USD",
            unit_refs.clone(),
        ),
        line(
            "压力单件利润",
            stressed.unit_profit.amount,
            "USD",
            unit_refs.clone(),
        ),
        line("压力净利率", stressed.net_margin, "比例", unit_refs),
        line("压力月销量", stressed.monthly_units, "件", volume_refs),
        line(
            "压力月利润",
            stressed.monthly_profit.amount,
            "USD",
            monthly_refs,
        ),
    ];
    Ok(Calculation {
        result: SensitivityResult { base, stressed },
        breakdown: Breakdown {
            as_of: params.as_of(),
            lines,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::ParamValue;
    use crate::selection::tests::{d, snapshot, snapshot_with};

    fn usd(v: &str) -> Money {
        Money::new(d(v), Currency::Usd)
    }

    fn cny(v: &str) -> Money {
        Money::new(d(v), Currency::Cny)
    }

    fn input() -> SensitivityInput {
        SensitivityInput {
            price: usd("20"),
            monthly_units: d("1000"),
            referral_rate: d("0.15"),
            fba_fee: usd("4"),
            ad_cost_per_unit: usd("2"),
            return_rate: d("0.05"),
            loss_per_return: usd("10"),
            other_cost_per_unit: usd("0.5"),
            purchase_cost: cny("21.6"),
            first_leg_cost: cny("7.2"),
        }
    }

    #[test]
    fn base_and_all_shocks_applied_together() {
        let r = sensitivity(&input(), &snapshot()).unwrap().result;
        // 基准：3 + 4 + 2 + 0.5 + 0.5 + (21.6 + 7.2) / 7.2 = 14
        assert_eq!(r.base.unit_cost, usd("14"));
        assert_eq!(r.base.unit_profit, usd("6"));
        assert_eq!(r.base.net_margin, d("0.3"));
        assert_eq!(r.base.monthly_profit, usd("6000"));
        // 压力：售价 19，佣金 2.85，广告 2.4，退货 0.07 × 10，头程 8.64，采购 23.76，汇率 6.984。
        let s = &r.stressed;
        assert_eq!(s.price, usd("19.00"));
        assert_eq!(s.exchange_rate, d("6.984"));
        let expected_cost = d("2.85")
            + d("4")
            + d("2.4")
            + d("0.7")
            + d("0.5")
            + (d("23.76") + d("8.64")) / d("6.984");
        assert_eq!(s.unit_cost, usd(&expected_cost.to_string()));
        assert_eq!(s.monthly_units, d("700"));
        assert_eq!(
            s.monthly_profit.amount,
            (d("19") - expected_cost) * d("700")
        );
        assert!(s.unit_profit.amount < r.base.unit_profit.amount);
    }

    #[test]
    fn shocks_are_params() {
        let params = snapshot_with("sensitivity_volume_change", ParamValue::Number(d("-0.5")));
        let r = sensitivity(&input(), &params).unwrap();
        assert_eq!(r.result.stressed.monthly_units, d("500"));
        let units = r
            .breakdown
            .lines
            .iter()
            .find(|l| l.item == "压力月销量")
            .unwrap();
        assert_eq!(units.params[0].id, "sensitivity_volume_change.new");
    }

    #[test]
    fn rejects_wrong_currency_and_bad_ratios() {
        let mut wrong = input();
        wrong.purchase_cost = usd("3");
        assert!(sensitivity(&wrong, &snapshot()).is_err());
        let mut bad = input();
        bad.return_rate = d("1.01");
        assert!(sensitivity(&bad, &snapshot()).is_err());
        let mut zero_price = input();
        zero_price.price = usd("0");
        assert!(sensitivity(&zero_price, &snapshot()).is_err());
    }

    #[test]
    fn return_rate_must_stay_in_range_after_the_shock() {
        let mut case = input();
        case.return_rate = d("0.98");
        assert!(sensitivity(&case, &snapshot()).is_ok());
        case.return_rate = d("0.9801");
        assert!(matches!(sensitivity(&case, &snapshot()),
            Err(CoreError::InvalidInput { field, .. }) if field == "return_rate"));

        let params = snapshot_with("sensitivity_return_rate_pp", ParamValue::Number(d("-0.05")));
        case.return_rate = d("0.05");
        assert!(sensitivity(&case, &params).is_ok());
        case.return_rate = d("0.0499");
        assert!(sensitivity(&case, &params).is_err());
    }

    #[test]
    fn invalid_shocks_cannot_create_negative_units_or_costs() {
        for key in [
            "sensitivity_volume_change",
            "sensitivity_ad_change",
            "sensitivity_first_leg_change",
            "sensitivity_purchase_change",
        ] {
            let params = snapshot_with(key, ParamValue::Number(d("-1.001")));
            assert!(
                matches!(sensitivity(&input(), &params),
                Err(CoreError::InvalidParamValue { key: k, .. }) if k.key == key),
                "{key}"
            );
            let zero = snapshot_with(key, ParamValue::Number(d("-1")));
            assert!(sensitivity(&input(), &zero).is_ok(), "{key}");
        }
        for key in ["sensitivity_price_change", "sensitivity_fx_change"] {
            let zero = snapshot_with(key, ParamValue::Number(d("-1")));
            assert!(
                matches!(sensitivity(&input(), &zero),
                Err(CoreError::InvalidParamValue { key: k, .. }) if k.key == key),
                "{key}"
            );
        }
    }

    #[test]
    fn volume_only_affects_monthly_results_in_the_breakdown() {
        let calc = sensitivity(&input(), &snapshot()).unwrap();
        let find = |name: &str| {
            calc.breakdown
                .lines
                .iter()
                .find(|l| l.item == name)
                .unwrap()
        };
        let uses_volume = |name| {
            find(name)
                .params
                .iter()
                .any(|p| p.key.key == "sensitivity_volume_change")
        };
        assert!(uses_volume("压力月利润"));
        assert!(!uses_volume("压力单件利润"));
        assert!(!uses_volume("压力净利率"));
        assert_eq!(find("基准净利率").value, d("0.30"));
        assert_eq!(find("压力净利率").value, calc.result.stressed.net_margin);
        assert_eq!(find("压力净利率").params, find("压力单件利润").params);
        assert_eq!(find("基准单件成本").value, d("14"));
        assert_eq!(find("基准汇率").params[0].key, exchange_rate_key());
    }

    #[test]
    fn out_of_range_amounts_are_errors_instead_of_panics() {
        let mut case = input();
        case.monthly_units = Decimal::MAX;
        assert!(sensitivity(&case, &snapshot()).is_err());
        let mut case = input();
        case.fba_fee.amount = Decimal::MAX;
        assert!(sensitivity(&case, &snapshot()).is_err());
        let params = snapshot_with(
            "sensitivity_purchase_change",
            ParamValue::Number(Decimal::MAX / Decimal::TWO),
        );
        assert!(sensitivity(&input(), &params).is_err());
        let mut case = input();
        case.price.amount = Decimal::new(1, 28);
        assert!(sensitivity(&case, &snapshot()).is_err());
    }
}

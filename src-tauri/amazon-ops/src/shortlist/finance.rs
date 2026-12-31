//! 微小市场按计划发货时段检查。未统一利润口径前，并列采用 #60 的两种收入和同一基准单件利润。
use super::{d, lines, status_text, usd, LineView, ParamRefView, RuleCell};
use crate::tools::cost::COST_METRICS;
use amazon_core::{
    cost::{Cost, CostInput},
    selection::{
        micro_finance, micro_investment, sensitivity, FinanceInput, MarginInput, MarketTier,
        RuleStatus, SensitivityInput,
    },
    CoreError, Currency, Money, ParamKey, ParamRef, ParamSnapshot,
};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Assumptions {
    net_sales_usd: String,
    ad_cost_usd: String,
    return_rate: String,
    loss_per_return_usd: String,
    payback_days: String,
    investment_cny: String,
}

fn invalid() -> CoreError {
    CoreError::InvalidInput {
        field: "selection.microPlan".into(),
        reason: "请核对微小市场的净销售额、广告、退货、回款周期和首批投入。".into(),
    }
}

fn amount(s: &str) -> Result<Decimal, CoreError> {
    Decimal::from_str_exact(s)
        .ok()
        .filter(|n| *n >= Decimal::ZERO && *n <= Decimal::from(1_000_000_000u32))
        .ok_or_else(invalid)
}

pub(crate) fn plan_key(asin: &str) -> ParamKey {
    ParamKey::new("selection.microPlan", format!("US/{asin}"))
}

/// 负责人确认的单件广告费（美元）。没有这份假设时为空，写坏了要报错，不能当作没有。
pub(crate) fn planned_ad_cost(
    params: &ParamSnapshot,
    asin: &str,
) -> Result<Option<(Decimal, ParamRef)>, CoreError> {
    let (raw, reference) = match params.json(&plan_key(asin)) {
        Ok(pair) => pair,
        Err(CoreError::MissingParam { .. }) => return Ok(None),
        Err(error) => return Err(error),
    };
    let plan = Assumptions::deserialize(raw).map_err(|_| invalid())?;
    Ok(Some((amount(&plan.ad_cost_usd)?, reference)))
}

/// 门槛检查与报告的三档情景共用同一份单件经济输入。
pub(crate) fn sensitivity_input(
    params: &ParamSnapshot,
    asin: &str,
    input: &CostInput,
    cost: &Cost,
    monthly_units: Decimal,
) -> Result<SensitivityInput, CoreError> {
    let (raw, _) = params.json(&plan_key(asin))?;
    let plan = Assumptions::deserialize(raw).map_err(|_| invalid())?;
    let referral = ParamKey::new("referral_rate", &input.product.category);
    let (referral_rate, _) = params.number(&referral)?;
    let freight = cost.freight.per_unit;
    let freight = if freight.currency == Currency::Cny {
        freight
    } else {
        let fx = params.number(&amazon_core::exchange_rate_key())?.0;
        Money::new(
            freight.amount.checked_mul(fx).ok_or_else(invalid)?,
            Currency::Cny,
        )
    };
    let other = [cost.duty, cost.storage, cost.placement, cost.capital_cost]
        .iter()
        .try_fold(Decimal::ZERO, |sum, v| sum.checked_add(v.amount))
        .ok_or_else(invalid)?;
    Ok(SensitivityInput {
        price: input.product.price,
        monthly_units,
        referral_rate,
        fba_fee: cost.fulfillment,
        ad_cost_per_unit: usd(amount(&plan.ad_cost_usd)?),
        return_rate: amount(&plan.return_rate)?,
        loss_per_return: usd(amount(&plan.loss_per_return_usd)?),
        other_cost_per_unit: usd(other),
        purchase_cost: Money::new(
            input
                .product
                .purchase
                .amount
                .checked_add(cost.handling.amount)
                .ok_or_else(invalid)?,
            Currency::Cny,
        ),
        first_leg_cost: freight,
    })
}

pub(super) fn evaluate(
    params: &ParamSnapshot,
    asin: &str,
    input: &CostInput,
    cost: &Cost,
    market: &RuleCell,
    cost_lines: &[LineView],
) -> RuleCell {
    let (raw, reference) = match params.json(&plan_key(asin)) {
        Ok(pair) => pair,
        Err(err) => {
            return RuleCell::bare("pending", vec![format!("待确认微小市场财务假设（{err}）")])
        }
    };
    let calculate = || -> Result<RuleCell, CoreError> {
        let plan = Assumptions::deserialize(raw).map_err(|_| invalid())?;
        let net_sales = amount(&plan.net_sales_usd)?;
        let payback = amount(&plan.payback_days)?;
        let investment = amount(&plan.investment_cny)?;
        let target = amount(market.details["targetUnits"].as_str().ok_or_else(invalid)?)?;
        let economics = sensitivity(
            &sensitivity_input(params, asin, input, cost, target)?,
            params,
        )?;
        let net_profit = economics.result.base.unit_profit;
        let margins = micro_finance(
            &FinanceInput {
                tier: MarketTier::Micro,
                workflow: MarginInput {
                    revenue: usd(net_sales),
                    gross_cost: cost.landed,
                    net_profit,
                },
                break_even: MarginInput {
                    revenue: input.product.price,
                    gross_cost: cost.break_even,
                    net_profit,
                },
                payback_days: payback,
            },
            params,
        )?;
        let capital = micro_investment(
            MarketTier::Micro,
            Money::new(investment, Currency::Cny),
            params,
        )?;
        let workflow = margins.result.workflow.ok_or_else(invalid)?;
        let breakeven = margins.result.break_even.ok_or_else(invalid)?;
        let mut reasons = margins.result.reasons;
        if capital.result == RuleStatus::Review {
            reasons.push("首批投入超过常规上限，需要单独确认".into());
        }
        let mut cell = RuleCell::bare(
            status_text(margins.result.status.max(capital.result)),
            reasons,
        );
        cell.details = json!({
            "channel":input.channels[0],"dailySales":d(input.daily_sales),
            "workflowGross":d(workflow.gross_margin),"workflowNet":d(workflow.net_margin),
            "breakEvenGross":d(breakeven.gross_margin),"breakEvenNet":d(breakeven.net_margin),
            "paybackDays":d(payback),"investmentCny":d(investment),
        });
        cell.inputs = COST_METRICS
            .iter()
            .map(|(name, _, _)| name.to_string())
            .chain(market.inputs.clone())
            .collect();
        for (item, value, unit) in [
            ("单件净销售额", net_sales, "USD"),
            ("单件广告费", amount(&plan.ad_cost_usd)?, "USD"),
            ("退货率", amount(&plan.return_rate)?, "比例"),
            ("单次退货损失", amount(&plan.loss_per_return_usd)?, "USD"),
            ("回款周期", payback, "天"),
            ("首批投入", investment, "CNY"),
        ] {
            cell.lines.push(LineView {
                item: item.into(),
                value: d(value),
                unit: unit.into(),
                params: vec![ParamRefView::from(&reference)],
            });
        }
        cell.lines.extend(lines(&margins.breakdown));
        cell.lines.extend(lines(&capital.breakdown));
        cell.lines.extend(lines(&economics.breakdown));
        cell.lines.extend_from_slice(&market.lines);
        cell.lines.extend_from_slice(cost_lines);
        Ok(cell)
    };
    calculate().unwrap_or_else(|e| RuleCell::bare("error", vec![e.to_string()]))
}

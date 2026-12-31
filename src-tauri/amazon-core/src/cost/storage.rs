//! 到仓日为库龄 0 的首个占用日。基础费按日均件数，利用率附加费只计适用的
//! 库龄和卖家天数，超龄费单独取评估日快照，不能按月平均摊薄。
use std::collections::BTreeMap;

use chrono::{Datelike, Days, Months, NaiveDate};
use rust_decimal::Decimal;
use serde::Deserialize;

use super::{
    detail::*, fba::Package, freight::Shipment, CostInput, Inventory, Seller, StorageMonth,
};
use crate::{Currency, ParamRef, ParamSnapshot};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Schedule {
    // 按实际年月列价，不把上一年同月份的费率结转到未知月份。
    per_ft3_usd: BTreeMap<String, Rate>,
    utilization: Utilization,
    assessment_day: u32,
    aged: Vec<AgeBand>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Utilization {
    after_seller_days: u32,
    min_ft3: Rate,
    after_stock_days: u32,
    bands: Vec<UtilizationBand>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UtilizationBand {
    over_weeks: Rate,
    per_ft3_usd: Rate,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgeBand {
    from_days: u32,
    per_ft3_usd: Rate,
    min_item_usd: Rate,
    #[serde(default)]
    exempt_categories: Vec<String>,
}

impl Schedule {
    fn validate(&self) -> std::result::Result<(), &'static str> {
        if !(1..=28).contains(&self.assessment_day)
            || !ascending(&self.aged, |band| band.from_days)
            || !ascending(&self.utilization.bands, |band| band.over_weeks)
        {
            return Err("评估日须在每月都存在，超龄和利用率档位必须严格递增");
        }
        Ok(())
    }
}

pub(super) fn validate_schedule(
    value: &serde_json::Value,
) -> std::result::Result<(), &'static str> {
    let schedule = Schedule::deserialize(value)
        .map_err(|_| "请检查月仓储费、利用率与超龄附加费，金额须为非负十进制文本。")?;
    if schedule.per_ft3_usd.is_empty()
        || schedule.per_ft3_usd.len() > 240
        || schedule
            .per_ft3_usd
            .keys()
            .any(|month| month.len() != 7 || format!("{month}-01").parse::<NaiveDate>().is_err())
    {
        return Err("请按 YYYY-MM 提供 1–240 个月的仓储费。");
    }
    if schedule.aged.len() > 100
        || schedule.utilization.bands.len() > 100
        || schedule.aged.iter().any(|b| {
            b.exempt_categories.len() > 100
                || b.exempt_categories
                    .iter()
                    .any(|s| s.trim().is_empty() || s.chars().count() > 80)
        })
    {
        return Err("请检查仓储档位或豁免类目。");
    }
    schedule.validate()
}

fn aged_charge(
    bands: &[AgeBand],
    category: &str,
    age: i64,
    volume_ft3: Decimal,
    units: Decimal,
) -> Result<Decimal> {
    let Some(band) = bands
        .iter()
        .rev()
        .find(|band| age >= i64::from(band.from_days))
    else {
        return Ok(Decimal::ZERO);
    };
    if band.exempt_categories.iter().any(|c| c == category) {
        return Ok(Decimal::ZERO);
    }
    let volume_fee = checked(volume_ft3.checked_mul(band.per_ft3_usd.0))?;
    checked(units.checked_mul(volume_fee.max(band.min_item_usd.0)))
}

pub(super) struct Storage {
    pub months: Vec<StorageMonth>,
    pub per_unit: Figure,
    pub unit_months: Figure,
}

/// 等差数列求和，日初库存为当日销售前的件数。结束日不计入占用。
struct Stock<'a> {
    arrival: NaiveDate,
    units: Decimal,
    daily: Decimal,
    /// 给出逐日在库件数时直接求和，不用日销推算。
    levels: Option<&'a [Decimal]>,
}

impl Stock<'_> {
    fn at(&self, day: NaiveDate) -> Result<Decimal> {
        let age = (day - self.arrival).num_days();
        if let Some(levels) = self.levels {
            let level = usize::try_from(age).ok().and_then(|age| levels.get(age));
            return level.copied().ok_or_else(date_error);
        }
        Ok(self.units - checked(self.daily.checked_mul(age.into()))?)
    }

    fn average(&self, start: NaiveDate, end: NaiveDate, days_in_month: Decimal) -> Result<Decimal> {
        if start >= end {
            return Ok(Decimal::ZERO);
        }
        if self.levels.is_some() {
            let mut total = Decimal::ZERO;
            for day in start.iter_days().take_while(|day| *day < end) {
                total = checked(total.checked_add(self.at(day)?))?;
            }
            return Ok(total / days_in_month);
        }
        let last = end.pred_opt().ok_or_else(date_error)?;
        let total = (self.at(start)? + self.at(last)?) * Decimal::from((end - start).num_days())
            / Decimal::TWO;
        Ok(total / days_in_month)
    }
}

fn date_error() -> crate::CoreError {
    invalid("inventory", "仓储日期超出可计算范围")
}

fn utilization_start(seller: &Seller, stock: &Stock, policy: &Utilization) -> Result<NaiveDate> {
    let first = seller.first_received_on.unwrap_or(stock.arrival);
    let after = |date: NaiveDate, days: u32| {
        date.checked_add_days(Days::new(u64::from(days) + 1))
            .ok_or_else(date_error)
    };
    Ok(after(first, policy.after_seller_days)?.max(after(stock.arrival, policy.after_stock_days)?))
}

pub(super) fn calculate(
    input: &CostInput,
    units: u32,
    package: &Package,
    shipment: &Shipment,
    params: &ParamSnapshot,
    detail: &mut Detail,
) -> Result<Storage> {
    let arrival = shipment.freight.arrival_on;
    let (days, daily, levels) = match &input.inventory {
        Inventory::HoldDays(days) => (*days, Decimal::ZERO, None),
        Inventory::SellThrough => {
            // 单日最多售完整批，避免极高日销下商值下溢，漏掉到仓当天的库存。
            let daily = input.daily_sales.min(Decimal::from(units));
            let days = checked(Decimal::from(units).checked_div(daily))?.ceil();
            (
                u16::try_from(days).map_err(|_| invalid("daily_sales", "预计售罄天数超出范围"))?,
                daily,
                None,
            )
        }
        Inventory::Daily(levels) => {
            if levels.first() != Some(&Decimal::from(units))
                || !levels.is_sorted_by(|a, b| a >= b)
                || levels.iter().any(|n| *n < Decimal::ZERO)
            {
                return Err(invalid(
                    "inventory",
                    "每日在库件数须从整批件数开始，逐日不增且不为负",
                ));
            }
            let days = levels.iter().take_while(|n| !n.is_zero()).count();
            (
                u16::try_from(days).map_err(|_| invalid("inventory", "在库天数超出范围"))?,
                Decimal::ZERO,
                Some(levels.as_slice()),
            )
        }
    };
    let stock = Stock {
        arrival,
        units: units.into(),
        daily,
        levels,
    };
    let end = arrival
        .checked_add_days(Days::new(days.into()))
        .ok_or_else(date_error)?;
    let (schedule, source): (Schedule, ParamRef) =
        table(params, "storage_monthly", &package.storage_class)?;
    let usage = &schedule.utilization;
    schedule.validate().map_err(|reason| bad(&source, reason))?;
    let seller = &input.seller;
    let usage_rate = usage
        .bands
        .iter()
        .rev()
        .find(|b| {
            seller.professional
                && seller.daily_volume_ft3 >= usage.min_ft3.0
                && seller.utilization_weeks > b.over_weeks.0
        })
        .map_or(Decimal::ZERO, |b| b.per_ft3_usd.0);
    let eligible = utilization_start(seller, &stock, usage)?;
    let from_quote = |n: Decimal| Figure::input(n).with(&shipment.per_unit.refs);
    let from_schedule = |n: Decimal| {
        Figure::sourced(n, &source)
            .with(&package.weight.refs)
            .with(&shipment.per_unit.refs)
    };
    let mut months = Vec::new();
    let mut total = Figure::input(0);
    let mut unit_months = Figure::input(0);
    let mut start = arrival;
    while start < end {
        let month = start.with_day(1).ok_or_else(date_error)?;
        let next = month
            .checked_add_months(Months::new(1))
            .ok_or_else(date_error)?;
        let month_end = end.min(next);
        let month_days = Decimal::from((next - month).num_days());
        let average = from_quote(stock.average(start, month_end, month_days)?);
        let chargeable = from_schedule(if usage_rate.is_zero() {
            Decimal::ZERO
        } else {
            stock.average(start.max(eligible), month_end, month_days)?
        });
        let volume = Figure::input(package.volume_ft3);
        let label = month.format("%Y-%m").to_string();
        let rate = schedule
            .per_ft3_usd
            .get(&label)
            .ok_or_else(|| bad(&source, &format!("缺少 {label} 的月仓储费率")))?
            .0;
        let base = average.times(&volume)?.times(&from_schedule(rate))?;
        let utilization = chargeable
            .times(&volume)?
            .times(&from_schedule(usage_rate))?;
        let assessment = month
            .with_day(schedule.assessment_day)
            .ok_or_else(date_error)?;
        let mut aged = from_schedule(Decimal::ZERO);
        if (start..month_end).contains(&assessment) {
            let age = (assessment - arrival).num_days();
            let count = from_schedule(stock.at(assessment)?);
            detail.line(
                format!("{assessment} 库龄 = 评估日 − 到仓日"),
                &from_schedule(age.into()),
                "天",
            );
            detail.line(
                format!("{assessment} 超龄评估日库存 = 到仓件数 − 已售件数"),
                &count,
                "件",
            );
            aged = from_schedule(aged_charge(
                &schedule.aged,
                &input.product.category,
                age,
                package.volume_ft3,
                count.value,
            )?);
        }
        let sum = base.plus(&utilization)?.plus(&aged)?;
        total = total.plus(&sum)?;
        unit_months = unit_months.plus(&average)?;
        detail.line(
            format!("{label} 月平均库存 = 日初库存合计 ÷ {month_days}"),
            &average,
            "件",
        );
        detail.line(
            format!("{label} 利用率附加费计费件数 = 符合条件的日初库存合计 ÷ {month_days}"),
            &chargeable,
            "件",
        );
        months.push(StorageMonth {
            month,
            average_units: average.value,
            base: detail.money(
                &format!("{label} 月仓储费 = 月平均库存 × 单件体积 × {rate}"),
                &base,
                Currency::Usd,
            )?,
            utilization: detail.money(
                &format!("{label} 利用率附加费 = 计费件数 × 单件体积 × {usage_rate}"),
                &utilization,
                Currency::Usd,
            )?,
            aged: detail.money(
                &format!("{label} 超龄附加费 = 非豁免类目评估日库存 × max(体积 × 库龄档费率, 每件最低额)"),
                &aged,
                Currency::Usd,
            )?,
            total: detail.money(
                &format!("{label} 仓储合计 = 月仓储费 + 利用率附加费 + 超龄附加费"),
                &sum,
                Currency::Usd,
            )?,
        });
        start = month_end;
    }
    let count = Figure::input(units);
    Ok(Storage {
        months,
        per_unit: total.divided_by(&count)?,
        unit_months: unit_months.divided_by(&count)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    // #57 的历史库存没有发货时的整批报价。按评估日给出的件数、库龄和体积单独核对超龄费。
    #[test]
    fn issue57_aged_inventory_uses_the_larger_charge_before_rounding() {
        let data: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/cost_golden.json")).unwrap();
        let d = |v: &Value| v.as_str().unwrap().parse::<Decimal>().unwrap();
        let bands: Vec<_> = data["parameters"]["A"]["value"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| AgeBand {
                from_days: b["from_days"].as_u64().unwrap().try_into().unwrap(),
                per_ft3_usd: Rate(d(&b["usd_ft3"])),
                min_item_usd: Rate(d(&b["usd_unit"])),
                exempt_categories: vec![],
            })
            .collect();
        let samples = data["official"]["aged"].as_array().unwrap();
        assert!(!samples.is_empty());
        for row in samples {
            let days = row["days"].as_i64().unwrap();
            let cost = aged_charge(
                &bands,
                "accessories",
                days,
                d(&row["unit_ft3"]),
                d(&row["units"]),
            )
            .unwrap();
            assert_eq!(cost.round_dp(2), d(&row["total_usd"]), "{days} 天");
        }
    }
}

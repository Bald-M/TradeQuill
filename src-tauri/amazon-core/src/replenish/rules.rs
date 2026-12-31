//! 首批备货规则的默认值和读取校验。取值不合法时报出键名，不用默认值顶替。
use std::rc::Rc;

use chrono::{Datelike, NaiveDate};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::json;

use super::SalesPhase;
use crate::cost::detail::{
    ascending, bad, checked, fraction, invalid, number, table, Figure, Rate, Result,
};
use crate::{
    Breakdown, BreakdownLine, Calculation, ParamKey, ParamRecord, ParamRef, ParamSnapshot,
    ParamSource, ParamStatus, ParamValue,
};

/// 首批备货规则所在的参数表。
pub const REPLENISH_RULE_TABLE: &str = "replenish_rule";

/// 逐日模拟的上限，两年卖不完按无法测算处理。
pub(super) const HORIZON: usize = 730;
pub(super) const MAX_DAYS: u32 = 365;
const MAX_BATCHES: usize = 6;
const MAX_SPLITS: usize = 10;

/// 需求文档没有给数的默认值，出处照实写明。
const SUGGESTED: &str = "【建议】值，需求文档未给出，见 docs/first-batch-plan.md";

/// 首批备货的默认参数。每条带自己的依据，由 `source` 写进出处。
///
/// 每条参数 id 为 `replenish_rule.<键>`、版本 1、已生效、长期有效；负责人之后按生效期修改。
pub fn default_replenish_rules(
    effective_from: NaiveDate,
    source: impl Fn(&str) -> ParamSource,
) -> Vec<ParamRecord> {
    let numbers = [
        // 5 万与选品风险上限 7 万的关系仍【待确认】，先做成参数。
        ("funding_cap_cny", "50000", "总览第 3 节启动资金"),
        ("safety_days", "7", "需求-04 第 4.2 节"),
        ("receive_days", "7", "需求-04 第 3 节"),
        ("receive_days_peak", "14", "需求-04 第 3 节"),
        ("production_days", "7", "需求-04 第 1 节的例子"),
        ("qc_days", "7", "需求-04 第 3 节 3–7 天取上限"),
        ("own_warehouse_days", "3", SUGGESTED),
        ("handover_days", "1", SUGGESTED),
        ("labeling_units_per_day", "200", "需求-04 第 7 节"),
        ("labeling_margin_days", "1", "需求-04 第 7 节"),
        ("fba_cover_min_days", "28", "需求-04 第 2 节"),
        ("fba_cover_max_days", "60", "需求-04 第 2 节"),
        ("fba_cover_max_days_peak", "45", SUGGESTED),
        // 上架后 3 个月内卖完
        ("batch_sell_out_max_days", "90", "需求-04 第 1、4.3 节"),
        ("first_order_cover_days", "90", SUGGESTED),
        ("deposit_share", "0.3", "需求-04 第 6 节的示例"),
        ("payout_days", "14", "需求-04 第 4.5 节"),
        // 单件广告费占售价的比例，有人工或选品阶段的广告费时不用
        ("ad_cost_share", "0.2", SUGGESTED),
    ];
    let jsons = [
        ("peak_months", json!([10, 11, 12]), "需求-04 第 2、4.4 节"),
        // 1–4 批四种拆法
        (
            "split_options",
            json!([
                ["1"],
                ["0.3", "0.7"],
                ["0.2", "0.3", "0.5"],
                ["0.1", "0.2", "0.3", "0.4"]
            ]),
            SUGGESTED,
        ),
        // 示例是日均 3–6 单，再到 10 单
        (
            "sales_ramp",
            json!([
                {"fromDay": 0, "share": "0.3"},
                {"fromDay": 14, "share": "0.6"},
                {"fromDay": 28, "share": "1"}
            ]),
            "按需求-04 第 6 节的示例换算",
        ),
    ];
    numbers
        .into_iter()
        .map(|(key, value, basis)| {
            let value = value.parse().expect("默认值是合法小数");
            (key, ParamValue::Number(value), basis)
        })
        .chain(
            jsons
                .into_iter()
                .map(|(key, value, basis)| (key, ParamValue::Json(value), basis)),
        )
        .map(|(key, value, basis)| ParamRecord {
            id: format!("{REPLENISH_RULE_TABLE}.{key}"),
            version: 1,
            key: ParamKey::new(REPLENISH_RULE_TABLE, key),
            value,
            effective_from,
            effective_to: None,
            status: ParamStatus::Active,
            source: source(basis),
        })
        .collect()
}

/// 已校验为整数的参数。人工改过的取值没有出处，`refs` 为空。
#[derive(Clone)]
pub(super) struct Whole {
    pub n: u32,
    pub refs: Vec<Rc<ParamRef>>,
}

impl Whole {
    pub fn figure(&self) -> Figure {
        Figure::input(self.n).with(&self.refs)
    }
}

fn whole(params: &ParamSnapshot, key: &str, min: u32, max: u32) -> Result<Whole> {
    let Figure { value, refs } = number(params, ParamKey::new(REPLENISH_RULE_TABLE, key))?;
    let n = u32::try_from(value)
        .ok()
        .filter(|n| value.fract().is_zero() && (min..=max).contains(n))
        .ok_or_else(|| {
            bad(
                &refs[0],
                &format!("须为 {min}–{max} 的整数，实际为 {value}"),
            )
        })?;
    Ok(Whole { n, refs })
}

/// 签收后几天能上架，旺季月份签收的按旺季天数。首批方案和报告的最晚发货日都按它算。
pub(super) struct Receiving {
    pub days: Whole,
    pub days_peak: Whole,
    peak_months: Vec<u32>,
    peak_months_ref: Rc<ParamRef>,
}

impl Receiving {
    pub fn read(params: &ParamSnapshot) -> Result<Self> {
        let days = |key| whole(params, key, 0, MAX_DAYS);
        let (days, days_peak) = (days("receive_days")?, days("receive_days_peak")?);
        let (peak_months, source): (Vec<u32>, _) =
            table(params, REPLENISH_RULE_TABLE, "peak_months")?;
        if !ascending(&peak_months, |m| *m) || peak_months.iter().any(|m| !(1..=12).contains(m)) {
            return Err(bad(&source, "旺季月份须为 1–12，从小到大且不重复"));
        }
        Ok(Self {
            days,
            days_peak,
            peak_months,
            peak_months_ref: Rc::new(source),
        })
    }

    pub fn is_peak(&self, day: NaiveDate) -> bool {
        self.peak_months.contains(&day.month())
    }

    pub fn after(&self, arrive_on: NaiveDate) -> &Whole {
        if self.is_peak(arrive_on) {
            &self.days_peak
        } else {
            &self.days
        }
    }

    /// 上架天数的出处：天数本身，和划分旺季的月份。
    pub fn refs(&self, arrive_on: NaiveDate) -> Vec<Rc<ParamRef>> {
        let mut refs = self.after(arrive_on).refs.clone();
        refs.push(self.peak_months_ref.clone());
        refs
    }
}

pub(super) struct Rules {
    pub funding_cap: Figure,
    pub safety_days: Whole,
    pub receiving: Receiving,
    pub production_days: Whole,
    pub qc_days: Whole,
    pub own_warehouse_days: Whole,
    pub handover_days: Whole,
    pub labeling_units_per_day: Whole,
    pub labeling_margin_days: Whole,
    pub cover_min_days: Whole,
    pub cover_max_days: Whole,
    pub cover_max_days_peak: Whole,
    pub sell_out_max_days: Whole,
    pub first_order_cover_days: Whole,
    pub deposit_share: Figure,
    pub payout_days: Whole,
    pub ad_cost_share: Figure,
    pub splits: Vec<Vec<Decimal>>,
    pub splits_ref: ParamRef,
}

impl Rules {
    pub fn read(params: &ParamSnapshot) -> Result<Self> {
        let days = |key| whole(params, key, 0, MAX_DAYS);
        let some_days = |key| whole(params, key, 1, MAX_DAYS);

        let funding_cap = number(
            params,
            ParamKey::new(REPLENISH_RULE_TABLE, "funding_cap_cny"),
        )?;
        if funding_cap.value.is_zero() {
            return Err(bad(&funding_cap.refs[0], "资金上限须为正数"));
        }
        let cover_min_days = days("fba_cover_min_days")?;
        let ceiling = |key| {
            let max = some_days(key)?;
            if max.n < cover_min_days.n {
                return Err(bad(
                    &max.refs[0],
                    &format!("不能小于供货下限 {} 天", cover_min_days.n),
                ));
            }
            Ok(max)
        };
        let (splits, splits_ref): (Vec<Vec<Rate>>, _) =
            table(params, REPLENISH_RULE_TABLE, "split_options")?;
        // 先确认每份都不超过 1，再求和，求和不会溢出。
        let broken = |shares: &Vec<Rate>| {
            shares.is_empty()
                || shares.len() > MAX_BATCHES
                || shares.iter().any(|s| s.0.is_zero() || s.0 > Decimal::ONE)
                || shares.iter().map(|s| s.0).sum::<Decimal>() != Decimal::ONE
        };
        if splits.is_empty() || splits.len() > MAX_SPLITS || splits.iter().any(broken) {
            return Err(bad(
                &splits_ref,
                &format!(
                    "须有 1–{MAX_SPLITS} 种拆法，每种 1–{MAX_BATCHES} 批，每批份额为正且合计为 1"
                ),
            ));
        }
        Ok(Self {
            funding_cap,
            safety_days: days("safety_days")?,
            receiving: Receiving::read(params)?,
            production_days: days("production_days")?,
            qc_days: days("qc_days")?,
            own_warehouse_days: days("own_warehouse_days")?,
            handover_days: days("handover_days")?,
            labeling_units_per_day: whole(params, "labeling_units_per_day", 1, 1_000_000)?,
            labeling_margin_days: days("labeling_margin_days")?,
            cover_max_days: ceiling("fba_cover_max_days")?,
            cover_max_days_peak: ceiling("fba_cover_max_days_peak")?,
            cover_min_days,
            sell_out_max_days: some_days("batch_sell_out_max_days")?,
            first_order_cover_days: some_days("first_order_cover_days")?,
            deposit_share: fraction(params, REPLENISH_RULE_TABLE, "deposit_share")?,
            payout_days: some_days("payout_days")?,
            ad_cost_share: fraction(params, REPLENISH_RULE_TABLE, "ad_cost_share")?,
            splits: splits
                .into_iter()
                .map(|shares| shares.into_iter().map(|s| s.0).collect())
                .collect(),
            splits_ref,
        })
    }

    /// 上架当天供货天数的上限，旺季月份上架的按旺季上限。
    pub fn cover_max(&self, shelf_on: NaiveDate) -> &Whole {
        if self.receiving.is_peak(shelf_on) {
            &self.cover_max_days_peak
        } else {
            &self.cover_max_days
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RampPhase {
    from_day: u32,
    share: Rate,
}

/// 目标日销按 `sales_ramp` 的爬坡比例换成分段日销，作为正常线。
pub fn ramp_sales(
    daily_units: Decimal,
    params: &ParamSnapshot,
) -> Result<Calculation<Vec<SalesPhase>>> {
    if daily_units <= Decimal::ZERO {
        return Err(invalid("daily_units", "目标日销须为正数"));
    }
    let (ramp, source): (Vec<RampPhase>, _) = table(params, REPLENISH_RULE_TABLE, "sales_ramp")?;
    if ramp.first().is_none_or(|p| p.from_day != 0)
        || !ascending(&ramp, |p| p.from_day)
        || ramp
            .iter()
            .any(|p| p.share.0.is_zero() || p.share.0 > Decimal::ONE)
    {
        return Err(bad(
            &source,
            "须从第 0 天起分段，天数递增，每段比例大于 0 且不超过 1",
        ));
    }
    let (mut sales, mut lines) = (Vec::new(), Vec::new());
    for RampPhase { from_day, share } in ramp {
        let units = checked(daily_units.checked_mul(share.0))?;
        lines.push(BreakdownLine {
            item: format!(
                "上架后第 {from_day} 天起正常日销 = 目标日销 {daily_units} × {}",
                share.0
            ),
            value: units,
            unit: "件".into(),
            params: vec![source.clone()],
        });
        sales.push(SalesPhase {
            from_day,
            daily_units: units,
        });
    }
    Ok(Calculation {
        result: sales,
        breakdown: Breakdown {
            as_of: params.as_of(),
            lines,
        },
    })
}

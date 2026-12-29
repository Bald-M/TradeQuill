//! 简化表只做试算，不因浏览、改日期或刷新而追加计算记录。
//! 只允许覆盖已确认方案中的渠道与日销，商品数值取自同一任务的有效证据。
use super::{d, lines, LineView, Metric, RuleCell, Rules};
use crate::tools::{
    cost::{money, plan_for, COST_METRICS},
    text_ok,
};
use amazon_core::{
    convert_money,
    cost::{cost_matrix, Cost, Season},
    BreakdownLine, CoreError, Currency, Money, ParamSnapshot,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Options {
    pub channel: Option<String>,
    pub daily_sales: Option<String>,
}

impl Options {
    pub(super) fn validate(&self) -> Result<Selection<'_>, String> {
        if self
            .channel
            .as_deref()
            .is_some_and(|s| !text_ok(s, 128) || s.trim() != s)
        {
            return Err("请选择有效的头程渠道。".into());
        }
        let daily_sales = self
            .daily_sales
            .as_deref()
            .map(|s| {
                let valid = s.len() <= 13
                    && s.split('.').next().is_some_and(|n| n.len() <= 9)
                    && s.bytes().all(|c| c.is_ascii_digit() || c == b'.')
                    && !s.starts_with('.')
                    && !s.ends_with('.');
                Decimal::from_str_exact(s)
                    .ok()
                    .filter(|v| {
                        valid
                            && v.scale() <= 3
                            && *v > Decimal::ZERO
                            && *v < Decimal::from(1_000_000_000u32)
                    })
                    .ok_or_else(|| "目标日销应为正数，整数最多 9 位，小数最多 3 位。".to_string())
            })
            .transpose()?;
        Ok(Selection {
            channel: self.channel.as_deref(),
            daily_sales,
        })
    }
}

pub(super) struct Selection<'a> {
    channel: Option<&'a str>,
    daily_sales: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub channel: Option<String>,
    pub daily_sales: Option<String>,
    pub planned_season: Option<&'static str>,
    pub warnings: Vec<String>,
    pub off_peak: Side,
    pub peak: Side,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Side {
    pub status: &'static str,
    pub message: Option<String>,
    pub values: Value,
    pub lines: Vec<LineView>,
}

impl Preview {
    fn unavailable(channel: Option<&str>, message: impl Into<String>) -> Self {
        let side = Side {
            status: "unavailable",
            message: Some(message.into()),
            values: Value::Null,
            lines: vec![],
        };
        Self {
            channel: channel.map(String::from),
            daily_sales: None,
            planned_season: None,
            warnings: vec![],
            off_peak: side.clone(),
            peak: side,
        }
    }
}

/// 月明细是整批金额，汇总为单件分摊。两者不可混作同一个月的费用。
fn side(result: &Result<Cost, CoreError>, lines: Vec<LineView>, params: &ParamSnapshot) -> Side {
    // 成本引擎已在明细中按同一快照记录双币金额和汇率版本。展示换算不参与门槛判断。
    let dual = |amount: Money| {
        let target = match amount.currency {
            Currency::Cny => Currency::Usd,
            Currency::Usd => Currency::Cny,
        };
        let mut value = money(amount);
        value["equivalent"] = convert_money(amount, target, params)
            .map(|m| money(m.result))
            .unwrap_or(Value::Null);
        value
    };
    match result {
        Ok(c) => Side {
            status: "ready",
            message: None,
            lines,
            values: json!({
                "sizeTier":c.size_tier,"freight":dual(c.freight.per_unit),
                "fulfillment":dual(c.fulfillment),"storage":dual(c.storage),
                "months":c.months.iter().map(|m|json!({"month":m.month.format("%Y-%m").to_string(),
                    "total":dual(m.total)})).collect::<Vec<_>>(),
                "duty":dual(c.duty),"landed":dual(c.landed),"grossMargin":d(c.gross_margin),
                "roi":d(c.roi),"cashTied":dual(c.cash_tied),"purchaseCeiling":dual(c.purchase_ceiling),
            }),
        },
        Err(e) => Side {
            status: if matches!(e,CoreError::ExpiredParam{key,..} if key.table=="freight_quote") {
                "expired"
            } else {
                "unavailable"
            },
            message: Some(e.to_string()),
            values: Value::Null,
            lines,
        },
    }
}

pub(super) struct Request<'a> {
    pub asin: &'a str,
    pub params: &'a ParamSnapshot,
    pub metrics: &'a BTreeMap<String, Metric>,
    pub sources: &'a BTreeMap<String, String>,
    pub selection: &'a Selection<'a>,
}

impl Request<'_> {
    pub(super) fn preview(&self, channels: &mut BTreeSet<String>, rules: &mut Rules) -> Preview {
        let Ok((plan, reference)) = plan_for(self.params, self.asin) else {
            return Preview::unavailable(
                self.selection.channel,
                "发货日没有可用的已确认装箱与渠道方案，请核对选品成本方案。",
            );
        };
        channels.extend(plan.channels.iter().cloned());
        let channel = self
            .selection
            .channel
            .unwrap_or(&plan.channels[0])
            .to_string();
        if !plan.channels.contains(&channel) {
            return Preview::unavailable(Some(&channel), "该产品的已确认方案不含所选渠道。");
        }
        let mut raw = [Decimal::ZERO; 6];
        for (slot, (name, unit, source)) in raw.iter_mut().zip(COST_METRICS) {
            let value = self
                .metrics
                .get(name)
                .filter(|m| {
                    m.unit == unit
                        && m.evidence_id
                            .as_ref()
                            .and_then(|id| self.sources.get(id))
                            .is_some_and(|s| s == source)
                })
                .and_then(|m| Decimal::from_str_exact(&m.value).ok())
                .filter(|n| *n > Decimal::ZERO);
            let Some(value) = value else {
                return Preview::unavailable(
                    Some(&channel),
                    format!("请补齐或核对 {source} 的 {name}（{unit}）及证据。"),
                );
            };
            *slot = value;
        }
        let Ok(mut input) = plan.build(self.params.as_of(), raw) else {
            return Preview::unavailable(Some(&channel), "请核对装箱和销售方案的字段与单位。");
        };
        input.channels = vec![channel.clone()];
        if let Some(v) = self.selection.daily_sales {
            input.daily_sales = v;
        }
        let mut calc = match cost_matrix(&input, self.params) {
            Ok(calc) => calc,
            Err(e) => return Preview::unavailable(Some(&channel), e.to_string()),
        };
        calc.breakdown.lines.push(BreakdownLine {
            item: if self.selection.daily_sales.is_some() {
                "本次输入的目标日销"
            } else {
                "成本方案的日销"
            }
            .into(),
            value: input.daily_sales,
            unit: "件/日".into(),
            params: vec![reference.clone()],
        });
        calc.breakdown.lines.push(BreakdownLine {
            item: "成本方案的周转天数".into(),
            value: input.turnover_days.into(),
            unit: "天".into(),
            params: vec![reference],
        });
        let row = &calc.result.rows[0];
        // 成本引擎按「渠道/时段/公式」标注时段专属明细，其余是两季公共项。
        let mut off = vec![];
        let mut peak = vec![];
        let off_prefix = format!("{channel}/off_peak/");
        let peak_prefix = format!("{channel}/peak/");
        for line in lines(&calc.breakdown) {
            if line.item.starts_with(&off_prefix) {
                off.push(line);
            } else if line.item.starts_with(&peak_prefix) {
                peak.push(line);
            } else {
                off.push(line.clone());
                peak.push(line);
            }
        }
        let (planned_season, planned, details) = match calc.result.planned_season {
            Season::OffPeak => ("offPeak", &row.off_peak, &off),
            Season::Peak => ("peak", &row.peak, &peak),
        };
        if rules.market.details["tier"] == "micro" {
            rules.finance = match planned {
                Ok(cost) => super::finance::evaluate(
                    self.params,
                    self.asin,
                    &input,
                    cost,
                    &rules.market,
                    details,
                ),
                Err(_) => RuleCell::bare("pending", vec!["计划发货时段的成本不可用".into()]),
            };
        }
        Preview {
            channel: Some(channel),
            daily_sales: Some(d(input.daily_sales)),
            planned_season: Some(planned_season),
            off_peak: side(&row.off_peak, off, self.params),
            peak: side(&row.peak, peak, self.params),
            warnings: calc.result.warnings,
        }
    }
}

//! 把一个候选的数据、试算、门槛和段落草稿排成报告内容（需求-01 F3、第 6.6 节）。
//!
//! 只读。先算出全部内容和摘要，与上一版不同才由调用方落库。缺数据时写明原因，不补零；
//! 每个算得出的数字都带出处。

use std::collections::{BTreeMap, BTreeSet};

use amazon_core::{
    cost::{Cost, Season},
    selection::{
        sensitivity, SensitivityInput, SensitivityResult, UnitEconomics, SCREEN_RULE_TABLE,
    },
    Breakdown, BreakdownLine, Calculation, CoreError, Money, ParamKey, ParamRecord, ParamRef,
    ParamSnapshot,
};
use chrono::{Days, NaiveDate};
use rusqlite::Transaction;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::template::{self, Template};
use crate::candidates::Metric;
use crate::shortlist::{
    self, d, lines, review_key, Check, LineView, RuleCell, ShortlistRow, ShortlistView,
    CHECK_CODES, RULE_LABELS,
};
use crate::suggestions::Suggestion;
use crate::tasks::{self, Task};
use crate::tools::{
    self,
    cost::Trial,
    submit::{market_rows, SampleRow},
};
use crate::{params, Actor};

/// 报告模板的版本。段落、字段或摘要口径变化时加大。
pub(super) const TEMPLATE_VERSION: i64 = 1;

pub(super) const SECTIONS: [(&str, &str); 6] = [
    ("product", "产品基本情况"),
    ("cost", "成本结构"),
    ("competition", "需求与竞争"),
    ("lifecycle", "生命周期"),
    ("ip", "专利与商标"),
    ("reviews", "评论分析"),
];

pub(super) const SCENARIOS: [(&str, &str); 3] = [
    ("conservative", "保守"),
    ("target", "目标"),
    ("upside", "上行"),
];

/// 敏感性测试的七项冲击，依次为代码、名称和参数键。
const SHOCKS: [(&str, &str, &str); 7] = [
    ("price", "售价", "sensitivity_price_change"),
    ("ad", "广告", "sensitivity_ad_change"),
    ("returnRate", "退货率", "sensitivity_return_rate_pp"),
    ("firstLeg", "头程", "sensitivity_first_leg_change"),
    ("purchase", "采购", "sensitivity_purchase_change"),
    ("fx", "汇率", "sensitivity_fx_change"),
    ("volume", "销量", "sensitivity_volume_change"),
];

const NO_SOURCE: &str = "没有可核对的来源数据。";
const NO_KEYWORDS: &str = "当前数据源未提供，关键词数据还没有接入。";
const NO_SELLERS: &str =
    "数据源的商品列表没有卖家类型，算不出销量占比。自营在 Top5 里的个数另列，不能当作份额。";

/// 生成一版报告的条件。渠道和日销为空时按产品方案。
#[derive(Debug, Clone, PartialEq)]
pub struct ReportOptions {
    pub ship_on: NaiveDate,
    pub channel: Option<String>,
    pub daily_sales: Option<String>,
    /// 旺季开始销售的日期，用来倒推最晚发货日。
    pub peak_start_on: Option<NaiveDate>,
}

/// 同一发货日、渠道和日销下的简化表。一次为多个候选生成时只算一遍。
pub(super) struct Board {
    pub(super) task: Task,
    pub(super) template: Result<Template, String>,
    snapshot: ParamSnapshot,
    /// 淡旺季参数和头程报价的各段记录，倒推发货日时要看其他日期用哪一段。
    dated: Vec<ParamRecord>,
    view: ShortlistView,
}

impl Board {
    pub(super) fn read(
        tx: &Transaction<'_>,
        task_id: &str,
        options: &ReportOptions,
    ) -> Result<Self, String> {
        let records = params::records(tx)?;
        let snapshot = ParamSnapshot::resolve(&records, options.ship_on);
        Ok(Self {
            task: tasks::get(tx, task_id)?,
            template: template::load(&records, &snapshot),
            snapshot,
            dated: records
                .into_iter()
                .filter(|record| record.key == season_key() || record.key.table == FREIGHT_QUOTE)
                .collect(),
            view: shortlist::view_with_options(
                tx,
                task_id,
                options.ship_on,
                &shortlist::Options {
                    channel: options.channel.clone(),
                    daily_sales: options.daily_sales.clone(),
                },
            )?,
        })
    }

    /// 某渠道在 `on` 那天发货的时效。那天没有有效报价时，按计划发货日有效的同时段报价估算；
    /// 报价互相冲突或时效有误时不估算。
    fn transit(&self, on: &ParamSnapshot, channel: &str, season: Season) -> Transit {
        let key = quote_key(channel, season);
        let (quote, reference) = match on.json(&key) {
            Err(
                error @ (CoreError::MissingParam { .. }
                | CoreError::ExpiredParam { .. }
                | CoreError::NotYetEffective { .. }),
            ) => self.snapshot.json(&key).map_err(|_| error)?,
            quoted => quoted?,
        };
        match quote["transit_days"].as_u64() {
            Some(days @ 1..=3650) => Ok((days as u32, reference)),
            _ => Err(CoreError::InvalidParamValue {
                key,
                reason: "时效须为 1–3650 整天".into(),
            }),
        }
    }

    /// 那天发货属于哪个时段、时效多长。淡旺季参数没有覆盖那天时返回错误。
    fn sailing(
        &self,
        on: &ParamSnapshot,
        channel: &str,
    ) -> Result<(Season, ParamRef, Transit), CoreError> {
        let (season, reference) = season_on(on)?;
        Ok((season, reference, self.transit(on, channel, season)))
    }

    /// 不晚于 `start` 到仓的最后一个发货日。时效随发货那天的时段和报价变，所以逐段往回找，不直接
    /// 相减。没有报价的日子跳过并写明；不知道时段的日子不猜，会影响结果时就算不出。
    fn latest_ship(&self, channel: &str, start: NaiveDate) -> Result<LatestShip, String> {
        let seasons = [Season::OffPeak, Season::Peak];
        let quotes = seasons.map(|season| quote_key(channel, season));
        let records: Vec<ParamRecord> = self
            .dated
            .iter()
            .filter(|record| record.key == season_key() || quotes.contains(&record.key))
            .cloned()
            .collect();
        let params_on = |day| ParamSnapshot::resolve(&records, day);
        // 时段和报价只在这些日子变，两次变化之间每天都一样；最早一段之前什么都没有。
        let mut changes: BTreeSet<NaiveDate> = records
            .iter()
            .flat_map(|record| [Some(record.effective_from), record.effective_to])
            .flatten()
            .collect();
        changes.insert(NaiveDate::MIN);
        // 从某一天往回，依次给出每一段的首日和末日。
        let spans = |mut last: NaiveDate| {
            changes.range(..=last).rev().map(move |from| {
                let span = (*from, last);
                last = from.pred_opt().unwrap_or(last);
                span
            })
        };

        let mut shortest = None;
        let found = spans(start).find_map(|(from, last)| {
            let params = params_on(last);
            let known = seasons.map(|season| self.transit(&params, channel, season));
            let known = known.iter().flatten().map(|(days, _)| *days);
            shortest = known.chain(shortest).min();
            let (season, season_ref, transit) = self.sailing(&params, channel).ok()?;
            let (days, quote) = transit.ok()?;
            let day = last.min(start - Days::new(days.into()));
            (day >= from).then_some((day, season, season_ref, days, quote))
        });

        // 没有报价的日子按不快于沿途最短的时效处理：离旺季开始日比它还近就算赶不上，不影响结果。
        let limit = shortest.map_or(start, |days| start - Days::new(days.into()));
        let mut gaps: Vec<(NaiveDate, NaiveDate, Season, ParamRef)> = Vec::new();
        for (from, to) in spans(limit) {
            if found.as_ref().is_some_and(|(day, ..)| to <= *day) {
                break;
            }
            let (season, season_ref, transit) = self
                .sailing(&params_on(to), channel)
                .map_err(|error| format!("不知道 {to} 属于淡季还是旺季：{error}"))?;
            let Err(error) = transit else { continue };
            if found.is_none() {
                let name = season_label(season);
                return Err(format!("{to} 属于{name}，没有可用报价：{error}"));
            }
            match gaps.last_mut() {
                // 中途变的是别的参数，仍是同一段。
                Some((first, _, _, same)) if *same == season_ref && *first == to + Days::new(1) => {
                    *first = from;
                }
                _ => gaps.push((from, to, season, season_ref)),
            }
        }
        let (day, season, season_ref, days, quote) =
            found.ok_or("没有能在旺季开始日之前到仓的发货日。")?;

        let line = |item: String, value: i64, unit: &str, params: Vec<ParamRef>| BreakdownLine {
            item,
            value: value.into(),
            unit: unit.into(),
            params,
        };
        let name = season_label(season);
        let arrive = day + Days::new(days.into());
        let remark = requote(&quote, day);
        let mut notes = Vec::new();
        if !remark.is_empty() {
            notes.push(format!("{day} 按{name}报价估算{remark}"));
        }
        let item = format!("最晚发货日 {day} 属于{name}，按{name}报价时效 {arrive} 到仓{remark}");
        let peak = i64::from(season == Season::Peak);
        let mut basis = vec![
            line(item, days.into(), "天", vec![quote]),
            line(format!("{day} 是否为旺季"), peak, "是=1", vec![season_ref]),
        ];
        // 到仓日早于旺季开始日，说明日期是被换季或换报价卡住的。
        let next = day + Days::new(1);
        if arrive < start {
            if let Ok((season, season_ref, Ok((days, quote)))) =
                self.sailing(&params_on(next), channel)
            {
                let name = season_label(season);
                let remark = requote(&quote, next);
                let item = format!(
                    "再晚一天（{next}）属于{name}，按{name}报价时效赶不上旺季开始日 {start}{remark}"
                );
                basis.push(line(item, days.into(), "天", vec![quote, season_ref]));
            }
        }
        for (from, to, season, season_ref) in gaps {
            let name = season_label(season);
            let span = if from == to {
                to.to_string()
            } else {
                format!("{from} 至 {to}")
            };
            let note = format!(
                "{span} 属于{name}，没有可用报价，没有考虑在这段时间发货，实际可能可以更晚"
            );
            let skipped = (to - from).num_days() + 1;
            basis.push(line(note.clone(), skipped, "天", vec![season_ref]));
            notes.push(note);
        }
        Ok(LatestShip { day, basis, notes })
    }
}

/// 整天的时效和依据的报价。
type Transit = Result<(u32, ParamRef), CoreError>;

struct LatestShip {
    day: NaiveDate,
    basis: Vec<BreakdownLine>,
    /// 这个日期的前提。明细里已经写了，还要直接显示在数字下面。
    notes: Vec<String>,
}

/// 接在说明后面的提醒：发货那天报价无效，只能用来估算。报价有效时为空。
fn requote(quote: &ParamRef, day: NaiveDate) -> String {
    let when = match quote.effective_to {
        _ if day < quote.effective_from => format!("{} 才生效", quote.effective_from),
        Some(end) if end <= day => format!("{end} 失效"),
        _ => return String::new(),
    };
    format!("；该报价 {when}，发货前要重新询价")
}

fn season_on(on: &ParamSnapshot) -> Result<(Season, ParamRef), CoreError> {
    let (value, reference) = on.json(&season_key())?;
    match Season::deserialize(value) {
        Ok(season) => Ok((season, reference)),
        Err(_) => Err(CoreError::InvalidParamValue {
            key: season_key(),
            reason: "须为 off_peak 或 peak".into(),
        }),
    }
}

const FREIGHT_QUOTE: &str = "freight_quote";

fn quote_key(channel: &str, season: Season) -> ParamKey {
    let period = match season {
        Season::OffPeak => "off_peak",
        Season::Peak => "peak",
    };
    ParamKey::new(FREIGHT_QUOTE, format!("{channel}/{period}"))
}

fn season_key() -> ParamKey {
    ParamKey::new("cost_rule", "season")
}

fn season_label(season: Season) -> &'static str {
    match season {
        Season::OffPeak => "淡季",
        Season::Peak => "旺季",
    }
}

/// 一个数字及其出处。`key` 稳定，也是版本对比的键。
#[derive(Clone, Serialize)]
struct Figure {
    key: String,
    label: String,
    value: Option<String>,
    unit: String,
    /// 第三方估算值。
    estimated: bool,
    /// ready，或 missing（缺数据）、unavailable（参数不可用，没有计算）、error（数据有误）。
    state: &'static str,
    reason: Option<String>,
    source: Option<Value>,
    /// 数字的前提，和所在部分的说明一起显示在数字下面。
    #[serde(skip)]
    notes: Vec<String>,
}

impl Figure {
    fn ready(
        key: impl Into<String>,
        label: impl Into<String>,
        value: impl Into<String>,
        unit: impl Into<String>,
        source: Value,
    ) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            value: Some(value.into()),
            unit: unit.into(),
            estimated: false,
            state: "ready",
            reason: None,
            source: Some(source),
            notes: Vec::new(),
        }
    }

    fn missing(
        key: impl Into<String>,
        label: impl Into<String>,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            value: None,
            unit: String::new(),
            estimated: false,
            state: "missing",
            reason: Some(reason.into()),
            source: None,
            notes: Vec::new(),
        }
    }

    fn failed(key: impl Into<String>, label: impl Into<String>, error: &CoreError) -> Self {
        Self {
            state: shortlist::error_status(error),
            ..Self::missing(key, label, error.to_string())
        }
    }

    fn estimated(self) -> Self {
        Self {
            estimated: self.state == "ready",
            ..self
        }
    }
}

fn from_calculation(id: Option<&str>, lines: Vec<LineView>) -> Value {
    json!({ "kind": "calculation", "calculationId": id, "lines": lines })
}

fn from_evidence(id: &str) -> Value {
    json!({ "kind": "evidence", "evidenceId": id })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GateView {
    pub gate: String,
    pub label: String,
    /// pass / review / pending / exclude / notStarted
    pub status: String,
    pub reasons: Vec<String>,
    /// 依据的硬门槛，明细在内容的 `rules` 里。
    pub rules: Vec<String>,
}

impl GateView {
    pub(super) fn new(gate: &str, label: &str, rules: &[&str]) -> Self {
        Self {
            gate: gate.into(),
            label: label.into(),
            status: "pass".into(),
            reasons: Vec::new(),
            rules: rules.iter().map(|rule| (*rule).into()).collect(),
        }
    }

    /// 多项依据取最严重的一条，相同的原因只列一次。
    pub(super) fn add(&mut self, status: &str, reason: impl Into<String>) {
        let rank = |status: &str| match status {
            "pass" => 0,
            "review" => 1,
            "pending" => 2,
            _ => 3,
        };
        if rank(status) > rank(&self.status) {
            self.status = status.into();
        }
        let reason = reason.into();
        if !self.reasons.contains(&reason) {
            self.reasons.push(reason);
        }
    }

    fn add_rule(&mut self, rule: &str, cell: &RuleCell) {
        let label = rule_label(rule);
        let status = cell.effective(rule);
        match &cell.override_ {
            Some(released) if released.stale => {
                self.add(status, format!("{label}：原放行已失效，须重新核对。"));
            }
            Some(released) => self.add(status, format!("{label}：已放行，{}", released.reason)),
            None => {}
        }
        if status != "pass" {
            self.add(status, format!("{label}：{}", rule_reason(cell)));
        }
    }
}

fn rule_label(rule: &str) -> &str {
    RULE_LABELS
        .iter()
        .find(|(code, _)| *code == rule)
        .map_or(rule, |(_, label)| label)
}

fn rule_reason(cell: &RuleCell) -> String {
    match cell.status {
        "missing" => format!("缺少 {} 项指标。", cell.missing.len()),
        _ => cell.reasons.join("；"),
    }
}

/// 三档销售情景和七项压力同时发生后的单件经济。
struct Scenarios {
    /// 单件经济算不出的原因。七项冲击和三档销量不受影响。
    reason: Option<String>,
    shocks: Vec<Shock>,
    assumptions: Vec<BreakdownLine>,
    basis: Option<SensitivityInput>,
    rows: Vec<ScenarioRow>,
}

struct Shock {
    code: &'static str,
    label: &'static str,
    /// 幅度、单位和参数版本，或参数不可用的原因。
    value: Result<(Decimal, &'static str, ParamRef), CoreError>,
}

struct ScenarioRow {
    code: &'static str,
    label: &'static str,
    units: Decimal,
    economics: Option<Calculation<SensitivityResult>>,
}

impl Scenarios {
    fn read(
        row: &ShortlistRow,
        snapshot: &ParamSnapshot,
        planned: Result<(&Trial, &Cost), String>,
    ) -> Self {
        let shocks = SHOCKS
            .into_iter()
            .map(|(code, label, key)| {
                let value = snapshot.number(&ParamKey::new(SCREEN_RULE_TABLE, key)).map(
                    |(value, reference)| match code {
                        "returnRate" => (value * Decimal::ONE_HUNDRED, "个百分点", reference),
                        _ => (value, "比例", reference),
                    },
                );
                Shock { code, label, value }
            })
            .collect();
        let units: Vec<_> = SCENARIOS
            .into_iter()
            .filter_map(|(code, label)| {
                let text = row.rules.market.details["scenarios"][code].as_str()?;
                Some((code, label, Decimal::from_str_exact(text).ok()?))
            })
            .collect();
        let mut scenarios = Self {
            reason: None,
            shocks,
            assumptions: Vec::new(),
            basis: None,
            rows: Vec::new(),
        };
        if units.is_empty() {
            scenarios.reason = Some(format!(
                "没有三档销量，{}：{}",
                rule_label("market"),
                rule_reason(&row.rules.market)
            ));
            return scenarios;
        }
        let basis = planned.and_then(|(trial, cost)| {
            let input = shortlist::sensitivity_input(
                snapshot,
                &row.asin,
                &trial.cost_input,
                cost,
                Decimal::ZERO,
            )
            .map_err(assumption_error)?;
            let (_, reference) = snapshot
                .json(&shortlist::plan_key(&row.asin))
                .map_err(assumption_error)?;
            Ok((input, reference))
        });
        match basis {
            Ok((input, reference)) => {
                scenarios.assumptions = [
                    ("单件广告费", input.ad_cost_per_unit.amount, "USD"),
                    ("退货率", input.return_rate, "比例"),
                    ("单次退货损失", input.loss_per_return.amount, "USD"),
                ]
                .into_iter()
                .map(|(item, value, unit)| BreakdownLine {
                    item: format!("财务假设：{item}"),
                    value,
                    unit: unit.into(),
                    params: vec![reference.clone()],
                })
                .collect();
                scenarios.basis = Some(input);
            }
            Err(reason) => scenarios.reason = Some(reason),
        }
        for (code, label, units) in units {
            let economics = scenarios.basis.as_ref().and_then(|basis| {
                let input = SensitivityInput {
                    monthly_units: units,
                    ..basis.clone()
                };
                match sensitivity(&input, snapshot) {
                    Ok(calculation) => Some(calculation),
                    Err(error) => {
                        scenarios.reason = Some(error.to_string());
                        None
                    }
                }
            });
            scenarios.rows.push(ScenarioRow {
                code,
                label,
                units,
                economics,
            });
        }
        scenarios
    }

    fn breakdown(&self) -> Vec<BreakdownLine> {
        let shocks = self.shocks.iter().filter_map(|shock| {
            let (value, unit, reference) = shock.value.as_ref().ok()?;
            Some(BreakdownLine {
                item: format!("冲击：{}", shock.label),
                value: *value,
                unit: (*unit).into(),
                params: vec![reference.clone()],
            })
        });
        let rows = self.rows.iter().flat_map(|row| {
            row.economics.iter().flat_map(move |calculation| {
                calculation.breakdown.lines.iter().map(move |line| {
                    let mut line = line.clone();
                    line.item = format!("{}/{}", row.label, line.item);
                    line
                })
            })
        });
        shocks
            .chain(self.assumptions.iter().cloned())
            .chain(rows)
            .collect()
    }

    fn target_stressed_profit(&self) -> Option<Decimal> {
        let row = self.rows.iter().find(|row| row.code == "target")?;
        Some(row.economics.as_ref()?.result.stressed.unit_profit.amount)
    }

    fn output(&self) -> Value {
        let side = |economics: &UnitEconomics| {
            Value::from_iter(
                economics_values(economics).map(|(field, _, value, _)| (field, Value::from(value))),
            )
        };
        json!({
            "shocks": self.shocks.iter().filter_map(|shock| {
                Some((shock.code, d(shock.value.as_ref().ok()?.0)))
            }).collect::<BTreeMap<_, _>>(),
            "rows": self.rows.iter().map(|row| json!({
                "code": row.code,
                "units": d(row.units),
                "base": row.economics.as_ref().map(|c| side(&c.result.base)),
                "stressed": row.economics.as_ref().map(|c| side(&c.result.stressed)),
            })).collect::<Vec<_>>(),
        })
    }

    fn view(&self, id: Option<&str>, snapshot: &ParamSnapshot) -> Value {
        let all = lines(&Breakdown {
            as_of: snapshot.as_of(),
            lines: self.breakdown(),
        });
        let pick = |prefix: &str| -> Vec<LineView> {
            all.iter()
                .filter(|line| line.item.starts_with(prefix))
                .cloned()
                .collect()
        };
        let shocks: Vec<Figure> = self
            .shocks
            .iter()
            .map(|Shock { code, label, value }| {
                let key = format!("scenario.shock.{code}");
                match value {
                    Ok((value, unit, _)) => {
                        let lines = pick(&format!("冲击：{label}"));
                        Figure::ready(key, *label, d(*value), *unit, from_calculation(id, lines))
                    }
                    Err(error) => Figure::failed(key, *label, error),
                }
            })
            .collect();
        let rows: Vec<Value> = self
            .rows
            .iter()
            .map(|row| {
                let key = format!("scenario.{}", row.code);
                // `own` 是敏感性测试明细里这一侧各行的开头。
                let side = |name: &str, own: &str, economics: &UnitEconomics| -> Vec<Figure> {
                    let mut detail = pick(&format!("{}/{own}", row.label));
                    detail.extend(pick("财务假设："));
                    economics_values(economics)
                        .map(|(field, label, value, unit)| {
                            let source = from_calculation(id, detail.clone());
                            let key = format!("{key}.{name}.{field}");
                            let figure = Figure::ready(key, label, value, unit, source);
                            if field == "monthlyProfit" {
                                figure.estimated()
                            } else {
                                figure
                            }
                        })
                        .collect()
                };
                let result = row.economics.as_ref().map(|c| &c.result);
                json!({
                    "code": row.code,
                    "label": row.label,
                    "units": Figure::ready(
                        format!("{key}.units"), "月销量", d(row.units), "件",
                        json!({ "kind": "rule", "rule": "market" }),
                    ).estimated(),
                    "base": result.map(|r| side("base", "基准", &r.base)).unwrap_or_default(),
                    "stressed": result.map(|r| side("stressed", "压力", &r.stressed)).unwrap_or_default(),
                })
            })
            .collect();
        json!({ "calculationId": id, "reason": self.reason, "shocks": shocks, "rows": rows })
    }
}

fn economics_values(
    economics: &UnitEconomics,
) -> impl Iterator<Item = (&'static str, &'static str, String, &'static str)> {
    [
        (
            "unitProfit",
            "单件利润",
            d(economics.unit_profit.amount),
            "USD",
        ),
        ("netMargin", "净利率", d(economics.net_margin), "比例"),
        (
            "monthlyProfit",
            "月利润",
            d(economics.monthly_profit.amount),
            "USD",
        ),
    ]
    .into_iter()
}

fn assumption_error(error: CoreError) -> String {
    match &error {
        CoreError::MissingParam { key, .. }
        | CoreError::ExpiredParam { key, .. }
        | CoreError::NotYetEffective { key, .. }
            if key.table == "selection.microPlan" =>
        {
            format!("待确认财务假设：{error}")
        }
        _ => error.to_string(),
    }
}

struct Sample {
    evidence_id: Option<String>,
    reason: Option<String>,
    rows: Vec<SampleRow>,
}

impl Sample {
    fn read(tx: &Transaction<'_>, task: &Task, row: &ShortlistRow) -> Self {
        let found = row
            .metrics
            .get(shortlist::metric::RANK5_MONTHLY_UNITS)
            .and_then(|metric| metric.evidence_id.as_deref())
            .and_then(|id| tools::verified(tx, &task.id, id).ok())
            .and_then(|evidence| Some((market_rows(&evidence, &task.input)?, evidence.id)));
        match found {
            Some((rows, id)) => Self {
                evidence_id: Some(id),
                reason: None,
                rows,
            },
            None => Self {
                evidence_id: None,
                reason: Some("还没有这个精准类目的完整 Top100 样本。".into()),
                rows: Vec::new(),
            },
        }
    }

    fn prices(&self) -> Vec<Figure> {
        let mut prices: Vec<Decimal> = self.rows.iter().filter_map(|row| row.price).collect();
        prices.sort_unstable();
        let labels = [
            ("min", "最低售价"),
            ("median", "售价中位数"),
            ("max", "最高售价"),
        ];
        let key = |code: &str| format!("sample.prices.{code}");
        let (Some(id), Some(&min), Some(&max)) = (&self.evidence_id, prices.first(), prices.last())
        else {
            let reason = self.reason.as_deref().unwrap_or("样本没有美元售价。");
            return labels
                .into_iter()
                .map(|(code, label)| Figure::missing(key(code), format!("Top100 {label}"), reason))
                .collect();
        };
        let middle = prices.len() / 2;
        let median = if prices.len().is_multiple_of(2) {
            (prices[middle - 1] + prices[middle]) / Decimal::TWO
        } else {
            prices[middle]
        };
        // 样本里有商品没标价时写明实际参与的数量。
        let scope = if prices.len() == self.rows.len() {
            "Top100".to_string()
        } else {
            format!("Top100 中 {} 个有售价商品的", prices.len())
        };
        labels
            .into_iter()
            .zip([min, median, max])
            .map(|((code, label), value)| {
                Figure::ready(
                    key(code),
                    format!("{scope} {label}"),
                    d(value),
                    "USD",
                    from_evidence(id),
                )
            })
            .collect()
    }

    fn view(&self, template: &Result<Template, String>) -> Value {
        let competitors: Vec<Value> = match (template, &self.evidence_id) {
            (Ok(template), Some(id)) => template
                .sample_ranks
                .iter()
                .filter_map(|(tier, rank)| {
                    let row = self.rows.get(rank.checked_sub(1)?)?;
                    let key = |field: &str| format!("sample.{rank}.{field}");
                    let price = match row.price {
                        Some(price) => {
                            Figure::ready(key("price"), "售价", d(price), "USD", from_evidence(id))
                        }
                        None => Figure::missing(key("price"), "售价", "样本没有美元售价。"),
                    };
                    Some(json!({
                        "asin": row.asin,
                        "title": row.title.as_deref().unwrap_or(&row.asin),
                        "rank": rank,
                        "tier": tier,
                        "price": price,
                        "monthlySales": Figure::ready(
                            key("monthlySales"), "近 30 天销量", row.monthly_sales.to_string(),
                            "件", from_evidence(id),
                        ).estimated(),
                    }))
                })
                .collect(),
            _ => Vec::new(),
        };
        let reason = template.as_ref().err().or(self.reason.as_ref());
        json!({
            "evidenceId": self.evidence_id,
            "reason": reason,
            "prices": self.prices(),
            "competitors": competitors,
        })
    }
}

/// 成本格的字段，依次为代码、名称和成本引擎明细里对应的公式开头。
pub(super) const COST_FIELDS: [(&str, &str, &str); 17] = [
    ("freight", "单件头程", "单件头程 ="),
    ("transitDays", "时效", "到仓日 "),
    ("arrivalOn", "到仓日", "到仓日 "),
    ("duty", "关税", "关税 ="),
    ("landed", "到岸成本", "到岸成本 ="),
    ("fulfillment", "FBA 配送费", "FBA 配送费 ="),
    ("commission", "佣金", "佣金 ="),
    ("breakEven", "盈亏平衡点", "盈亏平衡点 ="),
    ("grossProfit", "毛利", "毛利 ="),
    ("grossMargin", "毛利率", "毛利率 ="),
    ("roi", "ROI", "ROI ="),
    ("storage", "单件在库仓储费", "单件在库成本 ="),
    ("placement", "入库配置费", "单件入库配置费 ="),
    ("capitalCost", "资金占用成本", "资金占用成本 ="),
    ("complete", "单件完整成本", "单件完整成本 ="),
    ("cashTied", "压款", "压款 ="),
    ("purchaseCeiling", "采购价上限", "采购价上限 ="),
];

fn cost_value(cost: &Cost, field: &str) -> (String, String) {
    let money = |money: Money| (d(money.amount), money.currency.to_string());
    let ratio = |value: Decimal| (d(value), "比例".to_string());
    match field {
        "freight" => money(cost.freight.per_unit),
        "transitDays" => (cost.freight.transit_days.to_string(), "天".into()),
        "arrivalOn" => (cost.freight.arrival_on.to_string(), String::new()),
        "duty" => money(cost.duty),
        "landed" => money(cost.landed),
        "fulfillment" => money(cost.fulfillment),
        "commission" => money(cost.commission),
        "breakEven" => money(cost.break_even),
        "grossProfit" => money(cost.gross_profit),
        "grossMargin" => ratio(cost.gross_margin),
        "roi" => ratio(cost.roi),
        "storage" => money(cost.storage),
        "placement" => money(cost.placement),
        "capitalCost" => money(cost.capital_cost),
        "complete" => money(cost.complete),
        "cashTied" => money(cost.cash_tied),
        _ => money(cost.purchase_ceiling),
    }
}

/// 成本引擎按「渠道/时段/公式」标注时段专属明细，其余是各格共用的。
fn cell_lines(all: &[LineView], prefixes: &[String], own: &str) -> Vec<LineView> {
    all.iter()
        .filter(|line| {
            line.item.starts_with(own) || !prefixes.iter().any(|p| line.item.starts_with(p))
        })
        .cloned()
        .collect()
}

/// 一版报告的全部内容。计算记录的编号在落库后才有，由 [`Self::content`] 填入。
pub(super) struct Draft<'a> {
    board: &'a Board,
    options: &'a ReportOptions,
    row: &'a ShortlistRow,
    drafts: BTreeMap<String, Suggestion>,
    checks: Vec<Check>,
    trial: Result<Trial, &'static str>,
    scenarios: Scenarios,
    sample: Sample,
}

impl<'a> Draft<'a> {
    pub(super) fn prepare(
        tx: &Transaction<'_>,
        board: &'a Board,
        candidate_id: &str,
        round: i64,
        options: &'a ReportOptions,
    ) -> Result<Self, String> {
        let row = board
            .view
            .rows
            .iter()
            .find(|row| row.id == candidate_id)
            .ok_or("找不到该候选产品。")?;
        let daily_sales = options
            .daily_sales
            .as_deref()
            .and_then(|text| Decimal::from_str_exact(text).ok());
        let trial = match tools::cost::estimate_with(tx, candidate_id, &board.snapshot, daily_sales)
        {
            Ok(trial) => Ok(trial),
            Err(error) if error.code == "storage_unavailable" => return Err(error.message.into()),
            Err(error) => Err(error.message),
        };
        let scenarios = Scenarios::read(row, &board.snapshot, planned(row, &trial));
        let drafts = tools::report::drafts(tx, &board.task.id, candidate_id, round)
            .map_err(|error| error.message.to_string())?;
        Ok(Self {
            board,
            options,
            row,
            checks: checks(row, &drafts),
            drafts,
            sample: Sample::read(tx, &board.task, row),
            scenarios,
            trial,
        })
    }

    pub(super) fn options(&self) -> &ReportOptions {
        self.options
    }

    /// 人选的渠道必须在该产品已确认的方案里。
    pub(super) fn channel_known(&self) -> bool {
        match (&self.options.channel, &self.trial) {
            (Some(channel), Ok(trial)) => trial.cost_input.channels.contains(channel),
            _ => true,
        }
    }

    /// 成本表和三档情景各存一条计算记录，供数字回溯；已有相同的记录就直接引用。
    pub(super) fn record(
        &self,
        tx: &Transaction<'_>,
        actor: &Actor,
    ) -> Result<(Option<String>, Option<String>), String> {
        let cost = match &self.trial {
            Ok(trial) => Some(
                trial
                    .save_once(tx, actor)
                    .map_err(|error| error.message.to_string())?,
            ),
            Err(_) => None,
        };
        let breakdown = self.scenarios.breakdown();
        if breakdown.is_empty() {
            return Ok((cost, None));
        }
        let basis = self.scenarios.basis.as_ref().map(|input| {
            json!({
                "price": d(input.price.amount),
                "referralRate": d(input.referral_rate),
                "fbaFee": d(input.fba_fee.amount),
                "adCostPerUnit": d(input.ad_cost_per_unit.amount),
                "returnRate": d(input.return_rate),
                "lossPerReturn": d(input.loss_per_return.amount),
                "otherCostPerUnit": d(input.other_cost_per_unit.amount),
                "purchaseCostCny": d(input.purchase_cost.amount),
                "firstLegCostCny": d(input.first_leg_cost.amount),
            })
        });
        let scenarios = params::record_once_in(
            tx,
            actor,
            &self.board.task.id,
            "selection.scenarios",
            &json!({
                "candidateId": self.row.id,
                "shipOn": self.options.ship_on.to_string(),
                "channel": self.row.cost.channel,
                "dailySales": self.row.cost.daily_sales,
                "costCalculationId": cost,
                "unitEconomics": basis,
            }),
            &Calculation {
                result: self.scenarios.output(),
                breakdown: Breakdown {
                    as_of: self.board.snapshot.as_of(),
                    lines: breakdown,
                },
            },
        )?;
        Ok((cost, Some(scenarios)))
    }

    /// 内容摘要。值、状态、参数版本或草稿变化才算新版，记录编号和时间不算。
    pub(super) fn hash(&self) -> String {
        review_key(comparable(&self.content(None, None), false))
    }

    pub(super) fn content(&self, cost_id: Option<&str>, scenario_id: Option<&str>) -> Value {
        let row = self.row;
        let cost = self.cost(cost_id);
        let sections: Vec<Value> = SECTIONS
            .into_iter()
            .map(|(code, title)| {
                let figures = self.figures(code, cost_id);
                let notes = figures.iter().flat_map(|figure| &figure.notes);
                let notices: Vec<&str> = notices(code)
                    .iter()
                    .copied()
                    .chain(notes.map(String::as_str))
                    .collect();
                json!({
                    "code": code,
                    "title": title,
                    "analysis": self.drafts.get(code).map(analysis),
                    "figures": figures,
                    "notices": notices,
                })
            })
            .collect();
        json!({
            "templateVersion": TEMPLATE_VERSION,
            "candidate": {
                "asin": row.asin,
                "marketplace": row.marketplace,
                "title": row.product.title_zh.as_deref().unwrap_or(&row.title),
            },
            "product": {
                "titleZh": row.product.title_zh,
                "titleEn": row.product.title_en,
                "category": row.product.category,
                "notes": row.product.notes,
                "offerUrl": row.product.offer_url,
            },
            "shipOn": self.options.ship_on.to_string(),
            "channel": row.cost.channel,
            "dailySales": row.cost.daily_sales,
            "peakStartOn": self.options.peak_start_on.map(|day| day.to_string()),
            "plannedSeason": self.season().map(season_code),
            "sections": sections,
            "checks": self.checks,
            "risks": row.risks,
            "cost": cost,
            "scenarios": self.scenarios.view(scenario_id, &self.board.snapshot),
            "sample": self.sample.view(&self.board.template),
            "rules": row.rules,
            "metrics": row.metrics,
            "gates": self.gates(),
        })
    }

    fn season(&self) -> Option<&Season> {
        self.trial
            .as_ref()
            .ok()
            .map(|trial| &trial.matrix.planned_season)
    }

    fn cost(&self, id: Option<&str>) -> Value {
        let trial = match &self.trial {
            Ok(trial) => trial,
            Err(reason) => {
                return json!({ "calculationId": null, "reason": reason, "warnings": [], "rows": [] })
            }
        };
        let all = lines(&trial.calculation.breakdown);
        let prefixes: Vec<String> = trial
            .matrix
            .rows
            .iter()
            .flat_map(|row| ["off_peak", "peak"].map(|s| format!("{}/{s}/", row.channel)))
            .collect();
        let cell = |channel: &str, season: &str, prefix: &str, cost: &Result<Cost, CoreError>| {
            let cost = match cost {
                Ok(cost) => cost,
                Err(error) => {
                    return json!({ "error": error.to_string(), "figures": [], "lines": [] })
                }
            };
            let figures: Vec<Figure> = COST_FIELDS
                .into_iter()
                .map(|(field, label, _)| {
                    let (value, unit) = cost_value(cost, field);
                    let key = format!("cost.{channel}.{season}.{field}");
                    Figure::ready(key, label, value, unit, from_calculation(id, Vec::new()))
                })
                .collect();
            json!({
                "error": null,
                "figures": figures,
                "lines": cell_lines(&all, &prefixes, &format!("{channel}/{prefix}/")),
            })
        };
        let rows: Vec<Value> = trial
            .matrix
            .rows
            .iter()
            .map(|row| {
                json!({
                    "channel": row.channel,
                    "offPeak": cell(&row.channel, "offPeak", "off_peak", &row.off_peak),
                    "peak": cell(&row.channel, "peak", "peak", &row.peak),
                })
            })
            .collect();
        json!({
            "calculationId": id,
            "reason": null,
            "warnings": trial.matrix.warnings,
            "rows": rows,
        })
    }

    fn figures(&self, section: &str, cost_id: Option<&str>) -> Vec<Figure> {
        match section {
            "product" => {
                let mut figures: Vec<Figure> = [
                    ("price", "售价", false),
                    ("purchase_price", "1688 采购价", false),
                    ("weight", "重量", false),
                    ("length", "长", false),
                    ("width", "宽", false),
                    ("height", "高", false),
                    ("monthly_units", "近 30 天销量", true),
                ]
                .into_iter()
                .map(|(name, label, estimated)| self.metric(section, name, label, estimated))
                .collect();
                // 只有畅销变体口径时单独标明，不当作整个商品的销量。
                if self
                    .row
                    .metrics
                    .contains_key("representative_monthly_units")
                {
                    let name = "representative_monthly_units";
                    figures.push(self.metric(section, name, "近 30 天销量（畅销变体）", true));
                }
                figures.push(self.metric(section, "bsr", "BSR 排名", false));
                figures
            }
            "cost" => vec![Figure::missing(
                "cost.searchPriceRange",
                "搜索结果前几页的售价区间",
                NO_KEYWORDS,
            )],
            "competition" => self.competition(),
            "lifecycle" => self.lifecycle(cost_id),
            "reviews" => vec![self.metric(section, "rating", "评分", false)],
            _ => Vec::new(),
        }
    }

    fn metric(&self, section: &str, name: &str, label: &str, estimated: bool) -> Figure {
        let key = format!("{section}.{name}");
        match self.row.metrics.get(name) {
            Some(metric) => {
                let Metric { value, unit, .. } = metric;
                let source = json!({ "kind": "metric", "metric": metric });
                let figure = Figure::ready(key, label, value, unit, source);
                if estimated {
                    figure.estimated()
                } else {
                    figure
                }
            }
            None => Figure::missing(key, label, NO_SOURCE),
        }
    }

    fn rule(
        &self,
        key: &str,
        label: &str,
        rule: &str,
        unit: &str,
        read: impl Fn(&Value) -> Option<String>,
    ) -> Figure {
        let cell = self.row.rules.get(rule);
        let key = format!("competition.{key}");
        match read(&cell.details) {
            Some(value) => Figure::ready(
                key,
                label,
                value,
                unit,
                json!({ "kind": "rule", "rule": rule }),
            ),
            None => Figure {
                state: match cell.status {
                    state @ ("missing" | "unavailable") => state,
                    _ => "error",
                },
                ..Figure::missing(key, label, rule_reason(cell))
            },
        }
    }

    fn competition(&self) -> Vec<Figure> {
        let text = |value: &Value| value.as_str().map(String::from);
        let share = |key: &str, label: &str, scope: &'static str| {
            self.rule(key, label, "concentration", "比例", move |v| {
                v[scope]["ratio"].as_str().map(String::from)
            })
            .estimated()
        };
        let missing = |key: &str, label: &str| {
            Figure::missing(format!("competition.{key}"), label, NO_KEYWORDS)
        };
        vec![
            self.rule("top100Units", "Top100 月销量", "market", "件", |v| {
                text(&v["top100Units"])
            })
            .estimated(),
            self.rule("tier", "市场分层", "market", "", |v| {
                Some(
                    match v["tier"].as_str()? {
                        "midLarge" => "中大市场",
                        "small" => "小市场",
                        _ => "微小市场",
                    }
                    .into(),
                )
            })
            .estimated(),
            self.rule(
                "targetUnits",
                "进入 Top5 的目标月销量",
                "market",
                "件",
                |v| text(&v["targetUnits"]),
            )
            .estimated(),
            share("listingShare", "垄断系数（Listing）", "listing"),
            share("brandShare", "垄断系数（品牌）", "brand"),
            share("sellerShare", "垄断系数（卖家）", "seller"),
            self.metric("competition", "core_keyword_cpc", "核心词建议竞价", false),
            self.rule("cpcMultiple", "CPC × 倍数", "cpc", "USD", |v| {
                text(&v["cpcMultiple"])
            }),
            self.rule(
                "retailInTop5",
                "Top5 里的亚马逊自营",
                "amazonRetail",
                "个",
                |v| text(&v["retailInTop5"]),
            ),
            self.rule(
                "vcInHead",
                "头部的 VC 账号",
                "amazonRetail",
                "个",
                |v| text(&v["vcInHead"]),
            ),
            Figure::missing("competition.retailShare", "自营份额", NO_SELLERS),
            missing("searchVolume", "核心词月搜索量"),
            missing("keywordConcentration", "关键词集中度"),
            missing("searchResults", "搜索结果数"),
        ]
    }

    /// 各渠道按计划发货时段的时效；填了旺季开始日期时倒推最晚发货日。
    fn lifecycle(&self, cost_id: Option<&str>) -> Vec<Figure> {
        let mut figures = vec![Figure::missing(
            "lifecycle.type",
            "生命周期类型",
            "搜索趋势数据还没有接入，类型见分析文字。",
        )];
        let trial = match &self.trial {
            Ok(trial) => trial,
            Err(reason) => {
                // 与成本表同一原因，写法也一致。
                figures.push(Figure {
                    state: "unavailable",
                    ..Figure::missing("lifecycle.transitDays", "渠道时效", *reason)
                });
                return figures;
            }
        };
        let all = lines(&trial.calculation.breakdown);
        for row in &trial.matrix.rows {
            let channel = &row.channel;
            let (cost, prefix) = match trial.matrix.planned_season {
                Season::OffPeak => (&row.off_peak, "off_peak"),
                Season::Peak => (&row.peak, "peak"),
            };
            let key = |field: &str| format!("lifecycle.{channel}.{field}");
            match cost {
                Ok(cost) => {
                    let formula = format!("{channel}/{prefix}/到仓日 ");
                    let detail: Vec<LineView> = all
                        .iter()
                        .filter(|line| line.item.starts_with(&formula))
                        .cloned()
                        .collect();
                    for (field, label) in [("transitDays", "时效"), ("arrivalOn", "到仓日")] {
                        let (value, unit) = cost_value(cost, field);
                        figures.push(Figure::ready(
                            key(field),
                            format!("{channel} {label}"),
                            value,
                            unit,
                            from_calculation(cost_id, detail.clone()),
                        ));
                    }
                }
                Err(error) => figures.push(Figure::failed(
                    key("transitDays"),
                    format!("{channel} 时效"),
                    error,
                )),
            }
            let Some(start) = self.options.peak_start_on else {
                continue;
            };
            let label = format!("{channel} 最晚发货日");
            figures.push(match self.board.latest_ship(channel, start) {
                Ok(LatestShip { day, basis, notes }) => {
                    let basis = lines(&Breakdown {
                        as_of: self.board.snapshot.as_of(),
                        lines: basis,
                    });
                    let source = from_calculation(cost_id, basis);
                    Figure {
                        notes: notes
                            .iter()
                            .map(|note| format!("{label}：{note}。"))
                            .collect(),
                        ..Figure::ready(key("latestShipOn"), label, day.to_string(), "", source)
                    }
                }
                Err(reason) => Figure::missing(key("latestShipOn"), label, reason),
            });
        }
        if self.options.peak_start_on.is_none() {
            figures.push(Figure::missing(
                "lifecycle.latestShipOn",
                "最晚发货日",
                "未设置旺季开始日期。",
            ));
        }
        figures
    }

    /// G1–G7。G8 取该版评分，G9 固定未开始，读取时再补上。
    fn gates(&self) -> Vec<GateView> {
        let row = self.row;
        let rules = &row.rules;
        let mut market = GateView::new("G1", "市场与站点", &["market"]);
        if row.marketplace != "US" {
            market.add("exclude", "只支持美国站。");
        }
        market.add_rule("market", &rules.market);

        let mut category = GateView::new("G2", "场景与类目", &["risk"]);
        if row
            .product
            .category
            .as_deref()
            .unwrap_or("")
            .trim()
            .is_empty()
        {
            category.add("pending", "缺少类目。");
        }
        let mut access = GateView::new("G6", "准入与实现", &["risk"]);
        split_risks(row, &mut category, &mut access);

        let mut demand = GateView::new("G3", "需求与关键词", &["cpc"]);
        demand.add_rule("cpc", &rules.cpc);

        let mut competitors = GateView::new("G4", "竞品", &["concentration", "amazonRetail"]);
        competitors.add_rule("concentration", &rules.concentration);
        competitors.add_rule("amazonRetail", &rules.amazon_retail);

        let mut product = GateView::new("G5", "产品定义", &[]);
        for code in CHECK_CODES {
            match self.checks.iter().find(|check| check.code == code) {
                None => product.add("pending", format!("{}：还没有判断。", check_label(code))),
                Some(check) if !check.passed => {
                    product.add(
                        "review",
                        format!("{}：未通过，{}", check_label(code), check.reason),
                    );
                }
                Some(_) => {}
            }
        }
        product.add("pass", "未记录首发 SKU 方案，须人工核对。");

        let mut economics = GateView::new("G7", "经济性", &["finance"]);
        economics.add_rule("finance", &rules.finance);
        if let Err(reason) = planned(row, &self.trial) {
            economics.add("pending", reason);
        }
        match (
            &self.scenarios.target_stressed_profit(),
            &self.scenarios.reason,
        ) {
            (Some(profit), _) if *profit <= Decimal::ZERO => {
                economics.add("review", "七项压力同时发生时，目标情景的单件利润不为正。")
            }
            (Some(_), _) => {}
            (None, reason) => economics.add(
                "pending",
                reason
                    .as_deref()
                    .unwrap_or("还没有目标情景的压力测试结果。"),
            ),
        }
        vec![
            market,
            category,
            demand,
            competitors,
            product,
            access,
            economics,
        ]
    }
}

/// 计划渠道在计划发货时段的成本。
fn planned<'t>(
    row: &ShortlistRow,
    trial: &'t Result<Trial, &'static str>,
) -> Result<(&'t Trial, &'t Cost), String> {
    let trial = trial.as_ref().map_err(|reason| (*reason).to_string())?;
    let channel = row.cost.channel.as_deref().unwrap_or_default();
    let cell = trial
        .matrix
        .rows
        .iter()
        .find(|cell| cell.channel == channel)
        .ok_or("该产品的已确认方案不含所选渠道。")?;
    let cost = match trial.matrix.planned_season {
        Season::OffPeak => &cell.off_peak,
        Season::Peak => &cell.peak,
    };
    match cost {
        Ok(cost) => Ok((trial, cost)),
        Err(error) => Err(format!("计划发货时段的成本不可用：{error}")),
    }
}

/// P0/P1 归类目门禁，P2、未分级和历史待判定的归准入门禁；P3 只作记录。
fn split_risks(row: &ShortlistRow, category: &mut GateView, access: &mut GateView) {
    let cell = &row.rules.risk;
    if matches!(cell.status, "missing" | "error" | "unavailable") {
        category.add_rule("risk", cell);
        access.add_rule("risk", cell);
        return;
    }
    if let Some(released) = &cell.override_ {
        category.add(
            "pass",
            if released.stale {
                "风险分级：原放行已失效，须重新核对。".to_string()
            } else {
                format!("风险分级：已放行，{}", released.reason)
            },
        );
    }
    for risk in &row.risks {
        let hard = matches!(risk.level, Some("P0" | "P1"));
        let gate = if hard { &mut *category } else { &mut *access };
        match risk.status.unwrap_or("pending") {
            "pass" => {}
            status => gate.add(
                status,
                format!("{} {}", risk.level.unwrap_or("未分级"), risk.label),
            ),
        }
    }
    // 历史判定单没有对应的风险行，只体现在整条门槛的结论里。
    for reason in cell.reasons.iter().filter(|r| r.starts_with("历史 P2")) {
        let status = if reason.starts_with("历史 P2 已排除") {
            "exclude"
        } else {
            "pending"
        };
        access.add(status, reason);
    }
}

pub(super) fn check_label(code: &str) -> &'static str {
    match code {
        "essential" => "刚需",
        "lowPrice" => "低价",
        "niche" => "偏冷门",
        "lightSmall" => "轻小",
        "singleFunction" => "功能单一",
        _ => "有想象空间",
    }
}

fn season_code(season: &Season) -> &'static str {
    match season {
        Season::OffPeak => "offPeak",
        Season::Peak => "peak",
    }
}

/// 人修改过的草稿以修改后的为准，没有改到的字段沿用原稿。
fn draft_field<'a>(draft: &'a Suggestion, name: &str) -> &'a Value {
    draft
        .final_params
        .as_ref()
        .map(|params| &params[name])
        .filter(|value| !value.is_null())
        .unwrap_or(&draft.params[name])
}

/// 六项判断以本轮产品段落里写的为准，没有这一段时用简化表的。
fn checks(row: &ShortlistRow, drafts: &BTreeMap<String, Suggestion>) -> Vec<Check> {
    let Some(draft) = drafts.get("product") else {
        return row.checks.clone();
    };
    let submitted = draft_field(draft, "checks");
    CHECK_CODES
        .into_iter()
        .filter_map(|code| {
            Some(Check {
                id: draft.id.clone(),
                code: code.into(),
                passed: submitted[code]["passed"].as_bool()?,
                reason: submitted[code]["reason"].as_str()?.into(),
                version: draft.version,
                updated_by: draft.updated_by.clone(),
                updated_at: draft.updated_at.clone(),
            })
        })
        .collect()
}

fn analysis(draft: &Suggestion) -> Value {
    json!({
        "text": draft_field(draft, "analysis").as_str().unwrap_or_default(),
        "draftId": draft.id,
        "updatedBy": draft.updated_by,
        "updatedAt": draft.updated_at,
        "evidenceIds": draft.basis.evidence,
        "calculationIds": draft.basis.calculations,
    })
}

fn notices(section: &str) -> &'static [&'static str] {
    match section {
        "cost" => &[
            "毛利率按（售价 − 盈亏平衡点）÷ 售价计算；情景里的净利率另计广告、退货、仓储和资金占用。两种口径的门槛还没有统一。",
            "推荐的分批发货方式和按分批方案算的单件完整成本取自首批备货方案。",
        ],
        "ip" => &["第一期须人工查询 USPTO 商标与专利。"],
        _ => &[],
    }
}

/// 去掉记录编号、证据编号、时间等不影响结论的字段；参数引用保留编号和版本。
fn comparable(value: &Value, in_params: bool) -> Value {
    match value {
        Value::Object(fields) => fields
            .iter()
            .filter(|(key, _)| match key.as_str() {
                "calculationId" | "calculationIds" | "evidenceId" | "evidenceIds"
                | "suggestionId" | "updatedAt" | "updatedBy" | "reviewKey" | "released" => false,
                "id" | "version" => in_params,
                _ => true,
            })
            .map(|(key, value)| (key.clone(), comparable(value, key == "params")))
            .collect(),
        Value::Array(items) => items
            .iter()
            .map(|item| comparable(item, in_params))
            .collect(),
        other => other.clone(),
    }
}

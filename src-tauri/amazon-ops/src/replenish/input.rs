//! 方案的输入。证据、参数和人工填写的值各自记下出处；缺口一次列全，方便人补齐。

use std::collections::{BTreeMap, BTreeSet};

use amazon_core::cost::{CostInput, Season};
use amazon_core::replenish::{
    earliest_dispatch, ramp_sales, FirstBatchInput, SalesPhase, SeasonFrom, SeasonSpan,
    REPLENISH_RULE_TABLE,
};
use amazon_core::selection::{market_tier, MarketInput, SCREEN_RULE_TABLE};
use amazon_core::{
    BreakdownLine, CoreError, Currency, Money, ParamKey, ParamRecord, ParamRef, ParamSnapshot,
};
use chrono::NaiveDate;
use rusqlite::Connection;
use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::view::{season_text, text, Origin, PlanInput, SeasonView};
use super::{core_error, storage, Candidate, Error, Result};
use crate::shortlist::{self, metric, ParamRefView};
use crate::tools::cost::{cost_metric, plan_for, COST_METRICS};
use crate::tools::{for_candidate, verified, Metric};

/// 目标月销量折成日销的天数。
const MONTH_DAYS: u32 = 30;
const MAX_UNITS: u32 = 9_999_999;
const MAX_PHASES: usize = 20;
/// 只模拟两年，再晚的分段没有意义。
const LAST_DAY: u32 = 729;

/// 可以人工调整的项。留空时由平台按证据和参数取值。
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Options {
    /// 下单件数，1–9999999，按整箱向上取整，不能低于起订量。留空按预测销量计算。
    pub order_units: Option<u32>,
    /// 生产天数，0–365。
    pub production_days: Option<u32>,
    /// 起订量，1–9999999。留空取 1688 证据里的起订量。
    pub minimum_order: Option<u32>,
    /// 定金比例，0–1 的十进制文本，最多四位小数。
    pub deposit_share: Option<String>,
    /// 单件广告费，美元，十进制文本，最多四位小数。
    pub ad_cost_usd: Option<String>,
    /// 正常销量按上架后天数分段的日销，1–20 段。留空按市场证据推算。
    pub sales: Option<Vec<Phase>>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Phase {
    /// 从上架后第几天起，第一段为 0，之后递增，不超过 729。
    pub from_day: u32,
    /// 每天卖出的件数，大于 0 的十进制文本，整数最多六位，小数最多三位。
    pub daily_units: String,
}

/// 通过校验的文本数字。
struct Checked {
    deposit_share: Option<Decimal>,
    ad_cost: Option<Decimal>,
    sales: Option<Vec<SalesPhase>>,
}

/// 只收普通小数写法，整数和小数位数有上限。
fn decimal(value: &str, whole: usize, scale: usize) -> Option<Decimal> {
    let (int, fraction) = value.split_once('.').unwrap_or((value, "0"));
    let digits = |part: &str, max| {
        (1..=max).contains(&part.len()) && part.bytes().all(|c| c.is_ascii_digit())
    };
    if !digits(int, whole) || !digits(fraction, scale) {
        return None;
    }
    Decimal::from_str_exact(value).ok()
}

impl Options {
    fn check(&self) -> Result<Checked> {
        let invalid = |message: &str| Error::new("first_batch_invalid", message);
        let units = [self.order_units, self.minimum_order];
        if units
            .into_iter()
            .flatten()
            .any(|n| !(1..=MAX_UNITS).contains(&n))
        {
            return Err(invalid("下单件数和起订量应为 1–9999999 的整数。"));
        }
        if self.production_days.is_some_and(|days| days > 365) {
            return Err(invalid("生产天数应为 0–365 的整数。"));
        }
        let deposit_share = self
            .deposit_share
            .as_deref()
            .map(|value| {
                decimal(value, 1, 4)
                    .filter(|share| *share <= Decimal::ONE)
                    .ok_or_else(|| invalid("定金比例应为 0–1 的小数，最多四位小数。"))
            })
            .transpose()?;
        let ad_cost = self
            .ad_cost_usd
            .as_deref()
            .map(|value| {
                decimal(value, 6, 4)
                    .ok_or_else(|| invalid("单件广告费应为不小于 0 的美元金额，最多四位小数。"))
            })
            .transpose()?;
        let sales = self
            .sales
            .as_ref()
            .map(|phases| {
                if !(1..=MAX_PHASES).contains(&phases.len()) {
                    return Err(invalid("日销应分为 1–20 段。"));
                }
                if phases[0].from_day != 0
                    || phases.windows(2).any(|w| w[0].from_day >= w[1].from_day)
                    || phases.iter().any(|phase| phase.from_day > LAST_DAY)
                {
                    return Err(invalid(
                        "日销从上架当天（第 0 天）起分段，之后的起始天数要递增且不超过 729。",
                    ));
                }
                phases
                    .iter()
                    .map(|phase| {
                        decimal(&phase.daily_units, 6, 3)
                            .filter(|units| *units > Decimal::ZERO)
                            .map(|daily_units| SalesPhase {
                                from_day: phase.from_day,
                                daily_units,
                            })
                            .ok_or_else(|| {
                                invalid("每段日销应大于 0，整数最多六位，小数最多三位。")
                            })
                    })
                    .collect::<Result<Vec<_>>>()
            })
            .transpose()?;
        Ok(Checked {
            deposit_share,
            ad_cost,
            sales,
        })
    }
}

/// 一处缺口。代码供 Agent 判断去哪里补，文字给人看。
#[derive(Debug, Clone)]
pub(super) struct Gap {
    pub code: &'static str,
    pub message: String,
}

/// 写进计算记录的输入。`metrics` 与成本试算同形，报告引用时按它核对证据。
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Record {
    pub candidate_id: String,
    pub order_on: String,
    pub options: Options,
    pub metrics: Vec<Value>,
    pub inputs: Vec<PlanInput>,
    pub seasons: Vec<SeasonView>,
    /// 各候选渠道当时有效和之后才生效的报价，淡旺季都算。没有被选中的也记下，之后有增减或
    /// 改动才看得出来。
    pub quotes: Vec<ParamRefView>,
    /// 旧数据的报价有重叠时，按第一次能单独采用的日期核对，保留报价本身的生效日期。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub quote_check_dates: BTreeMap<String, String>,
    /// 完全被另一份报价覆盖的版本没有可用日，但增删它仍会改变可发货日期。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quote_conflicts: Vec<ParamRefView>,
    /// 当时没有可用版本、让某些渠道或拆法算不出来的参数，表名和键。算完才知道，保存时补上。
    #[serde(default)]
    pub missing: Vec<(String, String)>,
    /// 同上，但当时有版本，只是取值无效。
    #[serde(default)]
    pub rejected: Vec<ParamRefView>,
}

impl Record {
    /// 用到的证据指标、参数和候选报价的名称，写法见 [`param_name`]。人工填写的值没有来源，
    /// 不在里面。
    pub fn sources(&self, ordered: &str) -> BTreeSet<String> {
        let metrics = self.metrics.iter().filter_map(|m| m["name"].as_str());
        let params = self.inputs.iter().filter_map(|i| i.reference.as_ref());
        let params = params.chain(&self.quotes);
        metrics
            .map(|name| metric_label(name).into())
            .chain(params.map(|param| param_name(param, ordered)))
            .collect()
    }
}

/// 参数在提示里的写法，与计算引擎报错时一致。下单日之后才生效的报价写上日期，和当时那份分得开；
/// 淡旺季的后续分段另外比较，不用区分。日期都是 YYYY-MM-DD，按文本比先后。
pub(super) fn param_name(param: &ParamRefView, ordered: &str) -> String {
    let (table, key, from) = (&param.table, &param.key, &param.effective_from);
    if table == FREIGHT_QUOTE && from.as_str() > ordered {
        format!("{table}/{key}（{from} 起）")
    } else {
        format!("{table}/{key}")
    }
}

/// 取到的全部输入。
pub(super) struct Inputs {
    pub task_id: String,
    pub snapshot: ParamSnapshot,
    pub core: FirstBatchInput,
    pub record: Record,
    /// 日销推算的明细，接在方案明细后面。
    pub lines: Vec<BreakdownLine>,
}

/// 表单的默认值。推算不出来的留空。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Defaults {
    #[serde(flatten)]
    pub options: Options,
    /// 默认日销的依据，推算不出来时写明原因。
    pub sales_source: String,
}

pub(super) struct Gathered {
    /// 候选现在的全部有效指标，证据校验不通过时为空。
    pub metrics: Vec<Metric>,
    /// 不补就算不了的缺口。
    pub gaps: Vec<Gap>,
    /// 日销推算不出来时，人可以自己填，所以单独放。
    pub sales_gap: Option<Gap>,
    pub defaults: Defaults,
    inputs: Option<Inputs>,
}

impl Gathered {
    pub fn ready(self) -> std::result::Result<Inputs, Vec<Gap>> {
        let gaps: Vec<_> = self.gaps.into_iter().chain(self.sales_gap).collect();
        match self.inputs {
            Some(inputs) if gaps.is_empty() => Ok(inputs),
            _ => Err(gaps),
        }
    }
}

const LABELS: [&str; 6] = [
    "商品重量",
    "商品长度",
    "商品宽度",
    "商品高度",
    "售价",
    "采购价",
];

/// 指标名对应的中文名，用在过期原因里。
pub(super) fn metric_label(name: &str) -> &str {
    match name {
        metric::TOP100_MONTHLY_UNITS => "Top100 月销量",
        metric::RANK5_MONTHLY_UNITS => "第 5 名月销量",
        _ => COST_METRICS
            .iter()
            .zip(LABELS)
            .find(|((key, ..), _)| *key == name)
            .map_or(name, |(_, label)| label),
    }
}

impl PlanInput {
    fn new(label: impl Into<String>, value: Decimal, unit: &str, origin: Origin) -> Self {
        Self {
            label: label.into(),
            value: text(value),
            unit: unit.into(),
            origin,
            reference: None,
            evidence_id: None,
        }
    }

    fn cite(mut self, reference: &ParamRef) -> Self {
        self.reference = Some(reference.into());
        self
    }

    fn evidence(label: &str, value: Decimal, unit: &str, source: &Metric) -> Self {
        Self {
            evidence_id: evidence_id(source).map(Into::into),
            ..Self::new(label, value, unit, Origin::Evidence)
        }
    }

    /// 不是数字的参数，如渠道和淡旺季。
    fn label(label: impl Into<String>, value: impl Into<String>, source: &ParamRef) -> Self {
        let mut input = Self::new(label, Decimal::ZERO, "", Origin::Param).cite(source);
        input.value = value.into();
        input
    }

    fn phase(phase: &SalesPhase, origin: Origin) -> Self {
        let label = format!("上架后第 {} 天起日销", phase.from_day);
        Self::new(label, phase.daily_units, "件/天", origin)
    }
}

fn evidence_id(metric: &Metric) -> Option<&str> {
    metric.data["origin"]["evidenceId"].as_str()
}

/// 带出处的淡旺季分段，以及参数没有覆盖到的第一天。
pub(super) type Seasons = (Vec<(SeasonFrom, ParamRef)>, Option<NaiveDate>);

/// 从 `from` 起的淡旺季分段，由 `cost_rule/season` 各条记录的生效期拼出。
pub(super) fn seasons(records: &[ParamRecord], from: NaiveDate) -> CoreResult<Seasons> {
    let key = ParamKey::new("cost_rule", "season");
    let records: Vec<_> = records.iter().filter(|r| r.key == key).cloned().collect();
    let read = |day: NaiveDate| {
        let snapshot = ParamSnapshot::resolve(&records, day);
        let (value, reference) = snapshot.json(&key)?;
        let season = Season::deserialize(value).map_err(|_| CoreError::InvalidParamValue {
            key: key.clone(),
            reason: "须为 off_peak 或 peak".into(),
        })?;
        Ok::<_, CoreError>((SeasonFrom { from: day, season }, reference))
    };
    let mut segments = vec![read(from)?];
    let changes: BTreeSet<_> = records
        .iter()
        .flat_map(|r| [Some(r.effective_from), r.effective_to])
        .flatten()
        .filter(|day| *day > from)
        .collect();
    for day in changes {
        match read(day) {
            Ok(next) if segments.last().is_some_and(|(_, last)| *last != next.1) => {
                segments.push(next)
            }
            Ok(_) => {}
            Err(_) => return Ok((segments, Some(day))),
        }
    }
    Ok((segments, None))
}

/// 某渠道和淡旺季可以取价或估算的时段，结束日不含当天。
struct QuoteWindow {
    season: Season,
    from: NaiveDate,
    until: Option<NaiveDate>,
    source: ParamRef,
}

#[derive(Default)]
struct Quotes {
    windows: Vec<QuoteWindow>,
    conflicts: Vec<ParamRefView>,
}

impl Quotes {
    /// 各渠道当前和未来的报价。预检查和保存计算依据使用同一份记录。
    fn read(records: &[ParamRecord], channels: &[String], planned: &ParamSnapshot) -> Self {
        let today = planned.as_of();
        let mut windows = Vec::new();
        let mut conflicts = BTreeMap::new();
        for channel in channels {
            for season in [Season::OffPeak, Season::Peak] {
                let key = format!("{channel}/{}", season_text(season).0);
                let key = ParamKey::new(FREIGHT_QUOTE, key);
                let records: Vec<_> = records.iter().filter(|r| r.key == key).cloned().collect();
                // 一份报价结束也可能让另一份报价从冲突中恢复。按起止日期分段，和发货日历一致。
                let days: BTreeSet<_> = records
                    .iter()
                    .flat_map(|r| [Some(r.effective_from), r.effective_to])
                    .flatten()
                    .map(|day| day.max(today))
                    .collect();
                let mut days = days.into_iter().peekable();
                while let Some(from) = days.next() {
                    let on = ParamSnapshot::resolve(&records, from);
                    let source = match on.json(&key) {
                        Ok((_, source)) => source,
                        // 和发货日历一样，只有缺报价才能按下单日估算，冲突不能用估算绕过。
                        Err(
                            CoreError::MissingParam { .. }
                            | CoreError::ExpiredParam { .. }
                            | CoreError::NotYetEffective { .. },
                        ) => {
                            let Ok((_, source)) = planned.json(&key) else {
                                continue;
                            };
                            source
                        }
                        Err(CoreError::ConflictingParams { conflicting, .. }) => {
                            for source in conflicting {
                                conflicts.insert(source.id.clone(), (&source).into());
                            }
                            continue;
                        }
                        Err(_) => continue,
                    };
                    windows.push(QuoteWindow {
                        season,
                        from,
                        until: days.peek().copied(),
                        source,
                    });
                }
            }
        }
        Self {
            windows,
            conflicts: conflicts.into_values().collect(),
        }
    }
}

impl Inputs {
    /// 跨日查看时，已过去的冲突段不再出现在当天的报价里。用原下单日复核，避免误报参数改动。
    pub fn quote_conflicts_changed(&self, saved: &Record, ordered: NaiveDate) -> bool {
        if self.record.quote_conflicts == saved.quote_conflicts {
            return false;
        }
        if ordered == self.snapshot.as_of() {
            return true;
        }
        let planned = ParamSnapshot::resolve(&self.core.quotes, ordered);
        Quotes::read(&self.core.quotes, &self.core.cost.channels, &planned).conflicts
            != saved.quote_conflicts
    }
}

/// 逐项取数，边取边记出处和缺口。
struct Gatherer<'a> {
    conn: &'a Connection,
    candidate: &'a Candidate,
    options: &'a Options,
    snapshot: &'a ParamSnapshot,
    metrics: Vec<Metric>,
    gaps: Vec<Gap>,
    inputs: Vec<PlanInput>,
    used: Vec<Value>,
    lines: Vec<BreakdownLine>,
    defaults: Defaults,
}

type CoreResult<T> = std::result::Result<T, CoreError>;

impl Gatherer<'_> {
    fn gap(&mut self, code: &'static str, message: impl Into<String>) {
        self.gaps.push(Gap {
            code,
            message: message.into(),
        });
    }

    /// 参数缺失、过期或取值有误。
    fn param_gap(&mut self, error: &CoreError) {
        self.gap("rules_unavailable", core_error(error).message);
    }

    fn rule(&self, key: &str) -> CoreResult<(Decimal, ParamRef)> {
        self.snapshot
            .number(&ParamKey::new(REPLENISH_RULE_TABLE, key))
    }

    fn line(&mut self, item: impl Into<String>, value: Decimal, unit: &str, refs: Vec<ParamRef>) {
        self.lines.push(BreakdownLine {
            item: item.into(),
            value,
            unit: unit.into(),
            params: refs,
        });
    }

    /// 重量、尺寸、售价和采购价，缺一项列一项。
    fn goods(&mut self) -> Result<[Decimal; 6]> {
        let mut raw = [Decimal::ZERO; 6];
        self.metrics = match for_candidate(self.conn, &self.candidate.id) {
            Ok(metrics) => metrics,
            Err(error) if error.code == "evidence_missing" => {
                self.gap("evidence_missing", "候选的证据校验未通过，请重新采集");
                return Ok(raw);
            }
            Err(_) => return Err(storage()),
        };
        for ((slot, label), key) in raw.iter_mut().zip(LABELS).zip(COST_METRICS) {
            let Some(m) = cost_metric(&self.metrics, key) else {
                self.gaps.push(Gap {
                    code: "evidence_missing",
                    message: format!("缺少{label}证据"),
                });
                continue;
            };
            *slot = m.value;
            self.used.push(m.data.clone());
            self.inputs
                .push(PlanInput::evidence(label, m.value, &m.unit, m));
        }
        Ok(raw)
    }

    /// 渠道、箱规和店铺口径。
    fn cost_plan(&mut self, raw: [Decimal; 6]) -> Option<(CostInput, ParamRef)> {
        let plan = plan_for(self.snapshot, &self.candidate.asin)
            .and_then(|(plan, source)| Ok((plan.build(self.snapshot.as_of(), raw)?, source)));
        let Ok((cost, source)) = plan else {
            self.gap(
                "cost_plan_unavailable",
                "缺少已生效的成本方案（装箱、渠道和日销），或内容需要负责人核对",
            );
            return None;
        };
        let channels = cost.channels.join("、");
        self.inputs
            .push(PlanInput::label("装箱、渠道和店铺方案", channels, &source));
        // 方案里的箱规、渠道和店铺口径处处用到，明细只引用一次。
        let units = cost.cartons.first().map_or(0, |carton| carton.units);
        let item = "成本方案的标准箱每箱件数";
        self.line(item, units.into(), "件", vec![source.clone()]);
        Some((cost, source))
    }

    /// 淡旺季分段，以及可能发货的时段里至少有一份报价。没有成本方案时不知道有哪些渠道，不查报价。
    fn seasons(
        &mut self,
        records: &[ParamRecord],
        cost: Option<&CostInput>,
        quotes: &[QuoteWindow],
    ) -> Seasons {
        let found = match seasons(records, self.snapshot.as_of()) {
            Ok(found) => found,
            Err(error) => {
                self.param_gap(&error);
                return (Vec::new(), None);
            }
        };
        for (segment, source) in &found.0 {
            let name = season_text(segment.season).1;
            let label = format!("{} 起", segment.from);
            self.inputs.push(PlanInput::label(label, name, source));
        }
        if let Some(cost) = cost {
            // 规则未齐时不排除任何时段，参数缺口另列。每批实际使用的报价由排期核对。
            let earliest = earliest_dispatch(cost, self.snapshot, self.options.production_days)
                .unwrap_or(cost.ship_on);
            let start = found
                .0
                .partition_point(|(s, _)| s.from <= earliest)
                .saturating_sub(1);
            let remaining = &found.0[start..];
            let available = remaining.iter().enumerate().any(|(i, (span, _))| {
                let from = earliest.max(span.from);
                let until = remaining.get(i + 1).map(|(next, _)| next.from);
                // 报价或估算必须与可发货时段重叠，结束日不含当天。
                quotes.iter().any(|quote| {
                    quote.season == span.season
                        && quote.until.is_none_or(|end| from < end)
                        && until.is_none_or(|end| quote.from < end)
                })
            });
            if !available {
                // 下单那天的时段可能有报价，只是用不上，所以写明缺的是另一个时段。
                let today = found.0[0].0.season;
                let name = if remaining.iter().any(|(span, _)| span.season == today) {
                    ""
                } else {
                    season_text(remaining[0].0.season).1
                };
                let message = format!("缺少有效的{name}头程报价（{}）", cost.channels.join("、"));
                self.gap("rate_unavailable", message);
            }
        }
        found
    }

    /// 目标日销：有市场证据时按进入前五的目标月销量，否则按成本方案的日销；再按爬坡比例分段。
    fn target_sales(&mut self, plan: Decimal, plan_ref: &ParamRef) -> CoreResult<Vec<SalesPhase>> {
        let find = |name: &str| {
            let mut metrics = self.metrics.iter();
            metrics.find(|m| m.name == name && m.unit == "件")
        };
        let market = [metric::TOP100_MONTHLY_UNITS, metric::RANK5_MONTHLY_UNITS].map(find);
        let (daily, basis) = if let [Some(top100), Some(rank5)] = market {
            let input = MarketInput {
                top100_monthly_units: top100.value,
                rank5_monthly_units: rank5.value,
            };
            let market = market_tier(&input, self.snapshot)?;
            for m in [rank5, top100] {
                self.used.push(m.data.clone());
                self.inputs.push(PlanInput::evidence(
                    metric_label(&m.name),
                    m.value,
                    "件/月",
                    m,
                ));
            }
            let rank5 = rank5.value;
            let target = market.result.target_monthly_units;
            // 保留完整商，按累计销量取整。提前舍入循环小数会多订一箱或晚一天卖完。
            let daily = target / Decimal::from(MONTH_DAYS);
            let (factor, source) = self.snapshot.number(&screen(TARGET_FACTOR))?;
            self.inputs
                .push(PlanInput::new("目标月销量", target, "件/月", Origin::Rule).cite(&source));
            self.lines.extend(market.breakdown.lines);
            let item = format!("目标日销 = 目标月销量 ÷ {MONTH_DAYS}");
            self.line(item, daily, "件", vec![source]);
            let basis = format!(
                "第 5 名月销 {} 件 × 目标系数 {} ÷ {MONTH_DAYS} = 每天 {} 件",
                text(rank5),
                text(factor),
                text(daily.round_dp(3))
            );
            (daily, basis)
        } else {
            self.inputs.push(
                PlanInput::new("成本方案的日销", plan, "件/天", Origin::Param).cite(plan_ref),
            );
            let item = "缺市场证据，目标日销取成本方案的日销";
            self.line(item, plan, "件", vec![plan_ref.clone()]);
            let basis = format!("缺市场证据，按成本方案的日销每天 {} 件", text(plan));
            (plan, basis)
        };
        let ramp = ramp_sales(daily, self.snapshot)?;
        self.defaults.sales_source = format!("{basis}，再按上架后的爬坡比例分段。");
        let (_, source) = self
            .snapshot
            .json(&ParamKey::new(REPLENISH_RULE_TABLE, "sales_ramp"))?;
        for phase in &ramp.result {
            self.inputs
                .push(PlanInput::phase(phase, Origin::Rule).cite(&source));
        }
        self.lines.extend(ramp.breakdown.lines);
        Ok(ramp.result)
    }

    /// 正常线的日销。推算不出来时返回缺口，人可以自己填。
    fn sales(
        &mut self,
        manual: Option<Vec<SalesPhase>>,
        plan: Decimal,
        plan_ref: &ParamRef,
    ) -> std::result::Result<Vec<SalesPhase>, Gap> {
        if let Some(phases) = manual {
            let inputs = phases.iter().map(|p| PlanInput::phase(p, Origin::Manual));
            self.inputs.extend(inputs);
            return Ok(phases);
        }
        let phases = self.target_sales(plan, plan_ref).map_err(|error| {
            let reason = core_error(&error).message;
            let message = format!("无法推算日销（{reason}），请自定义日销");
            self.defaults.sales_source = format!("{message}。");
            let code = match error {
                CoreError::InvalidInput { .. } => "evidence_missing",
                _ => "rules_unavailable",
            };
            Gap { code, message }
        })?;
        // 表单只收三位小数，计算仍用完整的数。
        let shown = phases.iter().map(|phase| Phase {
            from_day: phase.from_day,
            daily_units: text(phase.daily_units.round_dp(3)),
        });
        self.defaults.options.sales = Some(shown.collect());
        Ok(phases)
    }

    /// 乐观、保守线相对正常线的倍数，取自选品情景系数。
    fn multiples(&mut self) -> CoreResult<[Decimal; 2]> {
        let (target, target_ref) = self.snapshot.number(&screen(TARGET_FACTOR))?;
        let mut multiples = [Decimal::ONE; 2];
        for (slot, (label, key)) in multiples
            .iter_mut()
            .zip([("乐观", UPSIDE_FACTOR), ("保守", CONSERVATIVE_FACTOR)])
        {
            let (factor, source) = self.snapshot.number(&screen(key))?;
            // 不取整：少算一点点就会让卖完日晚一天，后面的批次跟着发晚。
            *slot = factor
                .checked_div(target)
                .ok_or_else(|| CoreError::InvalidParamValue {
                    key: screen(TARGET_FACTOR),
                    reason: "目标系数须为正数".into(),
                })?;
            let input = PlanInput::new(format!("{label}销量倍数"), *slot, "倍", Origin::Rule);
            self.inputs.push(input.cite(&source));
            let item = format!("{label}销量倍数 = {label}情景系数 ÷ 目标系数");
            self.line(item, *slot, "倍", vec![source, target_ref.clone()]);
        }
        Ok(multiples)
    }

    /// 起订量：人填的优先，否则取 1688 证据里的。
    fn minimum_order(&mut self) -> Option<u32> {
        if let Some(units) = self.options.minimum_order {
            self.manual("起订量", units.into(), "件");
            return Some(units);
        }
        let mut keys = COST_METRICS.into_iter();
        let key = keys.find(|(name, ..)| *name == metric::PURCHASE_PRICE)?;
        let price = cost_metric(&self.metrics, key)?;
        let evidence = verified(self.conn, &self.candidate.task_id, evidence_id(price)?).ok()?;
        let body: Value = serde_json::from_str(&evidence.response).ok()?;
        let units = u32::try_from(body["moq"].as_u64()?)
            .ok()
            .filter(|n| *n > 0)?;
        self.inputs
            .push(PlanInput::evidence("起订量", units.into(), "件", price));
        self.defaults.options.minimum_order = Some(units);
        Some(units)
    }

    fn manual(&mut self, label: &str, value: Decimal, unit: &str) {
        self.inputs
            .push(PlanInput::new(label, value, unit, Origin::Manual));
    }

    /// 生产天数和定金比例：没有人填时计算引擎读参数表，这里只列出处和默认值。
    fn order_terms(&mut self, deposit: Option<Decimal>) -> CoreResult<()> {
        if let Some(days) = self.options.production_days {
            self.manual("生产天数", days.into(), "天");
        } else {
            let (days, source) = self.rule("production_days")?;
            self.defaults.options.production_days = u32::try_from(days).ok();
            self.inputs
                .push(PlanInput::new("生产天数", days, "天", Origin::Param).cite(&source));
        }
        let percent = |share: Decimal| share.checked_mul(Decimal::ONE_HUNDRED).unwrap_or(share);
        if let Some(share) = deposit {
            self.manual("定金比例", percent(share), "%");
        } else {
            let (share, source) = self.rule("deposit_share")?;
            self.defaults.options.deposit_share = Some(text(share));
            let input = PlanInput::new("定金比例", percent(share), "%", Origin::Param);
            self.inputs.push(input.cite(&source));
        }
        Ok(())
    }

    /// 单件广告费：人填的优先，其次是微小市场财务假设，都没有时计算引擎按售价比例算。
    fn ad_cost(&mut self, manual: Option<Decimal>, price: Decimal) -> CoreResult<Option<Decimal>> {
        if let Some(cost) = manual {
            self.manual("单件广告费", cost, "USD");
            return Ok(manual);
        }
        let planned = shortlist::planned_ad_cost(self.snapshot, &self.candidate.asin)?;
        let (cost, source, origin) = match &planned {
            Some((cost, source)) => (*cost, source.clone(), Origin::Param),
            None => {
                let (share, source) = self.rule("ad_cost_share")?;
                (
                    price.checked_mul(share).unwrap_or(price),
                    source,
                    Origin::Rule,
                )
            }
        };
        self.defaults.options.ad_cost_usd = Some(text(cost.round_dp(4)));
        self.inputs
            .push(PlanInput::new("单件广告费", cost, "USD", origin).cite(&source));
        Ok(planned.map(|(cost, source)| {
            self.line("单件广告费取微小市场财务假设", cost, "USD", vec![source]);
            cost
        }))
    }
}

pub(super) const FREIGHT_QUOTE: &str = "freight_quote";
const TARGET_FACTOR: &str = "top5_target_factor";
const UPSIDE_FACTOR: &str = "scenario_upside_factor";
const CONSERVATIVE_FACTOR: &str = "scenario_conservative_factor";
/// 任何方案都要读的选品规则。
const FACTORS: [&str; 3] = [TARGET_FACTOR, UPSIDE_FACTOR, CONSERVATIVE_FACTOR];
/// 只在按市场证据推算日销时读，缺了可以自己填日销。
const MARKET_TIERS: [&str; 2] = ["market_small_min_units", "market_mid_large_min_units"];

fn screen(key: &str) -> ParamKey {
    ParamKey::new(SCREEN_RULE_TABLE, key)
}

/// 首批会读、参数表里还没有的默认规则。补货参数整组检查，选品规则只看用得到的。
pub(super) fn missing_rules(records: &[ParamRecord], today: NaiveDate) -> Vec<ParamKey> {
    let missing = shortlist::missing_defaults(records, today).into_iter();
    let read = |key: &ParamKey| {
        let screens = FACTORS.iter().chain(&MARKET_TIERS);
        key.table == REPLENISH_RULE_TABLE || screens.into_iter().any(|k| *key == screen(k))
    };
    missing.map(|rule| rule.key).filter(read).collect()
}

/// 读取候选当前的证据和 `today` 生效的参数。
pub(super) fn gather(
    conn: &Connection,
    candidate: &Candidate,
    options: &Options,
    records: &[ParamRecord],
    today: NaiveDate,
) -> Result<Gathered> {
    let checked = options.check()?;
    let snapshot = ParamSnapshot::resolve(records, today);
    let mut g = Gatherer {
        conn,
        candidate,
        options,
        snapshot: &snapshot,
        metrics: Vec::new(),
        gaps: Vec::new(),
        inputs: Vec::new(),
        used: Vec::new(),
        lines: Vec::new(),
        defaults: Defaults::default(),
    };
    let raw = g.goods()?;
    let missing = missing_rules(records, today);
    let unloaded = missing.iter().any(|key| key.table == REPLENISH_RULE_TABLE);
    if unloaded {
        g.gap("rules_unavailable", "缺少首批补货参数");
    }
    let factors: Vec<_> = FACTORS
        .into_iter()
        .map(screen)
        .filter(|key| missing.contains(key))
        .map(|key| key.to_string())
        .collect();
    if !factors.is_empty() {
        let message = format!("缺少选品规则参数：{}", factors.join("、"));
        g.gap("rules_unavailable", message);
    }
    let plan = g.cost_plan(raw);
    let cost = plan.as_ref().map(|(cost, _)| cost);
    let quotes = cost
        .map(|cost| Quotes::read(records, &cost.channels, &snapshot))
        .unwrap_or_default();
    let (segments, season_until) = g.seasons(records, cost, &quotes.windows);
    // 上面已经列出的规则，后面读到时不再重复报。
    let listed = unloaded || !factors.is_empty();
    let (Some((cost, plan_ref)), false) = (plan, listed) else {
        return Ok(Gathered {
            metrics: g.metrics,
            gaps: g.gaps,
            sales_gap: None,
            defaults: g.defaults,
            inputs: None,
        });
    };
    let sales = g.sales(checked.sales, cost.daily_sales, &plan_ref);
    let multiples = g.multiples();
    let minimum_order = g.minimum_order();
    if let Some(units) = options.order_units {
        g.manual("下单件数", units.into(), "件");
    }
    let terms = g.order_terms(checked.deposit_share);
    let ad_cost = g.ad_cost(checked.ad_cost, cost.product.price.amount);
    for error in [
        multiples.as_ref().err(),
        terms.as_ref().err(),
        ad_cost.as_ref().err(),
    ]
    .into_iter()
    .flatten()
    {
        g.param_gap(error);
    }
    let (sales, sales_gap) = match sales {
        Ok(phases) => (phases, None),
        Err(gap) => (Vec::new(), Some(gap)),
    };
    let [optimistic, conservative] = multiples.unwrap_or([Decimal::ONE; 2]);
    // 来不及时最晚发出日会早于今天，之前的淡旺季也要给。
    let earlier = SeasonSpan::read(records).into_iter();
    let earlier = earlier
        .take_while(|span| span.from < today)
        .filter_map(|span| {
            let (season, _) = span.season.ok()?;
            Some(SeasonFrom {
                from: span.from,
                season,
            })
        });
    // 同一份报价可能分成几段，只记第一段可用日。
    let mut seen = BTreeSet::new();
    let mut quote_check_dates = BTreeMap::new();
    let mut sources = Vec::new();
    for quote in quotes.windows {
        let source = quote.source;
        if !seen.insert(source.id.clone()) {
            continue;
        }
        if quote.from > source.effective_from.max(today) {
            quote_check_dates.insert(source.id.clone(), quote.from.to_string());
        }
        sources.push((&source).into());
    }
    let inputs = Inputs {
        task_id: candidate.task_id.clone(),
        core: FirstBatchInput {
            cost,
            sales,
            optimistic,
            conservative,
            seasons: earlier
                .chain(segments.iter().map(|(segment, _)| *segment))
                .collect(),
            quotes: records
                .iter()
                .filter(|r| r.key.table == FREIGHT_QUOTE)
                .cloned()
                .collect(),
            season_until,
            order_units: options.order_units,
            minimum_order,
            production_days: options.production_days,
            deposit_share: checked.deposit_share,
            ad_cost: ad_cost
                .ok()
                .flatten()
                .map(|cost| Money::new(cost, Currency::Usd)),
        },
        record: Record {
            candidate_id: candidate.id.clone(),
            order_on: today.to_string(),
            options: options.clone(),
            metrics: g.used,
            inputs: g.inputs,
            seasons: segments.iter().map(SeasonView::from).collect(),
            quotes: sources,
            quote_check_dates,
            quote_conflicts: quotes.conflicts,
            missing: Vec::new(),
            rejected: Vec::new(),
        },
        lines: g.lines,
        snapshot: snapshot.clone(),
    };
    Ok(Gathered {
        metrics: g.metrics,
        gaps: g.gaps,
        sales_gap,
        defaults: g.defaults,
        inputs: Some(inputs),
    })
}

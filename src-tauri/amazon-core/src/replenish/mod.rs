//! 首批备货分批方案（需求-04 第 2–7 节，需求-01 F8）。
//!
//! 在下单日的参数快照上，把每种拆法和渠道组合排成批次，逐日模拟正常、乐观、保守三条销量线，
//! 算出单件完整成本和资金占用曲线，再按检查项和成本选出推荐方案。头程报价按各批发出那天取。
//! 只给结论，定款和下单由人确认；上架后的动态补货不在这里。

mod calendar;
mod explain;
mod plan;
mod rules;
mod schedule;

pub use calendar::{LatestShip, SeasonSpan, ShipCalendar};
pub use plan::grouped;
pub use rules::{default_replenish_rules, ramp_sales, REPLENISH_RULE_TABLE};
pub use schedule::earliest_dispatch;

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::rc::Rc;

use chrono::NaiveDate;
use rust_decimal::{Decimal, RoundingStrategy};

use crate::cost::detail::invalid;
use crate::cost::{Billed, CostInput, Season};
use crate::{
    Breakdown, Calculation, CoreError, Currency, Money, ParamKey, ParamRecord, ParamSnapshot,
};
use plan::yuan;
use schedule::{Planner, Rough, Step};

/// 正常线的日销，从上架后第 `from_day` 天起生效。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SalesPhase {
    pub from_day: u32,
    pub daily_units: Decimal,
}

/// 从 `from` 起所处的淡旺季，最后一段一直沿用。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeasonFrom {
    pub from: NaiveDate,
    pub season: Season,
}

#[derive(Debug, Clone)]
pub struct FirstBatchInput {
    /// 商品、可选渠道和店铺口径，`ship_on` 是下单日，须等于快照日期。
    /// 第一组箱规作为标准箱，只发整箱；箱数、`inventory`、日销和周转天数不参与计算，由方案推算。
    pub cost: CostInput,
    /// 正常线按上架后天数分段的日销，第一段从第 0 天开始。
    pub sales: Vec<SalesPhase>,
    /// 乐观线、保守线相对正常线的倍数。
    pub optimistic: Decimal,
    pub conservative: Decimal,
    /// 淡旺季分段，第一段不晚于下单日。更早的日子按第一段算。
    pub seasons: Vec<SeasonFrom>,
    /// 头程报价的全部记录。各批用发出日有效的那份，没有时用下单日有效的同时段报价估算。
    pub quotes: Vec<ParamRecord>,
    /// 淡旺季参数没有覆盖到的第一天，之后沿用最后一段，比较方案时计入提醒。
    pub season_until: Option<NaiveDate>,
    /// 人指定的下单件数，留空则按 `first_order_cover_days` 天的销量。
    pub order_units: Option<u32>,
    /// 起订量，留空表示没有限制。
    pub minimum_order: Option<u32>,
    /// 以下留空时用参数表的取值。
    pub production_days: Option<u32>,
    pub deposit_share: Option<Decimal>,
    /// 单件广告费，美元。
    pub ad_cost: Option<Money>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FirstBatch {
    pub order_on: NaiveDate,
    /// 货到自己仓库并质检完的日子。
    pub ready_on: NaiveDate,
    pub cap: Money,
    /// 推荐方案没有阻止项。
    pub finalizable: bool,
    /// 推荐方案超上限时，不超上限的最大下单件数；起订量内没有则为空。只要有一个方案不超就算，
    /// 所以可能就是当前件数。
    pub affordable_units: Option<u32>,
    pub plan: Plan,
    /// 每种拆法的最佳方案，包含推荐方案本身。
    pub alternatives: Vec<Plan>,
    /// 一次全部发出、单件完整成本最低的方案。仅缺头程报价时保留原因，不影响有效的分批方案。
    pub baseline: Result<Plan, CoreError>,
    /// 推荐方案的资金占用曲线，只在变化日给点。
    pub cash: Vec<CashPoint>,
    pub events: Vec<CashEvent>,
    /// 超上限时真正能压低最高占用的调整方向。
    pub suggestions: Vec<String>,
    /// 没有比较的渠道或拆法及原因。
    pub skipped: Vec<String>,
    /// 缺失或取值无效、让某些组合算不出来的参数，补齐以后结果可能不同。
    pub lacking: Vec<ParamKey>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// 各批份额。
    pub split: Vec<Decimal>,
    pub units: u32,
    pub batches: Vec<Batch>,
    /// 各批单件完整成本按件数加权，已含预计在库仓储费。
    pub complete: Money,
    pub storage: Money,
    /// 正常线累计净流出的最大值和首次达到的日期。
    pub peak: Money,
    pub peak_on: NaiveDate,
    pub conservative_peak: Money,
    pub stock_out_days: StockOutDays,
    pub issues: Vec<Issue>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Batch {
    pub number: u32,
    pub channel: String,
    pub units: u32,
    pub cartons: u32,
    pub billable: Billed,
    /// 最晚贴完标的日子，工厂代贴标时为空。
    pub label_by: Option<NaiveDate>,
    /// 第 1 批没有最晚发出日；后续批次缺少倒推时段的报价时留空并提醒。
    pub latest_ship_on: Option<NaiveDate>,
    pub ship_on: NaiveDate,
    pub arrive_on: NaiveDate,
    pub shelf_on: NaiveDate,
    /// 卖完后的第一天。
    pub sold_out_on: NaiveDate,
    /// 上架到卖完的天数，含等前一批卖完的时间。
    pub days_to_sell: u32,
    /// 上架当天全部可售库存还能卖几天。
    pub cover_days: Decimal,
    /// 本批资金按人民币到分：货款、国内处理、头程、关税、入库配置费及合计。
    pub purchase: Money,
    pub handling: Money,
    pub freight: Money,
    pub duty: Money,
    pub placement: Money,
    pub funds: Money,
    /// 单件，美元。
    pub storage: Money,
    pub complete: Money,
}

/// 从开卖到最后一批上架之间没有可售库存的天数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StockOutDays {
    pub expected: u32,
    pub optimistic: u32,
    pub conservative: u32,
}

/// 检查结果。`blocking` 的不能定款，其余只提醒；`batch` 为空表示整个方案。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub code: &'static str,
    pub blocking: bool,
    pub batch: Option<u32>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CashPoint {
    pub on: NaiveDate,
    pub occupied: Money,
}

/// 一笔进出，正数为流入，负数为流出。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CashEvent {
    pub on: NaiveDate,
    pub kind: &'static str,
    pub batch: Option<u32>,
    pub label: String,
    pub amount: Money,
}

const FUNDING_CAP: &str = "funding_cap";

impl Issue {
    fn block(code: &'static str, batch: Option<u32>, message: String) -> Self {
        Self {
            code,
            blocking: true,
            batch,
            message,
        }
    }

    fn note(code: &'static str, batch: Option<u32>, message: String) -> Self {
        Self {
            code,
            blocking: false,
            batch,
            message,
        }
    }
}

impl Plan {
    fn over_cap(&self) -> bool {
        self.issues.iter().any(|issue| issue.code == FUNDING_CAP)
    }

    fn blocking(&self) -> impl Iterator<Item = &Issue> {
        self.issues.iter().filter(|issue| issue.blocking)
    }

    /// 比较用的单件完整成本。各批摊销时除不尽，末位有误差，取 10 位小数以免由误差定先后。
    fn unit_cost(&self) -> Decimal {
        self.complete.amount.round_dp(10)
    }

    /// 提醒的种类数。同一种提醒会逐批重复，按条数算的话拆得越细越吃亏。
    fn reminders(&self) -> usize {
        let notes = self.issues.iter().filter(|issue| !issue.blocking);
        notes.map(|issue| issue.code).collect::<BTreeSet<_>>().len()
    }

    fn channels(&self) -> impl Iterator<Item = &str> {
        self.batches.iter().map(|batch| batch.channel.as_str())
    }

    fn route(&self) -> String {
        let channels: Vec<_> = self.channels().collect();
        format!(
            "{} 件分 {} 批（{}）",
            grouped(&self.units.to_string()),
            channels.len(),
            channels.join("→")
        )
    }
}

/// 一种拆法按整箱分好的结果。
struct Split<'a> {
    /// 在参数里的序号。
    option: usize,
    shares: &'a [Decimal],
    cartons: Vec<u32>,
}

struct Candidate {
    option: usize,
    plan: Plan,
    steps: Vec<Rc<Step>>,
}

/// 同一下单件数的全部可行方案，以及没有比较的组合。
struct Search<'a> {
    /// 同一件数下实际排出的批次数，多个方案共享的前几批只计一次。
    scheduled: usize,
    found: Vec<Candidate>,
    skipped: BTreeSet<String>,
    errors: Vec<(String, CoreError)>,
    /// 各次搜索共用，见 [`FirstBatch::lacking`]。
    lacking: &'a RefCell<BTreeSet<ParamKey>>,
    /// 粗算只看有没有方案可能不超上限，这里记着已经算过的费用。
    rough: Option<&'a RefCell<Rough>>,
}

impl<'a> Search<'a> {
    fn new(planner: &'a Planner, rough: Option<&'a RefCell<Rough>>) -> Self {
        Self {
            scheduled: 0,
            found: Vec::new(),
            skipped: BTreeSet::new(),
            errors: Vec::new(),
            lacking: &planner.lacking,
            rough,
        }
    }

    fn add(&mut self, split: &Split, planner: &Planner, steps: &[Rc<Step>]) {
        match planner.plan(split.shares, steps) {
            Ok(plan) if self.rough.is_some() && plan.over_cap() => {}
            Ok(plan) => self.found.push(Candidate {
                option: split.option,
                plan,
                steps: steps.to_vec(),
            }),
            Err(error) => {
                let channels = steps.iter().map(|step| planner.channel(step.leg.channel));
                self.fail(&channels.collect::<Vec<_>>().join("→"), error);
            }
        }
    }

    fn skip(&mut self, channel: &str, error: &CoreError) {
        self.skipped.insert(format!("渠道 {channel}：{error}"));
        self.lacking.borrow_mut().extend(error.param().cloned());
    }

    fn fail(&mut self, channel: &str, error: CoreError) {
        self.skip(channel, &error);
        let failed = (channel.to_owned(), error);
        if !self.errors.contains(&failed) {
            self.errors.push(failed);
        }
    }

    /// 按优先顺序排好。一个方案都没有时报错，原因不止一个就全部列出。
    fn ranked(mut self) -> Result<Self, CoreError> {
        if self.found.is_empty() {
            let Some((_, first)) = self.errors.first().cloned() else {
                let reasons: Vec<_> = self.skipped.into_iter().collect();
                return Err(invalid("order_units", &reasons.join("；")));
            };
            if self.errors.iter().all(|(_, error)| *error == first) {
                return Err(first);
            }
            if self
                .errors
                .iter()
                .all(|(_, error)| matches!(error, CoreError::InvalidInput { .. }))
            {
                let reasons: Vec<_> = self.skipped.into_iter().collect();
                return Err(invalid("channels", &reasons.join("；")));
            }
            self.errors
                .sort_by_cached_key(|(channel, error)| (channel.clone(), error.to_string()));
            return Err(CoreError::NoChannel(self.errors));
        }
        self.found.sort_by(|a, b| rank(&a.plan, &b.plan));
        Ok(self)
    }
}

/// 阻止项少的在前；都超资金上限时先比最高占用，其余先比提醒种类数，再比单件完整成本。
/// 完全相同时取批次少的，再按渠道键排，结果与渠道的填写顺序无关。
fn rank(a: &Plan, b: &Plan) -> Ordering {
    let key = |plan: &Plan| {
        let over = plan.over_cap();
        (
            plan.blocking().count(),
            over,
            if over {
                plan.peak.amount
            } else {
                Decimal::ZERO
            },
            plan.reminders(),
            plan.unit_cost(),
            plan.batches.len(),
        )
    };
    key(a)
        .cmp(&key(b))
        .then_with(|| a.channels().cmp(b.channels()))
}

/// 只有对比或倒推时段没有可用的头程报价，才可保留有报价的实际批次。其他费率错误仍须报告。
fn only_quote_gaps(error: &CoreError) -> bool {
    match error {
        CoreError::MissingParam { key, .. }
        | CoreError::ExpiredParam { key, .. }
        | CoreError::NotYetEffective { key, .. } => key.table == "freight_quote",
        CoreError::NoChannel(reasons) => {
            !reasons.is_empty() && reasons.iter().all(|(_, reason)| only_quote_gaps(reason))
        }
        _ => false,
    }
}

/// 只在资金足够的方案中选。按全部方案排序时，阻止项较少的超上限方案可能排在前面。
fn within_cap(found: &[Candidate]) -> Option<&Plan> {
    found
        .iter()
        .map(|candidate| &candidate.plan)
        .filter(|plan| !plan.over_cap())
        .min_by(|a, b| rank(a, b))
}

/// 按累计份额四舍五入到整箱，每批至少一箱；箱数少于批数时分不出来。
fn allocate(cartons: u32, split: &[Decimal]) -> Option<Vec<u32>> {
    let batches = split.len() as u32;
    if cartons < batches {
        return None;
    }
    let (mut share, mut done) = (Decimal::ZERO, 0);
    let parts = split.iter().zip(1..).map(|(part, number)| {
        share += part;
        let until = (Decimal::from(cartons) * share)
            .round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero);
        let until = u32::try_from(until)
            .unwrap_or(cartons)
            .clamp(done + 1, cartons - (batches - number));
        let part = until - done;
        done = until;
        part
    });
    Some(parts.collect())
}

impl Planner<'_> {
    fn search<'a>(
        &'a self,
        cartons: u32,
        rough: Option<&'a RefCell<Rough>>,
    ) -> Result<Search<'a>, CoreError> {
        let mut search = Search::new(self, rough);
        for (option, shares) in self.rules.splits.iter().enumerate() {
            match allocate(cartons, shares) {
                Some(cartons) => {
                    let split = Split {
                        option,
                        shares,
                        cartons,
                    };
                    self.explore(&split, &mut search)?;
                    if rough.is_some() && !search.found.is_empty() {
                        break;
                    }
                }
                None => {
                    search.skipped.insert(format!(
                        "分 {} 批：只有 {cartons} 箱，每批至少 1 箱",
                        shares.len()
                    ));
                }
            }
        }
        Ok(search)
    }

    /// 一次全部发出，单件完整成本最低的渠道。
    fn baseline(&self) -> Result<Candidate, CoreError> {
        let mut search = Search::new(self, None);
        let split = Split {
            option: 0,
            shares: &[Decimal::ONE],
            cartons: vec![self.cartons],
        };
        self.explore(&split, &mut search)?;
        let mut found = search.ranked()?.found;
        found.sort_by_key(|candidate| candidate.plan.unit_cost());
        Ok(found.swap_remove(0))
    }

    /// 比当前件数少、不超上限的最大件数对应的方案。头程分档降价、付款和回款错开都会让件数多的
    /// 反而占用低，不能二分，所以往下逐箱找。每个件数先粗算，粗算没有一个方案不超的就不用细算。
    fn affordable(&self) -> Result<Option<Plan>, CoreError> {
        let minimum = self.input.minimum_order.unwrap_or(0);
        let fewest = self.rules.splits.iter().map(Vec::len).min().unwrap_or(1) as u32;
        let low = minimum.div_ceil(self.carton.units).max(fewest);
        // 货款在开卖前付清，光货款就超上限的件数不用试。各批取整到分，留 1 元余量。
        let goods = self.input.cost.product.purchase.amount * Decimal::from(self.carton.units);
        let most = (self.rules.funding_cap.value + Decimal::ONE).checked_div(goods);
        let most = most.and_then(|most| u32::try_from(most.trunc()).ok());
        let high = most.map_or(self.cartons, |most| {
            self.cartons.min(most.saturating_add(1))
        });
        let known = RefCell::default();
        for cartons in (low..high).rev() {
            // 没有可用组合可继续减箱，搜索未完成则无法声称已找到最大件数。
            if self.search(cartons, Some(&known))?.found.is_empty() {
                continue;
            }
            if let Some(plan) = within_cap(&self.search(cartons, None)?.found) {
                return Ok(Some(plan.clone()));
            }
        }
        Ok(None)
    }
}

/// 只列最高占用确实低于推荐方案的方向；换了以后仍有阻止项的要写明。
fn suggestions(found: &[Candidate], affordable: Option<&Plan>) -> Vec<String> {
    let best = &found[0].plan;
    let lowest = |wanted: &dyn Fn(&Plan) -> bool| {
        found
            .iter()
            .map(|candidate| &candidate.plan)
            .filter(|plan| plan.peak.amount < best.peak.amount && wanted(plan))
            .min_by_key(|plan| plan.peak.amount)
    };
    let mut directions = vec![
        (
            "减少首批",
            affordable.filter(|plan| plan.units < best.units),
        ),
        (
            "增加批次",
            lowest(&|plan| plan.batches.len() > best.batches.len()),
        ),
        (
            "改用更便宜渠道",
            lowest(&|plan| plan.split == best.split && plan.unit_cost() < best.unit_cost()),
        ),
    ];
    // 不减件数也有方案不超上限时要写出是哪个，上面已经列出一个不超的就不用重复。
    let mut listed = directions.iter().filter_map(|(_, plan)| *plan);
    if listed.all(Plan::over_cap) {
        directions.push(("改用其他拆法或渠道", affordable));
    }
    directions
        .into_iter()
        .filter_map(|(label, plan)| {
            let plan = plan?;
            let reasons: Vec<_> = plan.blocking().map(|i| i.message.as_str()).collect();
            let rest = if reasons.is_empty() {
                String::new()
            } else {
                format!("，但仍不能定款：{}", reasons.join("；"))
            };
            Some(format!(
                "{label}：{}，资金占用最高 {} 元{rest}",
                plan.route(),
                yuan(plan.peak.amount)
            ))
        })
        .collect()
}

/// 只按销量、箱规和起订量算下单件数，不比较方案，也不需要报价。
pub fn order_units(input: &FirstBatchInput, params: &ParamSnapshot) -> Result<u32, CoreError> {
    let planner = Planner::new(input, params)?;
    Ok(planner.cartons * planner.carton.units)
}

/// 比较各拆法和渠道组合，给出首批件数、批次、渠道、资金曲线和能否定款。
pub fn first_batch(
    input: &FirstBatchInput,
    params: &ParamSnapshot,
) -> Result<Calculation<FirstBatch>, CoreError> {
    let planner = Planner::new(input, params)?;
    let Search { found, skipped, .. } = planner.search(planner.cartons, None)?.ranked()?;
    let baseline = match planner.baseline() {
        Err(error) if !only_quote_gaps(&error) => return Err(error),
        comparison => comparison,
    };
    let best = &found[0];
    let over = best.plan.over_cap();
    let affordable = if !over {
        None
    } else if let Some(plan) = within_cap(&found) {
        Some(plan.clone())
    } else {
        planner.affordable()?
    };
    let alternatives: Vec<_> = (0..planner.rules.splits.len())
        .filter_map(|option| found.iter().find(|c| c.option == option))
        .collect();
    let cash = planner.cash(&best.plan.batches, &best.steps, schedule::EXPECTED)?;
    let result = FirstBatch {
        order_on: input.cost.ship_on,
        ready_on: planner.ready_on,
        cap: Money::new(planner.rules.funding_cap.value, Currency::Cny),
        finalizable: best.plan.blocking().next().is_none(),
        affordable_units: affordable.as_ref().map(|plan| plan.units),
        plan: best.plan.clone(),
        alternatives: alternatives.iter().map(|c| c.plan.clone()).collect(),
        baseline: baseline
            .as_ref()
            .map(|c| c.plan.clone())
            .map_err(Clone::clone),
        cash: cash.curve,
        events: cash.events,
        suggestions: if over {
            suggestions(&found, affordable.as_ref())
        } else {
            Vec::new()
        },
        skipped: skipped.into_iter().collect(),
        lacking: planner.lacking.take().into_iter().collect(),
    };
    let sold_out = found.iter().flat_map(|c| &c.plan.batches);
    let until = sold_out.map(|batch| batch.sold_out_on).max();
    let until = until.unwrap_or(result.order_on);
    let lines = planner.explain(&result, best, &alternatives, baseline.as_ref().ok(), until)?;
    Ok(Calculation {
        result,
        breakdown: Breakdown {
            as_of: params.as_of(),
            lines,
        },
    })
}

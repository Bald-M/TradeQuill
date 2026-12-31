//! 排期和逐日模拟。批次按编号先进先出，后一批只接前面各批没满足的需求，
//! 所以逐批往后排即可，不用重算前面的批次。
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use chrono::{Days, NaiveDate};
use rust_decimal::Decimal;

use super::plan::grouped;
use super::rules::{Rules, Whole, HORIZON, MAX_DAYS};
use super::{FirstBatchInput, Issue, SalesPhase, Search, Split};
use crate::cost::detail::{ascending, invalid, Detail, Figure, Result};
use crate::cost::freight::{check_cartons, terms, Terms};
use crate::cost::{price_batch, validate, Carton, Cost, CostInput, Inventory, Season};
use crate::{Currency, ParamKey, ParamSnapshot};

/// 三条销量线：正常、乐观、保守。
pub(super) const EXPECTED: usize = 0;
pub(super) const OPTIMISTIC: usize = 1;
pub(super) const CONSERVATIVE: usize = 2;

// 每一步都持有三条库存线和费用。限制单次搜索实际排出的批次，防止同速渠道组合耗尽桌面内存。
const MAX_SCHEDULED_BATCHES: usize = 8192;
// 单箱货值很低时，仅凭采购价上界仍可能逐箱试数百万次。所有件数的粗算、复核共用总限额。
const MAX_CHANNEL_ATTEMPTS: usize = 65_536;

pub(super) struct Planner<'a> {
    pub input: &'a FirstBatchInput,
    pub params: &'a ParamSnapshot,
    pub rules: Rules,
    pub fx: Figure,
    pub deposit_share: Figure,
    /// 单件广告费，美元。
    pub ad_cost: Figure,
    pub production: Whole,
    pub produced_on: NaiveDate,
    pub ready_on: NaiveDate,
    /// 标准箱规，箱数记为 1。
    pub carton: Carton,
    pub cartons: u32,
    /// 默认件数只因凑整箱而变多时，凑整前的销量。
    pub rounded: Option<Decimal>,
    /// 与方案无关、每个方案都要带的提醒。
    pub notices: Vec<Issue>,
    pub lacking: RefCell<BTreeSet<ParamKey>>,
    attempts_left: Cell<usize>,
    quotes: Vec<[Result<Terms>; 2]>,
    demand: [Vec<Decimal>; 3],
}

#[derive(Clone, Copy)]
pub(super) struct Dates {
    pub ship_on: NaiveDate,
    pub arrive_on: NaiveDate,
    pub shelf_on: NaiveDate,
    pub transit_days: u32,
}

/// 一批货在一条销量线下的可售过程，天数从第 1 批上架日算起。
pub(super) struct Sold {
    pub start: usize,
    /// 从 `start` 起每天开始时的件数，卖完为止。
    stock: Vec<Decimal>,
}

impl Sold {
    fn sell(left: &mut [Decimal], start: usize, units: u32) -> Result<Self> {
        let mut rest = Decimal::from(units);
        let mut stock = Vec::new();
        while !rest.is_zero() {
            let demand = left
                .get_mut(start + stock.len())
                .ok_or_else(|| invalid("sales", "按当前销量无法在两年内卖完"))?;
            stock.push(rest);
            let sold = rest.min(*demand);
            rest -= sold;
            *demand -= sold;
        }
        Ok(Self { start, stock })
    }

    /// 卖完后的第一天。
    pub fn end(&self) -> usize {
        self.start + self.stock.len()
    }

    /// 第 `day` 天开始时还没卖掉的件数。
    pub fn left(&self, day: usize) -> Decimal {
        let age = day.saturating_sub(self.start);
        self.stock.get(age).copied().unwrap_or(Decimal::ZERO)
    }
}

/// 排好期的一批货，三条线的排期相同，只有销售快慢不同。
pub(super) struct Leg {
    pub channel: usize,
    pub cartons: u32,
    pub units: u32,
    pub earliest: NaiveDate,
    /// 第 1 批和缺少倒推时段报价的后续批次没有最晚发出日。
    pub latest: Option<NaiveDate>,
    pub dates: Dates,
    pub sold: [Sold; 3],
}

pub(super) struct Step {
    pub leg: Leg,
    pub quote: Rc<Terms>,
    pub cost: Rc<Cost>,
    /// 保守线的成本，与正常线只差在库时间。
    pub slow: Rc<Cost>,
}

/// 粗算过的报价和费用，按渠道、发货和上架时段、箱数记。
pub(super) type Rough = BTreeMap<(usize, [u8; 2], u32), (Rc<Terms>, Rc<Cost>)>;

pub(super) fn add(date: NaiveDate, days: u32) -> Result<NaiveDate> {
    date.checked_add_days(Days::new(days.into()))
        .ok_or_else(|| invalid("ship_on", "排期日期超出可计算范围"))
}

impl Rules {
    fn ready_on(&self, produced: NaiveDate) -> Result<NaiveDate> {
        add(produced, self.own_warehouse_days.n + self.qc_days.n)
    }

    /// 前几批合计 `units` 件贴完标并送到货代的日子。工厂代贴标时不用等贴标。
    fn dispatch(&self, ready: NaiveDate, cost: &CostInput, units: u32) -> Result<NaiveDate> {
        let labeling = if cost.product.factory_labeled {
            0
        } else {
            units
                .div_ceil(self.labeling_units_per_day.n)
                .saturating_add(self.labeling_margin_days.n)
        };
        add(ready, labeling.saturating_add(self.handover_days.n))
    }
}

/// 检查报价缺口时只排一箱。生产天数还可填写时允许当天完工，避免按默认值排除可用的报价。
pub fn earliest_dispatch(
    cost: &CostInput,
    params: &ParamSnapshot,
    production_days: Option<u32>,
) -> Result<NaiveDate> {
    let rules = Rules::read(params)?;
    let carton = cost
        .cartons
        .first()
        .ok_or_else(|| invalid("cartons", "至少提供一组标准箱规"))?;
    let produced = add(cost.ship_on, production_days.unwrap_or(0))?;
    rules.dispatch(rules.ready_on(produced)?, cost, carton.units)
}

/// 每天的需求由累计件数保留 6 位小数后相减得到。
/// 逐日取整会累积误差，正好卖完的那天会晚算一天，后面的批次跟着发晚。
fn demand(sales: &[SalesPhase], factor: Decimal) -> Vec<Decimal> {
    let mut days = Vec::with_capacity(HORIZON);
    let (mut total, mut counted) = (Decimal::ZERO, Decimal::ZERO);
    for (index, phase) in sales.iter().enumerate() {
        let until = sales
            .get(index + 1)
            .map_or(HORIZON, |next| HORIZON.min(next.from_day as usize));
        for _ in days.len()..until {
            total += phase.daily_units * factor;
            days.push(total.round_dp(6) - counted);
            counted = total.round_dp(6);
        }
    }
    days
}

/// 首批方案自己的输入。成本部分由成本引擎校验。
fn check(input: &FirstBatchInput) -> Result<()> {
    if input.sales.first().is_none_or(|p| p.from_day != 0)
        || !ascending(&input.sales, |p| p.from_day)
    {
        return Err(invalid("sales", "日销须从第 0 天开始分段，天数递增"));
    }
    let million = Decimal::from(1_000_000);
    if input
        .sales
        .iter()
        .any(|p| p.daily_units <= Decimal::ZERO || p.daily_units > million)
    {
        return Err(invalid("sales", "每段日销须为正数，且不超过 100 万件"));
    }
    if !(Decimal::ONE..=Decimal::TEN).contains(&input.optimistic) {
        return Err(invalid("optimistic", "乐观线倍数须在 1–10 之间"));
    }
    if input.conservative <= Decimal::ZERO || input.conservative > Decimal::ONE {
        return Err(invalid("conservative", "保守线倍数须大于 0 且不超过 1"));
    }
    if input
        .seasons
        .first()
        .is_none_or(|s| s.from > input.cost.ship_on)
        || !ascending(&input.seasons, |s| s.from)
    {
        return Err(invalid("seasons", "淡旺季须从下单日或更早开始，日期递增"));
    }
    Ok(())
}

impl<'a> Planner<'a> {
    pub fn new(input: &'a FirstBatchInput, params: &'a ParamSnapshot) -> Result<Self> {
        let cost = &input.cost;
        if cost.ship_on != params.as_of() {
            return Err(invalid("ship_on", "参数快照日期必须与下单日一致"));
        }
        validate(cost)?;
        check(input)?;
        let rules = Rules::read(params)?;
        let production = match input.production_days {
            None => rules.production_days.clone(),
            Some(n) if n <= MAX_DAYS => Whole { n, refs: vec![] },
            Some(_) => return Err(invalid("production_days", "生产天数不能超过 365 天")),
        };
        let deposit_share = match input.deposit_share {
            None => rules.deposit_share.clone(),
            Some(n) if (Decimal::ZERO..=Decimal::ONE).contains(&n) => Figure::input(n),
            Some(_) => return Err(invalid("deposit_share", "定金比例须为 0–1 的小数")),
        };
        let ad_cost = match input.ad_cost {
            None => Figure::input(cost.product.price.amount).times(&rules.ad_cost_share)?,
            Some(m) if m.currency == Currency::Usd && m.amount >= Decimal::ZERO => {
                Figure::input(m.amount)
            }
            Some(_) => return Err(invalid("ad_cost", "单件广告费须为非负 USD 金额")),
        };
        let first = cost.cartons.first();
        let carton = Carton {
            count: 1,
            ..*first.ok_or_else(|| invalid("cartons", "至少提供一组标准箱规"))?
        };
        let mut detail = Detail::quiet(params)?;
        let (_, warnings) = check_cartons(&[carton], params, &mut detail)?;
        let mut notices: Vec<_> = warnings
            .into_iter()
            .map(|message| Issue::note("carton_limit", None, message))
            .collect();
        let demand = [Decimal::ONE, input.optimistic, input.conservative]
            .map(|factor| demand(&input.sales, factor));
        let quotes = cost
            .channels
            .iter()
            .map(|c| [Season::OffPeak, Season::Peak].map(|s| terms(&[carton], c, s, params)))
            .collect();
        let days = rules.first_order_cover_days.n as usize;
        let needed: Decimal = demand[EXPECTED][..days].iter().sum();
        let (cartons, raised) = order(input, carton.units, needed.ceil())?;
        let filled = Decimal::from(cartons * carton.units) > needed;
        let rounded = (filled && input.order_units.is_none() && raised.is_none()).then_some(needed);
        notices.extend(raised);
        let produced_on = add(cost.ship_on, production.n)?;
        let ready_on = rules.ready_on(produced_on)?;
        Ok(Self {
            input,
            params,
            fx: detail.fx,
            deposit_share,
            ad_cost,
            production,
            produced_on,
            ready_on,
            carton,
            cartons,
            rounded,
            notices,
            lacking: RefCell::default(),
            attempts_left: Cell::new(MAX_CHANNEL_ATTEMPTS),
            quotes,
            demand,
            rules,
        })
    }

    pub fn packed(&self, count: u32) -> Carton {
        Carton {
            count,
            ..self.carton
        }
    }

    pub fn channel(&self, index: usize) -> &'a str {
        &self.input.cost.channels[index]
    }

    pub fn season(&self, day: NaiveDate) -> Season {
        // 早于下单日的日期只在倒推最晚发出日时出现，按第一段算。
        let seasons = &self.input.seasons;
        let current = seasons.iter().rev().find(|s| s.from <= day);
        current.unwrap_or(&seasons[0]).season
    }

    fn dates(&self, channel: usize, ship_on: NaiveDate) -> Result<Dates> {
        let quote = &self.quotes[channel][self.season(ship_on) as usize];
        let transit_days = quote.as_ref().map_err(Clone::clone)?.transit_days;
        let arrive_on = add(ship_on, transit_days)?;
        Ok(Dates {
            ship_on,
            arrive_on,
            shelf_on: add(arrive_on, self.rules.receive_days(arrive_on).n)?,
            transit_days,
        })
    }

    /// 上架日不晚于 `shelf_by` 的最后一个发出日。上架天数随签收月份变、时效随发货时段变，
    /// 所以逐日往回找，不直接相减。
    fn latest_ship(
        &self,
        channel: usize,
        shelf_by: NaiveDate,
        search: &mut Search,
    ) -> Result<Option<NaiveDate>> {
        let mut unquoted = None;
        let mut day = shelf_by;
        loop {
            match self.dates(channel, day) {
                Ok(dates) if dates.shelf_on <= shelf_by => {
                    // 再晚一天就没有报价，说明这个日期是被报价限制的，要写明。
                    if let Some(error) = unquoted {
                        search.skip(self.channel(channel), &error);
                    }
                    return Ok(Some(day));
                }
                Ok(_) => unquoted = None,
                Err(error) if error.param().is_none_or(|key| key.table != "freight_quote") => {
                    return Err(error);
                }
                // 下单前不再换季。倒推缺报价时不编造期限，仍要按实际最早发出日核价。
                Err(error) if day <= self.input.cost.ship_on => {
                    search.skip(self.channel(channel), &error);
                    return Ok(None);
                }
                Err(error) => unquoted = Some(error),
            }
            day = day
                .pred_opt()
                .ok_or_else(|| invalid("ship_on", "排期日期超出可计算范围"))?;
        }
    }

    /// 从第 `steps.len()` 批开始逐批试各渠道，排满后交给 `search`。
    /// `left` 是三条线上前面各批还没满足的需求。
    fn extend(
        &self,
        split: &Split,
        steps: &[Rc<Step>],
        left: &[Vec<Decimal>; 3],
        search: &mut Search,
    ) -> Result<()> {
        if steps.len() == split.cartons.len() {
            search.add(split, self, steps);
            return Ok(());
        }
        for channel in 0..self.input.cost.channels.len() {
            if search.rough.is_some() && !search.found.is_empty() {
                break;
            }
            let Some(remaining) = self.attempts_left.get().checked_sub(1) else {
                return Err(invalid(
                    "order_units",
                    "核对的组合过多，请减少下单件数、候选渠道或拆法后重试",
                ));
            };
            self.attempts_left.set(remaining);
            let mut left = left.clone();
            match self.step(split, steps, channel, &mut left, search) {
                Ok(Some(step)) => {
                    search.scheduled += 1;
                    if search.scheduled > MAX_SCHEDULED_BATCHES {
                        return Err(invalid(
                            "channels",
                            "分批发货组合过多，请减少候选渠道或拆法后重试",
                        ));
                    }
                    let mut steps = steps.to_vec();
                    steps.push(Rc::new(step));
                    // 粗算时首次结算前就超上限的不用再往下排。
                    if search.rough.is_some() && self.over_before_payout(split, &steps) {
                        continue;
                    }
                    self.extend(split, &steps, &left, search)?;
                }
                Ok(None) => {}
                Err(error) => search.fail(self.channel(channel), error),
            }
        }
        Ok(())
    }

    pub fn explore(&self, split: &Split, search: &mut Search) -> Result<()> {
        self.extend(split, &[], &self.demand, search)
    }

    /// 排下一批。比上一批快的渠道不符合先快后慢，返回 `None`。
    fn step(
        &self,
        split: &Split,
        steps: &[Rc<Step>],
        channel: usize,
        left: &mut [Vec<Decimal>; 3],
        search: &mut Search,
    ) -> Result<Option<Step>> {
        let index = steps.len();
        let ready: u32 = split.cartons[..=index].iter().sum();
        let earliest =
            self.rules
                .dispatch(self.ready_on, &self.input.cost, ready * self.carton.units)?;
        let sold_out = steps.iter().map(|s| s.leg.sold[OPTIMISTIC].end()).max();
        let latest = match (steps.first(), sold_out) {
            (Some(first), Some(day)) => {
                let shelf_by = add(first.leg.dates.shelf_on, day as u32)?
                    .checked_sub_days(Days::new(self.rules.safety_days.n.into()))
                    .ok_or_else(|| invalid("ship_on", "排期日期超出可计算范围"))?;
                self.latest_ship(channel, shelf_by, search)?
            }
            _ => None,
        };
        let ship_on = latest.map_or(earliest, |day| day.max(earliest));
        let dates = self.dates(channel, ship_on)?;
        if steps.last().is_some_and(|last| {
            last.leg.channel != channel && dates.transit_days < last.leg.dates.transit_days
        }) {
            return Ok(None);
        }
        let launch = steps
            .first()
            .map_or(dates.shelf_on, |s| s.leg.dates.shelf_on);
        // 跨年时签收晚的批次可能先上架，早于第 1 批的按开卖当天算。
        let start = usize::try_from((dates.shelf_on - launch).num_days()).unwrap_or(0);
        let cartons = split.cartons[index];
        let units = cartons * self.carton.units;
        let [expected, optimistic, conservative] = left;
        let leg = Leg {
            channel,
            cartons,
            units,
            earliest,
            latest,
            dates,
            sold: [
                Sold::sell(expected, start, units)?,
                Sold::sell(optimistic, start, units)?,
                Sold::sell(conservative, start, units)?,
            ],
        };
        if let Some(known) = search.rough {
            let (quote, cost) = self.rough(&leg, &mut known.borrow_mut())?;
            let slow = cost.clone();
            return Ok(Some(Step {
                leg,
                quote,
                cost,
                slow,
            }));
        }
        let first = steps.first().map_or(dates, |s| s.leg.dates);
        let mut quiet = Detail::quiet(self.params)?;
        Ok(Some(Step {
            quote: Rc::new(self.quote(&leg)?),
            cost: Rc::new(self.price(first, &leg, EXPECTED, &mut quiet)?),
            slow: Rc::new(self.price(first, &leg, CONSERVATIVE, &mut quiet)?),
            leg,
        }))
    }

    fn quote(&self, leg: &Leg) -> Result<Terms> {
        terms(
            &[self.packed(leg.cartons)],
            self.channel(leg.channel),
            self.season(leg.dates.ship_on),
            self.params,
        )
    }

    /// 不含仓储费和低库存费的费用，用它算出的占用只会偏低。其余费用与具体日期无关，
    /// 逐箱查找时复用相同渠道、时段和箱数的费用，缓存满了仍按原公式计算。
    fn rough(&self, leg: &Leg, known: &mut Rough) -> Result<(Rc<Terms>, Rc<Cost>)> {
        let seasons = [leg.dates.ship_on, leg.dates.shelf_on].map(|day| self.season(day) as u8);
        let key = (leg.channel, seasons, leg.cartons);
        if let Some(found) = known.get(&key) {
            return Ok(found.clone());
        }
        let (stock, mut quiet) = (vec![leg.units.into()], Detail::quiet(self.params)?);
        let mut cost = self.stocked(leg, stock, leg.dates.arrive_on, &mut quiet)?;
        cost.fulfillment.amount -= cost.low_inventory.amount;
        cost.months.clear();
        let found = (Rc::new(self.quote(leg)?), Rc::new(cost));
        if known.len() < MAX_SCHEDULED_BATCHES {
            known.insert(key, found.clone());
        }
        Ok(found)
    }

    /// 按一条销量线的每日在库件数给一批货计价，`first` 是第 1 批的日期。
    pub fn price(&self, first: Dates, leg: &Leg, line: usize, detail: &mut Detail) -> Result<Cost> {
        let sold = &leg.sold[line];
        let units = Decimal::from(leg.units);
        // 签收后到开卖前整批在库，照付仓储费。
        let opened = add(first.shelf_on, sold.start as u32)?;
        let waiting = (opened - leg.dates.arrive_on).num_days() as usize;
        let mut levels = vec![units; waiting];
        levels.extend(&sold.stock);
        let received = first.arrive_on.min(leg.dates.arrive_on);
        self.stocked(leg, levels, received, detail)
    }

    /// 给一批货计价，`levels` 是到仓后每天开始时的在库件数，`received` 是店铺首次到货日。
    fn stocked(
        &self,
        leg: &Leg,
        levels: Vec<Decimal>,
        received: NaiveDate,
        detail: &mut Detail,
    ) -> Result<Cost> {
        let mut cost = self.input.cost.clone();
        cost.ship_on = leg.dates.ship_on;
        cost.cartons = vec![self.packed(leg.cartons)];
        cost.inventory = Inventory::Daily(levels);
        cost.seller.first_received_on = cost.seller.first_received_on.or(Some(received));
        price_batch(
            &cost,
            self.channel(leg.channel),
            self.season(leg.dates.ship_on),
            self.season(leg.dates.shelf_on),
            self.params,
            detail,
        )
    }

    /// 第 `index` 批上架当天，全部可售库存按这条线的日需求还能卖几天。
    pub fn cover(&self, steps: &[Rc<Step>], index: usize, line: usize) -> Decimal {
        let day = steps[index].leg.sold[line].start;
        let mut stock: Decimal = steps
            .iter()
            .map(|s| &s.leg.sold[line])
            .filter(|sold| sold.start <= day)
            .map(|sold| sold.left(day))
            .sum();
        let mut days = Decimal::ZERO;
        for demand in &self.demand[line][day..] {
            if stock <= *demand {
                return days + stock / demand;
            }
            stock -= demand;
            days += Decimal::ONE;
        }
        days
    }
}

/// 下单箱数。人指定的件数只向上取整箱；默认件数不足起订量时提高到起订量并提醒。
fn order(
    input: &FirstBatchInput,
    per_carton: u32,
    needed: Decimal,
) -> Result<(u32, Option<Issue>)> {
    let minimum = input.minimum_order.unwrap_or(0);
    let count = |units: u32| grouped(&units.to_string());
    let whole = |units: u32| {
        let cartons = units.div_ceil(per_carton);
        cartons
            .checked_mul(per_carton)
            .map(|total| (cartons, total))
            .ok_or_else(|| invalid("order_units", "下单件数过大"))
    };
    if let Some(units) = input.order_units {
        if units == 0 {
            return Err(invalid("order_units", "下单件数须为正数"));
        }
        let (cartons, total) = whole(units)?;
        if total < minimum {
            return Err(invalid(
                "order_units",
                &format!("下单 {} 件，低于起订量 {} 件", count(total), count(minimum)),
            ));
        }
        return Ok((cartons, None));
    }
    let needed = u32::try_from(needed).map_err(|_| invalid("sales", "首单件数过大"))?;
    let (cartons, total) = whole(needed)?;
    if total >= minimum {
        return Ok((cartons, None));
    }
    let (cartons, raised) = whole(minimum)?;
    let message = format!(
        "按销量只需 {} 件，不足起订量 {} 件，已提高到 {} 件",
        count(total),
        count(minimum),
        count(raised)
    );
    Ok((cartons, Some(Issue::note("minimum_order", None, message))))
}

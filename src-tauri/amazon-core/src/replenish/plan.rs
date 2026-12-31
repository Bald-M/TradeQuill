//! 把排好的批次汇总成方案：每批资金、资金曲线和检查项。
use std::rc::Rc;

use chrono::{Days, Months, NaiveDate};
use rust_decimal::{Decimal, RoundingStrategy};

use super::schedule::{add, Planner, Sold, Step, CONSERVATIVE, EXPECTED, OPTIMISTIC};
use super::{Batch, CashEvent, CashPoint, Issue, Plan, Split, StockOutDays, FUNDING_CAP};
use crate::cost::detail::{checked, invalid, Result};
use crate::cost::Season;
use crate::{Currency, Money};

pub(super) struct Cash {
    pub events: Vec<CashEvent>,
    pub curve: Vec<CashPoint>,
    pub peak: Decimal,
    pub peak_on: NaiveDate,
}

fn times(a: Decimal, b: Decimal) -> Result<Decimal> {
    checked(a.checked_mul(b))
}

fn plus(a: Decimal, b: Decimal) -> Result<Decimal> {
    checked(a.checked_add(b))
}

fn cents(amount: Decimal) -> Decimal {
    amount.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

fn cny(amount: Decimal) -> Money {
    Money::new(amount, Currency::Cny)
}

/// 说明文字里的金额：千分位，整数元不带小数。
pub(super) fn yuan(amount: Decimal) -> String {
    let text = format!("{:.2}", cents(amount));
    grouped(text.strip_suffix(".00").unwrap_or(&text))
}

/// 整数部分加千分位。
pub fn grouped(text: &str) -> String {
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    let mut out = String::new();
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    if !fraction.is_empty() {
        out.push('.');
        out.push_str(fraction);
    }
    out
}

/// 提醒文字里的天数和重量最多两位小数，按方向舍入，不会写出“28 天，低于 28 天”。
fn below(value: Decimal) -> Decimal {
    value
        .round_dp_with_strategy(2, RoundingStrategy::ToZero)
        .normalize()
}

fn above(value: Decimal) -> Decimal {
    value
        .round_dp_with_strategy(2, RoundingStrategy::AwayFromZero)
        .normalize()
}

fn event(
    on: NaiveDate,
    kind: &'static str,
    batch: Option<u32>,
    label: String,
    amount: Decimal,
) -> CashEvent {
    CashEvent {
        on,
        kind,
        batch,
        label,
        amount: cny(amount),
    }
}

impl Planner<'_> {
    /// 折人民币并落到分，每笔都能手工复核。
    fn to_cny(&self, money: Money) -> Result<Money> {
        let amount = match money.currency {
            Currency::Cny => money.amount,
            Currency::Usd => times(money.amount, self.fx.value)?,
        };
        // 先抹掉除以汇率留下的尾数，正好半分时才不会少一分。
        Ok(cny(cents(amount.round_dp(10))))
    }

    pub fn plan(&self, split: &[Decimal], steps: &[Rc<Step>]) -> Result<Plan> {
        let batches = (0..steps.len())
            .map(|index| self.batch(index, steps))
            .collect::<Result<Vec<_>>>()?;
        let cash = self.cash(&batches, steps, EXPECTED)?;
        let slow = self.cash(&batches, steps, CONSERVATIVE)?;
        let units = batches.iter().map(|b| b.units).sum();
        let average = |amount: fn(&Batch) -> Money| -> Result<Money> {
            let mut total = Decimal::ZERO;
            for batch in &batches {
                total = plus(total, times(amount(batch).amount, batch.units.into())?)?;
            }
            Ok(Money::new(total / Decimal::from(units), Currency::Usd))
        };
        let stock_out_days = StockOutDays {
            expected: stock_outs(steps, EXPECTED),
            optimistic: stock_outs(steps, OPTIMISTIC),
            conservative: stock_outs(steps, CONSERVATIVE),
        };
        Ok(Plan {
            split: split.to_vec(),
            units,
            complete: average(|b| b.complete)?,
            storage: average(|b| b.storage)?,
            peak: cny(cash.peak),
            peak_on: cash.peak_on,
            conservative_peak: cny(slow.peak),
            stock_out_days,
            issues: self.issues(steps, &batches, cash.peak, slow.peak, stock_out_days)?,
            batches,
        })
    }

    /// 首次结算前要付的钱已经超过上限：全部货款，加上已排各批在那之前的费用。后面的批次只会更多。
    pub fn over_before_payout(&self, split: &Split, steps: &[Rc<Step>]) -> bool {
        let paid = || {
            let payout = add(steps[0].leg.dates.shelf_on, self.rules.payout_days.n)?;
            let batches = (0..steps.len())
                .map(|index| self.batch(index, steps))
                .collect::<Result<Vec<_>>>()?;
            let mut paid = Decimal::ZERO;
            for event in self.payments(&batches)? {
                if event.on < payout {
                    paid -= event.amount.amount;
                }
            }
            for cartons in &split.cartons[steps.len()..] {
                let units = Decimal::from(cartons * self.carton.units);
                paid += cents(times(self.input.cost.product.purchase.amount, units)?);
            }
            Ok(paid)
        };
        let paid: Result<_> = paid();
        paid.is_ok_and(|paid| paid > self.rules.funding_cap.value)
    }

    fn batch(&self, index: usize, steps: &[Rc<Step>]) -> Result<Batch> {
        let Step { leg, cost, .. } = &*steps[index];
        let units = Decimal::from(leg.units);
        let total = |unit: Money| {
            let amount = times(unit.amount, units)?;
            self.to_cny(Money::new(amount, unit.currency))
        };
        let purchase = total(self.input.cost.product.purchase)?;
        let handling = total(cost.handling)?;
        let freight = self.to_cny(cost.freight.total)?;
        let duty = total(cost.duty)?;
        let placement = total(cost.placement)?;
        let mut funds = purchase;
        for part in [handling, freight, duty, placement] {
            funds.amount = plus(funds.amount, part.amount)?;
        }
        let sold_out_on = self.sold_out_on(steps, index, EXPECTED)?;
        let label_by = if self.input.cost.product.factory_labeled {
            None
        } else {
            Some(leg.dates.ship_on - Days::new(self.rules.handover_days.n.into()))
        };
        Ok(Batch {
            number: index as u32 + 1,
            channel: self.channel(leg.channel).to_string(),
            units: leg.units,
            cartons: leg.cartons,
            billable: cost.freight.billable,
            label_by,
            latest_ship_on: leg.latest,
            ship_on: leg.dates.ship_on,
            arrive_on: leg.dates.arrive_on,
            shelf_on: leg.dates.shelf_on,
            sold_out_on,
            days_to_sell: (sold_out_on - leg.dates.shelf_on).num_days() as u32,
            cover_days: self.cover(steps, index, EXPECTED).round_dp(2),
            purchase,
            handling,
            freight,
            duty,
            placement,
            funds,
            storage: cost.storage,
            complete: cost.complete,
        })
    }

    fn sold_out_on(&self, steps: &[Rc<Step>], index: usize, line: usize) -> Result<NaiveDate> {
        let days = steps[index].leg.sold[line].end();
        add(steps[0].leg.dates.shelf_on, days as u32)
    }

    /// 按发生日排好的每笔进出和累计占用。资金占用成本是机会成本，不是付款，不计入。
    pub fn cash(&self, batches: &[Batch], steps: &[Rc<Step>], line: usize) -> Result<Cash> {
        let mut events = self.payments(batches)?;
        events.extend(self.settlements(steps, line)?);
        events.retain(|event| !event.amount.amount.is_zero());
        events.sort_by_key(|event| event.on);

        let (mut curve, mut occupied) = (Vec::new(), Decimal::ZERO);
        let (mut peak, mut peak_on) = (Decimal::ZERO, self.input.cost.ship_on);
        for day in events.chunk_by(|a, b| a.on == b.on) {
            let (on, before) = (day[0].on, occupied);
            for event in day {
                occupied = checked(occupied.checked_sub(event.amount.amount))?;
            }
            if occupied != before {
                curve.push(CashPoint {
                    on,
                    occupied: cny(occupied),
                });
            }
            if occupied > peak {
                (peak, peak_on) = (occupied, on);
            }
        }
        Ok(Cash {
            events,
            curve,
            peak,
            peak_on,
        })
    }

    /// 下单日付定金，生产结束付尾款，发出日付国内处理费和头程，签收日付关税和入库配置费。
    fn payments(&self, batches: &[Batch]) -> Result<Vec<CashEvent>> {
        let mut goods = Decimal::ZERO;
        for batch in batches {
            goods = plus(goods, batch.purchase.amount)?;
        }
        let deposit = cents(times(goods, self.deposit_share.value)?);
        let ordered = self.input.cost.ship_on;
        let mut events = vec![
            event(ordered, "deposit", None, "采购定金".into(), -deposit),
            event(
                self.produced_on,
                "balance",
                None,
                "采购尾款".into(),
                deposit - goods,
            ),
        ];
        for batch in batches {
            for (on, kind, name, cost) in [
                (batch.ship_on, "handling", "国内处理费", batch.handling),
                (batch.ship_on, "freight", "头程", batch.freight),
                (batch.arrive_on, "duty", "关税", batch.duty),
                (batch.arrive_on, "placement", "入库配置费", batch.placement),
            ] {
                let label = format!("第 {} 批{name}", batch.number);
                events.push(event(on, kind, Some(batch.number), label, -cost.amount));
            }
        }
        Ok(events)
    }

    /// 开卖后每 `payout_days` 天结算一次，最后一次在全部卖完之后。
    /// 月仓储费在次月起的第一次结算里扣，卖完时剩下的并入最后一次。
    fn settlements(&self, steps: &[Rc<Step>], line: usize) -> Result<Vec<CashEvent>> {
        // 每件到账 = 售价 − 佣金 − 配送费（已含燃油和低库存费）− 广告。
        let price = self.input.cost.product.price.amount;
        let (mut sales, mut storage) = (Vec::new(), Vec::new());
        for step in steps {
            let cost = if line == CONSERVATIVE {
                &step.slow
            } else {
                &step.cost
            };
            let fees = plus(cost.commission.amount, cost.fulfillment.amount)?;
            let net = checked(price.checked_sub(plus(fees, self.ad_cost.value)?))?;
            sales.push((&step.leg.sold[line], net));
            for month in &cost.months {
                let due = month.month.checked_add_months(Months::new(1));
                let due = due.ok_or_else(|| invalid("ship_on", "排期日期超出可计算范围"))?;
                storage.push((due, month.total.amount));
            }
        }
        let launch = steps[0].leg.dates.shelf_on;
        let end = sales.iter().map(|(sold, _)| sold.end()).max().unwrap_or(0);
        let period = self.rules.payout_days.n as usize;
        let mut events = Vec::new();
        for (index, from) in (0..end).step_by(period).enumerate() {
            let to = from + period;
            let on = add(launch, to as u32)?;
            let mut net = Decimal::ZERO;
            for (sold, unit) in &sales {
                net = plus(net, times(sold.left(from) - sold.left(to), *unit)?)?;
            }
            for (_, fee) in storage.extract_if(.., |(due, _)| to >= end || *due <= on) {
                net = checked(net.checked_sub(fee))?;
            }
            let amount = self.to_cny(Money::new(net, Currency::Usd))?.amount;
            let label = format!("第 {} 次结算", index + 1);
            events.push(event(on, "settlement", None, label, amount));
        }
        Ok(events)
    }

    fn issues(
        &self,
        steps: &[Rc<Step>],
        batches: &[Batch],
        peak: Decimal,
        slow_peak: Decimal,
        stock_out_days: StockOutDays,
    ) -> Result<Vec<Issue>> {
        let mut issues = Vec::new();
        let cap = self.rules.funding_cap.value;
        if peak > cap {
            let message = format!(
                "资金占用最高 {} 元，超过上限 {} 元，超出 {} 元",
                yuan(peak),
                yuan(cap),
                yuan(peak - cap)
            );
            issues.push(Issue::block(FUNDING_CAP, None, message));
        }
        if slow_peak > cap {
            let message = format!(
                "保守销量下资金占用最高 {} 元，超过上限 {} 元",
                yuan(slow_peak),
                yuan(cap)
            );
            issues.push(Issue::note("conservative_peak", None, message));
        }
        for (index, batch) in batches.iter().enumerate() {
            self.batch_issues(steps, index, batch, &mut issues)?;
        }
        if stock_out_days.expected > 0 {
            let message = format!("正常销量下预计断货 {} 天", stock_out_days.expected);
            issues.push(Issue::note("stock_out", None, message));
        }
        issues.extend(self.notices.iter().cloned());
        // 上架不早于发货，任一批上架时已超出确认区间就要在排序前计入提醒。
        if let Some(until) = self
            .input
            .season_until
            .filter(|day| batches.iter().any(|b| b.shelf_on >= *day))
        {
            let season = match self.season(until) {
                Season::OffPeak => "淡季",
                Season::Peak => "旺季",
            };
            let message = format!(
                "淡旺季参数只确认到 {until} 之前，之后的批次暂按{season}估算，补录后要重新测算"
            );
            issues.push(Issue::note("season_assumed", None, message));
        }
        Ok(issues)
    }

    fn batch_issues(
        &self,
        steps: &[Rc<Step>],
        index: usize,
        batch: &Batch,
        issues: &mut Vec<Issue>,
    ) -> Result<()> {
        let rules = &self.rules;
        let Step { leg, quote, .. } = &*steps[index];
        let number = Some(batch.number);
        let name = format!("第 {} 批", batch.number);
        let limit = rules.sell_out_max_days.n;
        if batch.days_to_sell > limit {
            let days = batch.days_to_sell;
            let mut message = format!("{name}上架后 {days} 天才卖完，超过 {limit} 天");
            // 默认首单一次发完时，凑整箱多出的几件就会超期，不写明会像是销量算错了。
            let cover = rules.first_order_cover_days.n;
            if let Some(needed) = self.rounded.filter(|_| steps.len() == 1 && cover <= limit) {
                message += &format!(
                    "（首单按 {cover} 天销量 {} 件向上凑满整箱到 {} 件，多卖 {} 天）",
                    grouped(&needed.round_dp(2).normalize().to_string()),
                    grouped(&batch.units.to_string()),
                    days - cover
                );
            }
            issues.push(Issue::block("sell_out", number, message));
        }
        let days = (self.sold_out_on(steps, index, CONSERVATIVE)? - batch.shelf_on).num_days();
        if days > limit.into() {
            let message = format!("保守销量下{name}上架后 {days} 天才卖完，超过 {limit} 天");
            issues.push(Issue::note("conservative_sell_out", number, message));
        }
        if quote.measured < quote.minimum {
            let message = format!(
                "{name}计费量 {} {unit}，低于渠道 {} 的起运量 {} {unit}，按起运量收费",
                below(quote.measured),
                batch.channel,
                quote.minimum,
                unit = quote.unit
            );
            issues.push(Issue::note("minimum_billable", number, message));
        }
        let min = rules.cover_min_days.n;
        let cover = self.cover(steps, index, OPTIMISTIC);
        if index + 1 < steps.len() && cover < min.into() {
            let message = format!(
                "{name}上架当天按乐观销量只够卖 {} 天，低于 {min} 天，容易断货",
                below(cover)
            );
            issues.push(Issue::note("cover_low", number, message));
        }
        let max = rules.cover_max(batch.shelf_on).n;
        let cover = self.cover(steps, index, CONSERVATIVE);
        if cover > max.into() {
            let message = format!(
                "{name}上架当天按保守销量够卖 {} 天，高于 {max} 天，容易压货",
                above(cover)
            );
            issues.push(Issue::note("cover_high", number, message));
        }
        if let Some(latest) = leg.latest.filter(|day| *day < leg.earliest) {
            let message = format!(
                "{name}最晚应在 {latest} 发出，最早只能在 {} 发出，晚 {} 天",
                leg.earliest,
                (leg.earliest - latest).num_days()
            );
            issues.push(Issue::note("ship_late", number, message));
        } else if index > 0 && leg.latest.is_none() {
            let message = format!(
                "{name}缺少倒推最晚发出日所需的报价，按最早发出日 {} 发出，无法满足安全天数",
                leg.earliest
            );
            issues.push(Issue::note("ship_late", number, message));
        }
        if let Some(ended) = quote.source.effective_to.filter(|to| batch.ship_on >= *to) {
            let message = format!(
                "{name} {} 发出时，渠道 {} 的报价已于 {ended} 失效，发货前要重新询价",
                batch.ship_on, batch.channel
            );
            issues.push(Issue::note("quote_expired", number, message));
        }
        Ok(())
    }
}

/// 开卖后到最后一批上架前，当天开始时没有可售库存的天数。
fn stock_outs(steps: &[Rc<Step>], line: usize) -> u32 {
    let sold: Vec<&Sold> = steps.iter().map(|step| &step.leg.sold[line]).collect();
    let last = sold.iter().map(|s| s.start).max().unwrap_or(0);
    let stocked = |day: &usize| sold.iter().any(|s| (s.start..s.end()).contains(day));
    (0..last).filter(|day| !stocked(day)).count() as u32
}

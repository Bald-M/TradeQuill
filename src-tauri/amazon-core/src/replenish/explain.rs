//! 计算明细：汇总和资金进出在前，再列对比方案的汇总和各渠道的单价，
//! 最后逐批写推荐方案的排期、资金和成本。
use std::rc::Rc;

use chrono::NaiveDate;
use rust_decimal::Decimal;

use super::plan::grouped;
use super::schedule::{Planner, Step, CONSERVATIVE, EXPECTED};
use super::{Batch, Candidate, CashEvent, FirstBatch};
use crate::cost::detail::{invalid, Detail, Figure, Result};
use crate::cost::{price_batch, Inventory};
use crate::{BreakdownLine, Currency, ParamRef};

/// 一批货的成本明细，费用的参数出处按行名查。
type CostLines = Vec<BreakdownLine>;

fn refs(lines: &[BreakdownLine], item: &str) -> Vec<Rc<ParamRef>> {
    lines
        .iter()
        .find(|line| line.item.starts_with(item))
        .into_iter()
        .flat_map(|line| line.params.iter().cloned().map(Rc::new))
        .collect()
}

impl Planner<'_> {
    /// `until` 是比较过的方案里最晚的卖完日。
    pub fn explain(
        &self,
        result: &FirstBatch,
        best: &Candidate,
        alternatives: &[&Candidate],
        baseline: Option<&Candidate>,
        until: NaiveDate,
    ) -> Result<Vec<BreakdownLine>> {
        let (input, rules) = (self.input, &self.rules);
        let mut detail = Detail::new(self.params)?;
        for phase in &input.sales {
            detail.line(
                format!("上架后第 {} 天起正常日销", phase.from_day),
                &Figure::input(phase.daily_units),
                "件",
            );
        }
        detail.line("乐观销量倍数", &Figure::input(input.optimistic), "倍");
        detail.line("保守销量倍数", &Figure::input(input.conservative), "倍");
        let units = Figure::input(result.plan.units);
        if input.order_units.is_some() {
            detail.line("下单件数 = 指定件数凑整箱", &units, "件");
        } else {
            let days = &rules.first_order_cover_days;
            detail.line(
                format!("下单件数 = max(前 {} 天销量, 起订量) 凑整箱", days.n),
                &units.with(&days.refs),
                "件",
            );
        }
        let ready = self.ready()?;
        detail.line(
            format!(
                "可发货日 {} = 下单日 + 生产 + 到自己仓库 + 质检",
                self.ready_on
            ),
            &ready,
            "天",
        );
        for (label, limit) in [
            ("单批上架后卖完天数上限", &rules.sell_out_max_days),
            ("上架当天供货天数下限", &rules.cover_min_days),
            ("上架当天供货天数上限", &rules.cover_max_days),
            ("旺季月份供货天数上限", &rules.cover_max_days_peak),
            ("后续批次提前上架的安全天数", &rules.safety_days),
            ("签收到上架天数", &rules.receiving.days),
            ("旺季月份签收到上架天数", &rules.receiving.days_peak),
        ] {
            detail.line(label, &limit.figure(), "天");
        }
        detail.line("资金上限", &rules.funding_cap, "CNY");

        let costs = self.cost_lines(best)?;
        self.summary("", best, &costs, &mut detail)?;
        if let Some(units) = result.affordable_units {
            let units = Figure::input(units).with(&rules.funding_cap.refs);
            detail.line("不超资金上限的最大下单件数", &units, "件");
        }
        for event in &result.events {
            detail.line(
                format!("资金/{} {}", event.on, event.label),
                &self.sourced(event, best, &costs),
                "CNY",
            );
        }
        for other in alternatives.iter().filter(|c| !std::ptr::eq(**c, best)) {
            let prefix = format!("对比/{}/", other.plan.route());
            self.summary(&prefix, other, &self.cost_lines(other)?, &mut detail)?;
        }
        if let Some(baseline) = baseline {
            let prefix = format!(
                "对比/{} 件一次发出（{}）/",
                grouped(&baseline.plan.units.to_string()),
                baseline.plan.batches[0].channel
            );
            self.summary(&prefix, baseline, &self.cost_lines(baseline)?, &mut detail)?;
        }
        self.compared(until, &mut detail)?;

        // 后一批的排期由前面各批何时卖完决定，参数出处逐批累加。
        let mut known = ready;
        for ((batch, step), lines) in best.plan.batches.iter().zip(&best.steps).zip(costs) {
            known = self.batch_lines(batch, step, known, lines, &mut detail)?;
        }
        Ok(detail.lines)
    }

    /// 各渠道在排期够得着的日子会用到的报价各列一次单价。没选上的也写出处：它们变了，推荐就可能不同。
    fn compared(&self, until: NaiveDate, detail: &mut Detail) -> Result<()> {
        let ordered = self.input.cost.ship_on;
        let mut cost = self.input.cost.clone();
        cost.cartons = vec![self.packed(self.cartons)];
        cost.inventory = Inventory::HoldDays(0);
        let mut channels: Vec<_> = (0..cost.channels.len()).collect();
        channels.sort_by_key(|channel| self.channel(*channel));
        for index in channels {
            let channel = self.channel(index);
            for (season, quote) in self.calendars[index].quotes(ordered, until) {
                let mut lines = Detail::new(self.params)?;
                let quotes = &quote.params;
                let priced = price_batch(
                    &cost,
                    channel,
                    season,
                    season,
                    quotes,
                    self.params,
                    &mut lines,
                );
                // 缺费率的不列。
                if let Ok(priced) = priced {
                    let from = Some(quote.source.effective_from).filter(|from| *from > ordered);
                    let from = from.map_or(String::new(), |from| format!("（{from} 起的报价）"));
                    let price = Figure::input(priced.break_even.amount);
                    detail.line(
                        format!(
                            "对比/{channel}/{}{from}/盈亏平衡点 = 到岸成本 + FBA 配送费 + 佣金",
                            season.key()
                        ),
                        &price.with(&refs(&lines.lines, "盈亏平衡点")),
                        "USD",
                    );
                }
            }
        }
        Ok(())
    }

    /// 下单到可发货的天数。
    fn ready(&self) -> Result<Figure> {
        self.production
            .figure()
            .plus(&self.rules.own_warehouse_days.figure())?
            .plus(&self.rules.qc_days.figure())
    }

    fn cost_lines(&self, candidate: &Candidate) -> Result<Vec<CostLines>> {
        let first = candidate.steps[0].leg.dates;
        candidate
            .steps
            .iter()
            .map(|step| {
                let mut detail = Detail::new(self.params)?;
                self.price(first, &step.leg, EXPECTED, &mut detail)?;
                Ok(detail.lines)
            })
            .collect()
    }

    /// 一个方案的最高占用、单件成本和断货天数。
    fn summary(
        &self,
        prefix: &str,
        candidate: &Candidate,
        costs: &[CostLines],
        detail: &mut Detail,
    ) -> Result<()> {
        let plan = &candidate.plan;
        for (line, label) in [
            (EXPECTED, "资金占用最高点"),
            (CONSERVATIVE, "保守销量下资金占用最高点"),
        ] {
            let cash = self.cash(&plan.batches, &candidate.steps, line)?;
            let mut peak = Figure::input(cash.peak);
            for event in cash.events.iter().filter(|e| e.on <= cash.peak_on) {
                peak = peak.with(&self.sourced(event, candidate, costs).refs);
            }
            let item = format!("{prefix}{label} {} = 累计净流出的最大值", cash.peak_on);
            detail.line(item, &peak, "CNY");
        }
        for (item, amount) in [
            ("单件完整成本", plan.complete),
            ("单件在库成本", plan.storage),
        ] {
            let average = costs
                .iter()
                .fold(Figure::input(amount.amount), |sum, lines| {
                    sum.with(&refs(lines, item))
                });
            let item = format!("{prefix}{item} = Σ(各批{item} × 件数) ÷ 总件数");
            detail.line(item, &average, "USD");
        }
        let days = plan.stock_out_days;
        for (label, days) in [
            ("正常", days.expected),
            ("乐观", days.optimistic),
            ("保守", days.conservative),
        ] {
            let item = format!("{prefix}{label}销量断货天数");
            detail.line(item, &Figure::input(days), "天");
        }
        Ok(())
    }

    /// 给一笔资金进出补上参数出处。
    fn sourced(&self, event: &CashEvent, candidate: &Candidate, costs: &[CostLines]) -> Figure {
        let amount = Figure::input(event.amount.amount);
        if let Some(number) = event.batch {
            let index = number as usize - 1;
            return amount.with(&self.part(event.kind, &candidate.steps[index], &costs[index]));
        }
        if event.kind != "settlement" {
            return amount.with(&self.deposit_share.refs);
        }
        let mut amount = amount
            .with(&self.rules.payout_days.refs)
            .with(&self.ad_cost.refs)
            .with(&self.fx.refs);
        for (batch, lines) in candidate.plan.batches.iter().zip(costs) {
            if batch.shelf_on < event.on {
                amount = amount
                    .with(&refs(lines, "佣金"))
                    .with(&refs(lines, "FBA 配送费"));
            }
            if batch.arrive_on < event.on {
                amount = amount.with(&refs(lines, "单件在库成本"));
            }
        }
        amount
    }

    /// 一批货某项付款的参数出处。货款和国内处理费是直接输入的人民币金额，没有参数。
    fn part(&self, kind: &str, step: &Step, lines: &[BreakdownLine]) -> Vec<Rc<ParamRef>> {
        let (item, currency) = match kind {
            "freight" => ("头程总额", step.cost.freight.total.currency),
            "duty" => ("关税", Currency::Usd),
            "placement" => ("单件入库配置费", Currency::Usd),
            _ => return Vec::new(),
        };
        let part = Figure::input(0).with(&refs(lines, item));
        match currency {
            Currency::Usd => part.with(&self.fx.refs).refs,
            Currency::Cny => part.refs,
        }
    }

    /// 日期都换成距下单的天数，出处随排期逐步累加，返回给下一批接着用。
    fn batch_lines(
        &self,
        batch: &Batch,
        step: &Step,
        known: Figure,
        lines: CostLines,
        detail: &mut Detail,
    ) -> Result<Figure> {
        let (rules, leg) = (&self.rules, &step.leg);
        let prefix = format!("第 {} 批/", batch.number);
        let units = Figure::sourced(batch.units, &rules.splits_ref);
        detail.line(
            format!(
                "{prefix}件数 = {} 箱 × 每箱 {} 件",
                batch.cartons, self.carton.units
            ),
            &units,
            "件",
        );
        let ordered = self.input.cost.ship_on;
        let mut day = |item: String, on: chrono::NaiveDate, figure: &Figure| {
            let mut figure = figure.clone();
            figure.value = Decimal::from((on - ordered).num_days());
            detail.line(format!("{prefix}{item}，距下单"), &figure, "天");
        };
        let mut earliest = self.ready()?.with(&rules.handover_days.refs);
        if !self.input.cost.product.factory_labeled {
            earliest = earliest
                .with(&rules.labeling_units_per_day.refs)
                .with(&rules.labeling_margin_days.refs);
        }
        day(
            format!("最早发出日 {} = 可发货日 + 贴标 + 送货代", leg.earliest),
            leg.earliest,
            &earliest,
        );
        let mut known = known
            .with(&earliest.refs)
            .with(&[Rc::new(step.quote.source.clone())])
            .with(&rules.receiving.refs(batch.arrive_on));
        if let Some(latest) = leg.latest {
            known = known.with(&rules.safety_days.refs);
            let item = format!(
                "最晚发出日 {latest} = 比前面各批按乐观销量卖完早 {} 天上架",
                rules.safety_days.n
            );
            day(item, latest, &known);
        }
        day(
            format!(
                "上架日 {} = {} 发出 + 时效 {} 天 + 上架 {} 天",
                batch.shelf_on,
                batch.ship_on,
                leg.dates.transit_days,
                rules.receiving.after(batch.arrive_on).n
            ),
            batch.shelf_on,
            &known,
        );
        if let Some(shelf_by) = leg.shelf_by.filter(|_| leg.latest.is_some()) {
            let latest = self.calendars[leg.channel].latest(shelf_by);
            for mut line in latest.map_err(|reason| invalid("ship_on", &reason))?.lines {
                line.item.insert_str(0, &prefix);
                // 下单前就失效的报价不能作为这次计算的依据，说明里写着它是哪天的。
                line.params
                    .retain(|source| source.effective_to.is_none_or(|end| ordered < end));
                detail.lines.push(line);
            }
        }
        for (item, value) in [
            (
                format!("上架后卖完天数 = 卖完日 {} − 上架日", batch.sold_out_on),
                batch.days_to_sell.into(),
            ),
            ("上架当天供货天数".to_string(), batch.cover_days),
        ] {
            let figure = Figure::input(value).with(&known.refs);
            detail.line(format!("{prefix}{item}"), &figure, "天");
        }

        let mut funds = Figure::input(batch.funds.amount);
        for (kind, name, amount) in [
            ("purchase", "货款", batch.purchase),
            ("handling", "国内处理费", batch.handling),
            ("freight", "头程", batch.freight),
            ("duty", "关税", batch.duty),
            ("placement", "入库配置费", batch.placement),
        ] {
            let part = Figure::input(amount.amount).with(&self.part(kind, step, &lines));
            funds = funds.with(&part.refs);
            detail.line(format!("{prefix}本批{name}"), &part, "CNY");
        }
        detail.line(
            format!("{prefix}本批资金 = 货款 + 国内处理费 + 头程 + 关税 + 入库配置费"),
            &funds,
            "CNY",
        );
        for mut line in lines {
            // 压款按成本方案的日销和周转天数估算，和这里的资金曲线口径不同。
            if !line.item.starts_with("压款") {
                line.item.insert_str(0, &prefix);
                detail.lines.push(line);
            }
        }
        Ok(known)
    }
}

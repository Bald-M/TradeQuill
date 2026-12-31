//! 方案的对外形状。计算记录的 `output` 与界面、Agent 看到的是同一份结构；
//! 金额和数量是十进制文本，不经过浮点；日期是本地日期 YYYY-MM-DD。

use amazon_core::cost::{Billed, Season};
use amazon_core::replenish as core;
use amazon_core::replenish::{grouped, SeasonFrom};
use amazon_core::{Money, ParamRef};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::input::Defaults;
use crate::shortlist::{LineView, ParamRefView};
use crate::tasks::Stage;

pub(super) fn text(value: Decimal) -> String {
    value.normalize().to_string()
}

/// 参数里的取值和界面上的说法。
pub(super) fn season_text(season: Season) -> (&'static str, &'static str) {
    match season {
        Season::OffPeak => ("off_peak", "淡季"),
        Season::Peak => ("peak", "旺季"),
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Amount {
    pub amount: String,
    /// CNY 或 USD。
    pub currency: String,
}

impl From<Money> for Amount {
    fn from(money: Money) -> Self {
        Self {
            amount: text(money.amount),
            currency: money.currency.to_string(),
        }
    }
}

/// 计费量。按体积计费的渠道是立方米，不能当成公斤。
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Billable {
    pub value: String,
    /// kg 或 m³。
    pub unit: String,
}

impl From<Billed> for Billable {
    fn from(billed: Billed) -> Self {
        let (value, unit) = match billed {
            Billed::Kg(value) => (value, "kg"),
            Billed::M3(value) => (value, "m³"),
        };
        Self {
            value: text(value),
            unit: unit.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub code: String,
    /// 有阻止项就不能定款，其余只提醒。
    pub blocking: bool,
    /// 为空表示整个方案。
    pub batch: Option<u32>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Batch {
    pub number: u32,
    pub channel: String,
    pub units: u32,
    pub cartons: u32,
    pub billable: Billable,
    pub label_by: Option<String>,
    pub latest_ship_on: Option<String>,
    pub ship_on: String,
    pub arrive_on: String,
    pub shelf_on: String,
    pub sold_out_on: String,
    pub days_to_sell: u32,
    pub cover_days: String,
    pub purchase: Amount,
    pub handling: Amount,
    pub freight: Amount,
    pub duty: Amount,
    pub placement: Amount,
    pub funds: Amount,
    pub storage_per_unit: Amount,
    pub complete_per_unit: Amount,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StockOutDays {
    pub expected: u32,
    pub optimistic: u32,
    pub conservative: u32,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub split: Vec<String>,
    pub units: u32,
    pub batches: Vec<Batch>,
    /// 已含预计在库仓储费。
    pub complete_per_unit: Amount,
    pub storage_per_unit: Amount,
    pub peak: Amount,
    pub peak_on: String,
    pub conservative_peak: Amount,
    pub stock_out_days: StockOutDays,
    pub issues: Vec<Issue>,
}

impl Plan {
    /// 阻止定款的原因，逐条列出。
    pub(super) fn blocking(&self) -> Vec<String> {
        let blocking = self.issues.iter().filter(|issue| issue.blocking);
        blocking.map(|issue| issue.message.clone()).collect()
    }

    /// 走法：各批的渠道和件数。日期和金额随下单日变，不算在内。
    pub(super) fn route(&self) -> Vec<(&str, u32)> {
        let legs = self.batches.iter();
        legs.map(|b| (b.channel.as_str(), b.units)).collect()
    }

    pub(super) fn route_text(&self) -> String {
        let count = |units: u32| grouped(&units.to_string());
        let legs = self.route().into_iter();
        let legs: Vec<_> = legs
            .map(|(channel, units)| format!("{channel} {} 件", count(units)))
            .collect();
        format!(
            "{} 件分 {} 批（{}）",
            count(self.units),
            legs.len(),
            legs.join("、")
        )
    }
}

/// 资金占用，人民币，只在变化日给点。
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Occupied {
    pub on: String,
    pub occupied: String,
}

/// 一笔进出，人民币，正数为流入，负数为流出。
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Event {
    pub on: String,
    pub kind: String,
    pub label: String,
    pub amount: String,
}

/// 计算结果，原样存进计算记录的 `output`。
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub order_on: String,
    pub ready_on: String,
    pub cap: Amount,
    pub finalizable: bool,
    pub affordable_units: Option<u32>,
    pub plan: Plan,
    pub alternatives: Vec<Plan>,
    pub baseline: Plan,
    pub cash: Vec<Occupied>,
    pub events: Vec<Event>,
    pub suggestions: Vec<String>,
    pub skipped: Vec<String>,
}

fn batch(batch: &core::Batch) -> Batch {
    Batch {
        number: batch.number,
        channel: batch.channel.clone(),
        units: batch.units,
        cartons: batch.cartons,
        billable: batch.billable.into(),
        label_by: batch.label_by.map(|day| day.to_string()),
        latest_ship_on: batch.latest_ship_on.map(|day| day.to_string()),
        ship_on: batch.ship_on.to_string(),
        arrive_on: batch.arrive_on.to_string(),
        shelf_on: batch.shelf_on.to_string(),
        sold_out_on: batch.sold_out_on.to_string(),
        days_to_sell: batch.days_to_sell,
        cover_days: text(batch.cover_days),
        purchase: batch.purchase.into(),
        handling: batch.handling.into(),
        freight: batch.freight.into(),
        duty: batch.duty.into(),
        placement: batch.placement.into(),
        funds: batch.funds.into(),
        storage_per_unit: batch.storage.into(),
        complete_per_unit: batch.complete.into(),
    }
}

/// 淡旺季参数没有覆盖到这个方案的发货或上架日时，写明后面是沿用的。
fn season_note(plan: &core::Plan, until: Option<NaiveDate>, last: Season) -> Option<Issue> {
    let until = until?;
    let later = |b: &core::Batch| b.ship_on.max(b.shelf_on) >= until;
    plan.batches.iter().any(later).then(|| Issue {
        code: "season_assumed".into(),
        blocking: false,
        batch: None,
        message: format!(
            "淡旺季参数只确认到 {until} 之前，之后的批次暂按{}估算，补录后要重新测算",
            season_text(last).1
        ),
    })
}

impl Outcome {
    /// `season` 是淡旺季参数没有覆盖到的第一天和沿用的时段。
    pub(super) fn new(result: &core::FirstBatch, season: (Option<NaiveDate>, Season)) -> Self {
        let plan = |plan: &core::Plan| Plan {
            split: plan.split.iter().copied().map(text).collect(),
            units: plan.units,
            batches: plan.batches.iter().map(batch).collect(),
            complete_per_unit: plan.complete.into(),
            storage_per_unit: plan.storage.into(),
            peak: plan.peak.into(),
            peak_on: plan.peak_on.to_string(),
            conservative_peak: plan.conservative_peak.into(),
            stock_out_days: StockOutDays {
                expected: plan.stock_out_days.expected,
                optimistic: plan.stock_out_days.optimistic,
                conservative: plan.stock_out_days.conservative,
            },
            issues: plan
                .issues
                .iter()
                .map(|issue| Issue {
                    code: issue.code.into(),
                    blocking: issue.blocking,
                    batch: issue.batch,
                    message: issue.message.clone(),
                })
                .chain(season_note(plan, season.0, season.1))
                .collect(),
        };
        Self {
            order_on: result.order_on.to_string(),
            ready_on: result.ready_on.to_string(),
            cap: result.cap.into(),
            finalizable: result.finalizable,
            affordable_units: result.affordable_units,
            plan: plan(&result.plan),
            alternatives: result.alternatives.iter().map(plan).collect(),
            baseline: plan(&result.baseline),
            cash: result
                .cash
                .iter()
                .map(|point| Occupied {
                    on: point.on.to_string(),
                    occupied: text(point.occupied.amount),
                })
                .collect(),
            events: result
                .events
                .iter()
                .map(|event| Event {
                    on: event.on.to_string(),
                    kind: event.kind.into(),
                    label: event.label.clone(),
                    amount: text(event.amount.amount),
                })
                .collect(),
            suggestions: result.suggestions.clone(),
            skipped: result.skipped.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    Evidence,
    Param,
    /// 按规则推算。
    Rule,
    /// 人工填写，只在这次计算里有效。
    Manual,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanInput {
    pub label: String,
    pub value: String,
    pub unit: String,
    pub origin: Origin,
    pub reference: Option<ParamRefView>,
    pub evidence_id: Option<String>,
}

/// 一段淡旺季。未来才开始的时段不能进参数引用（引用要求在计算日有效），所以记在输入里。
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub(super) struct SeasonView {
    from: String,
    season: String,
    pub reference: ParamRefView,
}

impl From<&(SeasonFrom, ParamRef)> for SeasonView {
    fn from((segment, reference): &(SeasonFrom, ParamRef)) -> Self {
        Self {
            from: segment.from.to_string(),
            season: season_text(segment.season).0.into(),
            reference: reference.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirstBatch {
    /// 只有保存过的方案才有计算编号、时间和操作人。
    pub calculation_id: Option<String>,
    pub calculated_at: Option<String>,
    pub calculated_by: Option<String>,
    /// 所用参数或证据已经不是现在这一版。产品已定款或任务已结束时不再判断，一律为 `false`。
    pub stale: bool,
    pub stale_reason: Option<String>,
    #[serde(flatten)]
    pub outcome: Outcome,
    pub inputs: Vec<PlanInput>,
    pub lines: Vec<LineView>,
}

/// 最近一次人保存的方案的摘要，列表、简化表和报告共用。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Brief {
    pub calculation_id: String,
    pub calculated_at: String,
    pub units: u32,
    pub batches: usize,
    pub peak: Amount,
    /// 已含预计在库仓储费。
    pub complete_per_unit: Amount,
    pub finalizable: bool,
    pub stale: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub candidate_id: String,
    pub task_id: String,
    pub task_title: String,
    pub stage: Stage,
    pub asin: String,
    pub title: Option<String>,
    pub latest: Option<Brief>,
}

/// 页码从 1 开始。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub entries: Vec<Entry>,
    pub total: u32,
    pub page: u32,
    pub page_size: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detail {
    pub entry: Entry,
    /// 产品已定款或任务已结束、不能再保存方案的原因，这时只供查看。
    pub closed_reason: Option<&'static str>,
    pub can_load_rules: bool,
    /// 缺哪些证据或参数。不为空时不能测算。
    pub missing: Vec<String>,
    pub defaults: Defaults,
    pub latest: Option<FirstBatch>,
}

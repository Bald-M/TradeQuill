//! 需求 02 第 3–6 节。用计划发货日的同一份快照并排试算淡、旺季，
//! 两列都按各自渠道的到仓日期计算实际跨过的仓储月份。

pub(crate) mod detail;
mod fba;
pub(crate) mod freight;
mod storage;
use detail::{fraction, invalid, table, Detail, Figure};
use std::collections::BTreeSet;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Deserialize;

use crate::{
    Breakdown, Calculation, CoreError, Currency, Dimensions, Money, ParamSnapshot, Weight,
};

/// 与试算共用同一套表结构和分档校验。录入时没有产品、装箱或发货计划。
pub fn validate_rate(table: &str, value: &serde_json::Value) -> Result<(), &'static str> {
    // serde 还能按位置把数组读成结构体。原始 JSON 会交给桌面端展示，
    // 所以先限定所有记录的对象形状，再用引擎核对字段、精度和取值。
    let records = |v: &serde_json::Value| {
        v.as_array()
            .is_some_and(|rows| rows.iter().all(serde_json::Value::is_object))
    };
    let shape = match table {
        "freight_quote" => {
            value.is_object()
                && records(&value["bands"])
                && (value["billing"].is_string() || value["billing"]["kg"].is_object())
        }
        "fba_fulfillment_fee" => {
            records(value)
                && value.as_array().is_some_and(|bands| {
                    bands
                        .iter()
                        .all(|b| b["step"].is_null() || b["step"].is_object())
                })
        }
        "storage_monthly" => {
            value.is_object()
                && value["utilization"].is_object()
                && records(&value["utilization"]["bands"])
                && records(&value["aged"])
        }
        _ => return Err("不支持的物流费率表。"),
    };
    if !shape {
        return Err("请按指定字段填写费率与档位。");
    }
    match table {
        "freight_quote" => freight::validate_quote(value),
        "fba_fulfillment_fee" => fba::validate_delivery(value),
        "storage_monthly" => storage::validate_schedule(value),
        _ => Err("不支持的物流费率表。"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Season {
    OffPeak,
    Peak,
}

#[derive(Debug, Clone)]
pub struct CostInput {
    pub ship_on: NaiveDate,
    /// 每个键标识一份货代、目的地、渠道组合。
    pub channels: Vec<String>,
    pub product: Product,
    pub cartons: Vec<Carton>,
    pub placement: String,
    pub seller: Seller,
    pub inventory: Inventory,
    pub daily_sales: Decimal,
    pub turnover_days: u32,
}

#[derive(Debug, Clone)]
pub struct Product {
    /// 已包装的单件尺寸和重量，外箱另计。
    pub dimensions: Dimensions,
    pub weight: Weight,
    pub price: Money,
    pub fee_group: String,
    pub category: String,
    pub purchase: Money,
    pub boxing: Money,
    pub labeling_and_packing: Money,
    pub factory_labeled: bool,
    /// 仅不包税渠道需要单件申报信息。
    pub customs: Option<Declaration>,
}

#[derive(Debug, Clone)]
pub struct Declaration {
    pub hts: String,
    pub value: Money,
}

#[derive(Debug, Clone, Copy)]
pub struct Carton {
    /// 同一规格的箱数、每箱件数、外箱尺寸、每箱毛重。
    pub count: u32,
    pub units: u32,
    pub dimensions: Dimensions,
    pub gross_weight: Weight,
}

#[derive(Debug, Clone, Copy)]
pub struct Seller {
    pub professional: bool,
    /// 首批入仓时留空，以本次到仓日为首件接收日。
    pub first_received_on: Option<NaiveDate>,
    pub daily_volume_ft3: Decimal,
    pub utilization_weeks: Decimal,
    /// 该 FNSKU 短期、长期的历史供货天数。
    pub supply_days_30: Decimal,
    pub supply_days_90: Decimal,
}

#[derive(Debug, Clone)]
pub enum Inventory {
    /// 每件均按预计在库天数计算。
    HoldDays(u16),
    /// 从到仓日开始按日销逐日扣减，直至售罄。
    SellThrough,
    /// 从到仓日起，每天开始时这批货的在库件数。
    Daily(Vec<Decimal>),
}

#[derive(Debug, PartialEq)]
pub struct CostMatrix {
    pub warnings: Vec<String>,
    pub planned_season: Season,
    pub rows: Vec<ChannelCosts>,
}

#[derive(Debug, PartialEq)]
pub struct ChannelCosts {
    pub channel: String,
    pub off_peak: Result<Cost, CoreError>,
    pub peak: Result<Cost, CoreError>,
}

#[derive(Debug, PartialEq)]
pub struct Cost {
    /// 每月为整批金额，storage 为按发货总件数分摊的单件金额。
    pub months: Vec<StorageMonth>,
    pub storage: Money,
    pub placement: Money,
    pub low_inventory: Money,
    pub freight: Freight,
    pub duty: Money,
    pub size_tier: String,
    pub shipping_weight_lb: Decimal,
    pub low_price: bool,
    /// 依重量档和续重计算的配送费，尚未加燃油和低库存水平费。
    pub base_fulfillment: Money,
    pub fulfillment: Money,
    pub fuel: Money,
    pub commission: Money,
    pub handling: Money,
    pub landed: Money,
    pub break_even: Money,
    pub gross_profit: Money,
    pub gross_margin: Decimal,
    pub roi: Decimal,
    pub capital_cost: Money,
    pub complete: Money,
    pub cash_tied: Money,
    pub purchase_ceiling: Money,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Billed {
    Kg(Decimal),
    M3(Decimal),
}

#[derive(Debug, PartialEq)]
pub struct Freight {
    pub billable: Billed,
    pub total: Money,
    pub per_unit: Money,
    pub transit_days: u32,
    pub arrival_on: NaiveDate,
}

#[derive(Debug, PartialEq)]
pub struct StorageMonth {
    pub month: NaiveDate,
    pub average_units: Decimal,
    pub base: Money,
    pub utilization: Money,
    pub aged: Money,
    pub total: Money,
}

impl Season {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::OffPeak => "off_peak",
            Self::Peak => "peak",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::OffPeak => "淡季",
            Self::Peak => "旺季",
        }
    }
}

pub(crate) fn validate(input: &CostInput) -> Result<(), CoreError> {
    let mut seen = BTreeSet::new();
    if input.channels.is_empty()
        || input
            .channels
            .iter()
            .any(|c| c.trim().is_empty() || !seen.insert(c))
    {
        return Err(invalid("channels", "须指定渠道，渠道键不能为空或重复"));
    }
    if input.daily_sales < Decimal::ZERO
        || (matches!(input.inventory, Inventory::SellThrough) && input.daily_sales.is_zero())
    {
        return Err(invalid(
            "daily_sales",
            "日销不能为负，按日销推算库存时须为正",
        ));
    }
    let seller = &input.seller;
    if [
        seller.daily_volume_ft3,
        seller.utilization_weeks,
        seller.supply_days_30,
        seller.supply_days_90,
    ]
    .iter()
    .any(|n| *n < Decimal::ZERO)
    {
        return Err(invalid(
            "seller",
            "日均占用、利用率周数和历史供货天数不能为负",
        ));
    }
    let p = &input.product;
    if p.price.currency != Currency::Usd || p.price.amount <= Decimal::ZERO {
        return Err(invalid("price", "售价须为正数且币种为 USD"));
    }
    if p.fee_group.trim().is_empty()
        || p.category.trim().is_empty()
        || input.placement.trim().is_empty()
    {
        return Err(invalid("product", "配送费组、类目和入库拆分方案不能为空"));
    }
    for (field, money) in [
        ("purchase", p.purchase),
        ("boxing", p.boxing),
        ("labeling_and_packing", p.labeling_and_packing),
    ] {
        if money.currency != Currency::Cny || money.amount < Decimal::ZERO {
            return Err(invalid(field, "单件采购及处理费须为非负 CNY 金额"));
        }
    }
    Ok(())
}

/// 只保存两列共用的值。报价、税费和实际在库时间都要按单元格重新取值。
struct Plan<'a> {
    input: &'a CostInput,
    params: &'a ParamSnapshot,
    units: u32,
    package: fba::Package,
    handling: Money,
    domestic: Figure,
    commission: Figure,
    placement: Figure,
    monthly_rate: Figure,
    purchase_share: Figure,
}

impl<'a> Plan<'a> {
    /// 矩阵和单批共用。公共明细按计算顺序写出，另返回箱规提醒。
    fn new(
        input: &'a CostInput,
        params: &'a ParamSnapshot,
        detail: &mut Detail,
    ) -> Result<(Self, Vec<String>), CoreError> {
        let product = &input.product;
        detail.line("快照汇率", &detail.fx.clone(), "CNY/USD");
        let package = fba::classify(product.dimensions, product.weight, params, detail)?;
        let commission = Figure::input(product.price.amount).times(&fraction(
            params,
            "referral_rate",
            &product.category,
        )?)?;
        detail.money("佣金 = 售价 × 类目佣金率", &commission, Currency::Usd)?;
        let mut handling = Figure::input(product.boxing.amount);
        if !product.factory_labeled {
            handling = handling.plus(&Figure::input(product.labeling_and_packing.amount))?;
        }
        let domestic = handling.plus(&Figure::input(product.purchase.amount))?;
        let handling = detail.money(
            "国内处理费 = 装箱 + 非工厂代贴标时的贴标包装",
            &handling,
            Currency::Cny,
        )?;
        let (units, warnings) = freight::check_cartons(&input.cartons, params, detail)?;
        let plan = Self {
            input,
            params,
            units,
            placement: fba::weight_fee(&package, "inbound_placement", &input.placement, params)?,
            package,
            handling,
            domestic,
            commission,
            monthly_rate: fraction(params, "cost_rule", "capital_monthly_rate")?,
            purchase_share: fraction(params, "cost_rule", "purchase_share")?,
        };
        Ok((plan, warnings))
    }

    /// 头程按发货日所在时段，FBA 配送费按上架日所在时段。报价取自 `quotes`。
    fn calculate(
        &self,
        channel: &str,
        freight: Season,
        sale: Season,
        quotes: &ParamSnapshot,
        detail: &mut Detail,
    ) -> Result<Cost, CoreError> {
        let input = self.input;
        let product = &input.product;
        let shipment = freight::ship(
            input,
            self.units,
            channel,
            freight,
            quotes,
            self.params,
            detail,
        )?;
        let fees = fba::fees(product, &self.package, sale, self.params, detail)?;
        let low_inventory = fba::low_inventory(
            input,
            self.units,
            &self.package,
            &shipment,
            self.params,
            detail,
        )?;
        let fulfillment = fees.base.plus(&fees.fuel)?.plus(&low_inventory)?;
        let storage = storage::calculate(
            input,
            self.units,
            &self.package,
            &shipment,
            self.params,
            detail,
        )?;

        // 先合计同币种的采购和头程，避免将循环小数的汇率换算结果反复相加。
        let price = Figure::input(product.price.amount);
        let before_duty = match shipment.freight.per_unit.currency {
            Currency::Cny => self
                .domestic
                .plus(&shipment.per_unit)?
                .divided_by(&detail.fx)?,
            Currency::Usd => self
                .domestic
                .divided_by(&detail.fx)?
                .plus(&shipment.per_unit)?,
        };
        let landed = before_duty.plus(&shipment.duty)?;
        if landed.value.is_zero() {
            return Err(invalid("landed", "到岸成本为零，无法计算 ROI"));
        }
        let break_even = landed.plus(&fulfillment)?.plus(&self.commission)?;
        let gross = price.minus(&break_even)?;
        let margin = gross.divided_by(&price)?;
        let roi = gross.divided_by(&landed)?;
        let capital = landed
            .times(&self.monthly_rate)?
            .times(&storage.unit_months)?;
        let complete = break_even
            .plus(&storage.per_unit)?
            .plus(&self.placement)?
            .plus(&capital)?;
        let cash = landed
            .times(&detail.fx)?
            .times(&Figure::input(input.daily_sales))?
            .times(&Figure::input(input.turnover_days))?;
        let budget = price
            .times(&self.purchase_share)?
            .minus(&fulfillment)?
            .minus(&shipment.duty)?;
        let ceiling = match shipment.freight.per_unit.currency {
            Currency::Cny => budget.times(&detail.fx)?.minus(&shipment.per_unit)?,
            Currency::Usd => budget.minus(&shipment.per_unit)?.times(&detail.fx)?,
        };
        detail.line("毛利率 = 毛利 ÷ 售价", &margin, "比例");
        detail.line("ROI = 毛利 ÷ 到岸成本", &roi, "比例");
        detail.line(
            "单件在库月数 = Σ 月平均库存 ÷ 总件数",
            &storage.unit_months,
            "月",
        );
        Ok(Cost {
            months: storage.months,
            storage: detail.money(
                "单件在库成本 = Σ 月仓储合计 ÷ 总件数",
                &storage.per_unit,
                Currency::Usd,
            )?,
            placement: detail.money(
                "单件入库配置费 = 拆分方案按计费重查档",
                &self.placement,
                Currency::Usd,
            )?,
            low_inventory: detail.money(
                "低库存水平费 = 非豁免出库件数 × 低库存档单价 ÷ 总件数",
                &low_inventory,
                Currency::Usd,
            )?,
            freight: shipment.freight,
            duty: detail.money(
                "关税 = 包税为 0，否则单件申报货值 × HTS 综合税率",
                &shipment.duty,
                Currency::Usd,
            )?,
            size_tier: self.package.tier.clone(),
            shipping_weight_lb: self.package.weight.value,
            low_price: fees.low_price,
            base_fulfillment: detail.money(
                "计阶后配送费 = 基础费 + 续重费",
                &fees.base,
                Currency::Usd,
            )?,
            fulfillment: detail.money(
                "FBA 配送费 = 基础费 + 续重费 + 燃油附加费 + 低库存水平费",
                &fulfillment,
                Currency::Usd,
            )?,
            fuel: detail.money(
                "燃油附加费 = 计阶后配送费 × 附加费率",
                &fees.fuel,
                Currency::Usd,
            )?,
            commission: Money::new(self.commission.value, Currency::Usd),
            handling: self.handling,
            landed: detail.money(
                "到岸成本 = 采购 + 国内处理费 + 头程 + 关税",
                &landed,
                Currency::Usd,
            )?,
            break_even: detail.money(
                "盈亏平衡点 = 到岸成本 + FBA 配送费 + 佣金",
                &break_even,
                Currency::Usd,
            )?,
            gross_profit: detail.money("毛利 = 售价 − 盈亏平衡点", &gross, Currency::Usd)?,
            gross_margin: margin.value,
            roi: roi.value,
            capital_cost: detail.money(
                "资金占用成本 = 到岸成本 × 月利率 × 单件在库月数",
                &capital,
                Currency::Usd,
            )?,
            complete: detail.money(
                "单件完整成本 = 盈亏平衡点 + 单件在库成本 + 入库配置费 + 资金占用成本",
                &complete,
                Currency::Usd,
            )?,
            cash_tied: detail.money(
                "压款 = 到岸成本折人民币 × 日销 × 周转天数",
                &cash,
                Currency::Cny,
            )?,
            purchase_ceiling: detail.money(
                "采购价上限 = (售价 × 采购预算比例 − 头程 − FBA 配送费 − 关税) 折人民币",
                &ceiling,
                Currency::Cny,
            )?,
        })
    }

    fn cell(&self, channel: &str, season: Season, detail: &mut Detail) -> Result<Cost, CoreError> {
        let start = detail.lines.len();
        let calc = self.calculate(channel, season, season, self.params, detail);
        if let Err(error) = &calc {
            // 不保留半算出的数字；无效报价不能被当成有效参数写入计算记录。
            detail.lines.truncate(start);
            let label = if matches!(error, CoreError::ExpiredParam { .. }) {
                "已过期"
            } else {
                "不可计价"
            };
            detail.line(format!("{label}，{error}"), &Figure::input(0), "可用=1");
        }
        for line in &mut detail.lines[start..] {
            line.item = format!("{channel}/{}/{}", season.key(), line.item);
        }
        calc
    }
}

/// 公共输入或快照错误直接返回。每个渠道、时段单独保留失败，避免坏报价遮住有效结果。
pub fn cost_matrix(
    input: &CostInput,
    params: &ParamSnapshot,
) -> Result<Calculation<CostMatrix>, CoreError> {
    if input.ship_on != params.as_of() {
        return Err(invalid("ship_on", "参数快照日期必须与计划发货日期一致"));
    }
    validate(input)?;
    let (planned_season, season_ref): (Season, _) = table(params, "cost_rule", "season")?;
    let mut detail = Detail::new(params)?;
    detail.line(
        "计划发货日是否为旺季",
        &Figure::sourced(u32::from(planned_season == Season::Peak), &season_ref),
        "是=1",
    );
    let (plan, warnings) = Plan::new(input, params, &mut detail)?;
    let rows = input
        .channels
        .iter()
        .map(|channel| ChannelCosts {
            channel: channel.clone(),
            off_peak: plan.cell(channel, Season::OffPeak, &mut detail),
            peak: plan.cell(channel, Season::Peak, &mut detail),
        })
        .collect();
    Ok(Calculation {
        result: CostMatrix {
            planned_season,
            rows,
            warnings,
        },
        breakdown: Breakdown {
            as_of: params.as_of(),
            lines: detail.lines,
        },
    })
}

/// 一批货的成本。后续批次在下单日之后才发，报价和规则仍取下单日的快照。
pub fn batch_cost(
    input: &CostInput,
    channel: &str,
    freight: Season,
    sale: Season,
    params: &ParamSnapshot,
) -> Result<Calculation<Cost>, CoreError> {
    let mut detail = Detail::new(params)?;
    let result = price_batch(input, channel, freight, sale, params, params, &mut detail)?;
    Ok(Calculation {
        result,
        breakdown: Breakdown {
            as_of: params.as_of(),
            lines: detail.lines,
        },
    })
}

/// 报价取自 `quotes`，可以是发货日有效的另一段；其余参数取自 `params`。
pub(crate) fn price_batch(
    input: &CostInput,
    channel: &str,
    freight: Season,
    sale: Season,
    quotes: &ParamSnapshot,
    params: &ParamSnapshot,
    detail: &mut Detail,
) -> Result<Cost, CoreError> {
    if input.ship_on < params.as_of() {
        return Err(invalid("ship_on", "发货日期不能早于参数快照日期"));
    }
    validate(input)?;
    let (plan, _) = Plan::new(input, params, detail)?;
    plan.calculate(channel, freight, sale, quotes, detail)
}

#[derive(Debug, Clone, Copy)]
pub enum EventKind {
    InboundDefect,
    Removal,
    Disposal,
}

#[derive(Debug, Clone, Copy)]
pub struct InventoryEvent {
    pub kind: EventKind,
    pub dimensions: Dimensions,
    pub weight: Weight,
    pub units: u32,
}

/// 入库缺陷、移除和弃置只按实际发生件数试算，使用事件日期的快照，不加入常规单件成本。
pub fn event_fee(
    event: &InventoryEvent,
    params: &ParamSnapshot,
) -> Result<Calculation<Money>, CoreError> {
    if event.units == 0 {
        return Err(invalid("units", "计费件数必须为正"));
    }
    let mut detail = Detail::new(params)?;
    let package = fba::classify(event.dimensions, event.weight, params, &mut detail)?;
    let (kind, label) = match event.kind {
        EventKind::InboundDefect => ("defect", "入库缺陷费"),
        EventKind::Removal => ("removal", "移除费"),
        EventKind::Disposal => ("disposal", "弃置费"),
    };
    let rate = fba::weight_fee(&package, "fba_event", kind, params)?;
    let total = rate.times(&Figure::input(event.units))?;
    detail.line(format!("单件{label} = 尺寸与计费重查档"), &rate, "USD");
    let result = detail.money(
        &format!("{label} = 单件费 × {} 件", event.units),
        &total,
        Currency::Usd,
    )?;
    Ok(Calculation {
        result,
        breakdown: Breakdown {
            as_of: params.as_of(),
            lines: detail.lines,
        },
    })
}

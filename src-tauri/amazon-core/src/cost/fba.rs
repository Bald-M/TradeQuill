use std::collections::BTreeSet;

use rust_decimal::Decimal;
use serde::Deserialize;

use crate::{
    units::{cm3_per_in3, CM_PER_INCH, FBA_DIM_DIVISOR_IN3_PER_LB, IN3_PER_FT3},
    Dimensions, ParamRef, ParamSnapshot, Weight,
};

use super::{detail::*, CostInput, Inventory, Product, Season};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tier {
    name: String,
    storage_class: String,
    max_in: [Rate; 3],
    max_lb: Rate,
    max_length_girth_in: Option<Rate>,
    actual_only: bool,
    min_width_height_in: Option<Rate>,
}

pub(super) struct Package {
    pub tier: String,
    pub storage_class: String,
    pub weight: Figure,
    pub volume_ft3: Decimal,
}

pub(super) fn classify(
    dims: Dimensions,
    weight: Weight,
    params: &ParamSnapshot,
    detail: &mut Detail,
) -> Result<Package> {
    let (tiers, source): (Vec<Tier>, _) = table(params, "fba_size", "us")?;
    let mut names = BTreeSet::new();
    for (i, tier) in tiers.iter().enumerate() {
        let shadowed = tiers[..i].iter().any(|prev| {
            prev.max_lb >= tier.max_lb
                && prev.max_in.iter().zip(tier.max_in).all(|(a, b)| *a >= b)
                && prev
                    .max_length_girth_in
                    .is_none_or(|a| tier.max_length_girth_in.is_some_and(|b| a >= b))
        });
        if tier.name.trim().is_empty()
            || tier.name.contains('/')
            || !names.insert(&tier.name)
            || tier.storage_class.trim().is_empty()
            || tier.max_in[2].0.is_zero()
            || !tier.max_in.is_sorted_by(|a, b| a >= b)
            || tier.max_lb.0.is_zero()
            || tier.max_length_girth_in.is_some_and(|n| n.0.is_zero())
            || shadowed
        {
            return Err(bad(
                &source,
                "尺寸档须有唯一名称、仓储类型、降序三边和正上限，较小档须在前",
            ));
        }
    }
    let mut sides = [dims.length.cm(), dims.width.cm(), dims.height.cm()];
    sides.sort_unstable_by(|a, b| b.cmp(a));
    let [long, mid, short] = sides;
    if short <= Decimal::ZERO || weight.g() <= Decimal::ZERO {
        return Err(invalid("product", "单件长宽高和重量必须为正"));
    }
    let length_girth = checked(long.checked_add(checked(
        checked(mid.checked_add(short))?.checked_mul(Decimal::TWO),
    )?))?;
    let volume = checked(checked(long.checked_mul(mid))?.checked_mul(short))?;
    let actual = weight.pounds();
    detail.line(
        "单件实重 = 重量(g) ÷ 每磅克数",
        &Figure::input(actual),
        "lb",
    );
    let volume_ft3 = volume / (cm3_per_in3() * IN3_PER_FT3);
    detail.line(
        "单件体积 = 长 × 宽 × 高(in) ÷ 每立方英尺立方英寸数",
        &Figure::input(volume_ft3),
        "ft³",
    );
    // 用 cm 比较边长并做宽高保底，体积一次换算到磅，避免续重边界被向上多算一档。
    let cm = |inches: Rate| checked(inches.0.checked_mul(CM_PER_INCH));
    for tier in tiers {
        let [max_long, max_mid, max_short] = tier.max_in.map(cm);
        if long > max_long?
            || mid > max_mid?
            || short > max_short?
            || tier
                .max_length_girth_in
                .map(cm)
                .transpose()?
                .is_some_and(|n| length_girth > n)
        {
            continue;
        }
        let min_in = tier.min_width_height_in.unwrap_or(Rate(Decimal::ZERO));
        let min = cm(min_in)?;
        let dim = checked(checked(long.checked_mul(mid.max(min)))?.checked_mul(short.max(min)))?
            / (cm3_per_in3() * FBA_DIM_DIVISOR_IN3_PER_LB);
        let weight = if tier.actual_only {
            actual
        } else {
            actual.max(dim)
        };
        if weight <= tier.max_lb.0 {
            let weight = Figure::sourced(weight, &source);
            let min = min_in.0;
            detail.line(
                format!(
                    "FBA 体积重 = 长 × max(宽, {min}) × max(高, {min})(in) ÷ {FBA_DIM_DIVISOR_IN3_PER_LB}"
                ),
                &Figure::sourced(dim, &source),
                "lb",
            );
            let rule = if tier.actual_only {
                "实重"
            } else {
                "max(实重, 体积重)"
            };
            detail.line(
                format!("FBA 计费重（{}） = {rule}", tier.name),
                &weight,
                "lb",
            );
            return Ok(Package {
                tier: tier.name,
                storage_class: tier.storage_class,
                weight,
                volume_ft3,
            });
        }
    }
    Err(bad(&source, "没有匹配单件尺寸和重量的分段"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Band {
    max_lb: Rate,
    low_usd: Rate,
    regular_usd: Rate,
    high_usd: Rate,
    step: Option<Step>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    above_lb: Rate,
    every_lb: Rate,
    usd: Rate,
}

pub(super) fn validate_delivery(
    value: &serde_json::Value,
) -> std::result::Result<(), &'static str> {
    let bands = Vec::<Band>::deserialize(value)
        .map_err(|_| "请检查配送重量档、三档美元单价和续重费，均须为非负十进制文本。")?;
    if bands.is_empty() || bands.len() > 500 {
        return Err("请填写 1–500 个配送重量档。");
    }
    validate_bands(&bands)
}

fn validate_bands(bands: &[Band]) -> std::result::Result<(), &'static str> {
    if !ascending(bands, |b| b.max_lb)
        || bands.iter().any(|b| {
            b.max_lb.0.is_zero()
                || b.step
                    .as_ref()
                    .is_some_and(|s| s.every_lb.0.is_zero() || s.above_lb >= b.max_lb)
        })
    {
        return Err("配送重量档须严格递增，续重起点须低于上限且步长为正");
    }
    Ok(())
}

pub(super) struct Fees {
    pub low_price: bool,
    pub base: Figure,
    pub fuel: Figure,
}

pub(super) fn fees(
    product: &Product,
    package: &Package,
    season: Season,
    params: &ParamSnapshot,
    detail: &mut Detail,
) -> Result<Fees> {
    let key = format!(
        "{}/{}/{}_usd",
        product.fee_group,
        package.tier,
        season.key()
    );
    let (bands, source): (Vec<Band>, ParamRef) = table(params, "fba_fulfillment_fee", &key)?;
    validate_bands(&bands).map_err(|reason| bad(&source, reason))?;
    let band = bands
        .iter()
        .find(|b| package.weight.value <= b.max_lb.0)
        .ok_or_else(|| bad(&source, "没有覆盖计费重的配送费档"))?;
    let low = rule(params, "low_price_below_usd")?;
    let high = rule(params, "high_price_above_usd")?;
    if low.value.is_zero() || low.value > high.value {
        return Err(bad(&low.refs[0], "低价门槛应为正且不超过高价门槛"));
    }
    let low_price = product.price.amount < low.value;
    let (price_band, rate) = if low_price {
        ("低价", band.low_usd)
    } else if product.price.amount > high.value {
        ("高价", band.high_usd)
    } else {
        ("常规", band.regular_usd)
    };
    let mut base = Figure::sourced(rate.0, &source)
        .with(&package.weight.refs)
        .with(&low.refs);
    if !low_price {
        base = base.with(&high.refs);
    }
    detail.line(
        format!("{price_band}档基础费（≤ {} lb）", band.max_lb.0),
        &base,
        "USD",
    );
    if let Some(step) = &band.step {
        let extra = (package.weight.value - step.above_lb.0).max(Decimal::ZERO);
        let steps = checked(extra.checked_div(step.every_lb.0))?.ceil();
        let count = Figure::sourced(steps, &source).with(&package.weight.refs);
        detail.line(
            format!(
                "续重档数 = ceil(max(计费重 − {}, 0) ÷ {})",
                step.above_lb.0, step.every_lb.0
            ),
            &count,
            "档",
        );
        base = base.plus(&count.times(&Figure::sourced(step.usd.0, &source))?)?;
    }
    let rate = fraction(params, "cost_rule", "fuel_rate")?;
    detail.line("燃油附加费率（0 表示关闭）", &rate, "比例");
    let fuel = base.times(&rate)?;
    Ok(Fees {
        low_price,
        base,
        fuel,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WeightFee {
    max_lb: Rate,
    usd: Rate,
}

pub(super) fn weight_fee(
    package: &Package,
    name: &str,
    kind: &str,
    params: &ParamSnapshot,
) -> Result<Figure> {
    let key = format!("{}/{kind}_usd", package.tier);
    let (bands, source): (Vec<WeightFee>, _) = table(params, name, &key)?;
    if !ascending(&bands, |b| b.max_lb) || bands.iter().any(|b| b.max_lb.0.is_zero()) {
        return Err(bad(&source, "计费重量上限须为正且严格递增"));
    }
    let band = bands
        .iter()
        .find(|b| package.weight.value <= b.max_lb.0)
        .ok_or_else(|| bad(&source, "没有覆盖计费重的费用档"))?;
    Ok(Figure::sourced(band.usd.0, &source).with(&package.weight.refs))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LowInventory {
    exempt_days: u32,
    bands: Vec<SupplyBand>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SupplyBand {
    below_days: Rate,
    usd: Rate,
}

pub(super) fn low_inventory(
    input: &CostInput,
    units: u32,
    package: &Package,
    shipment: &super::freight::Shipment,
    params: &ParamSnapshot,
    detail: &mut Detail,
) -> Result<Figure> {
    let (policy, source): (LowInventory, _) =
        table(params, "low_inventory", &format!("{}_usd", package.tier))?;
    if !ascending(&policy.bands, |b| b.below_days)
        || policy.bands.iter().any(|b| b.below_days.0.is_zero())
    {
        return Err(bad(&source, "低库存供货天数上限须为正且严格递增"));
    }
    let seller = &input.seller;
    let arrival = shipment.freight.arrival_on;
    let seller_days = (arrival - seller.first_received_on.unwrap_or(arrival)).num_days();
    if seller_days < 0 {
        return Err(invalid(
            "first_received_on",
            "首件库存接收日不能晚于本批到仓日",
        ));
    }
    let supply = seller.supply_days_30.max(seller.supply_days_90);
    let remaining = if seller.professional {
        (i64::from(policy.exempt_days) - seller_days).max(0)
    } else {
        0
    };
    let units = Decimal::from(units);
    // 整批出库按到仓日加在库天数。逐日售罄从到仓日销售，豁免期内最多售出全部库存。
    let exempt = match &input.inventory {
        Inventory::HoldDays(days) if i64::from(*days) < remaining => units,
        Inventory::HoldDays(_) => Decimal::ZERO,
        Inventory::SellThrough => {
            (input.daily_sales.min(units) * Decimal::from(remaining)).min(units)
        }
        // 豁免期结束那天开始时还在库的才收费，已卖完则为 0。
        Inventory::Daily(levels) => {
            let left = usize::try_from(remaining).ok().and_then(|n| levels.get(n));
            units - left.copied().unwrap_or(Decimal::ZERO)
        }
    };
    let rate = policy
        .bands
        .iter()
        .find(|b| supply < b.below_days.0)
        .map_or(Decimal::ZERO, |b| b.usd.0);
    let count = Figure::sourced(units - exempt, &source)
        .with(&package.weight.refs)
        .with(&shipment.per_unit.refs);
    detail.line(
        format!("非豁免出库件数 = 总件数 − 到仓后前 {remaining} 天出库件数"),
        &count,
        "件",
    );
    detail.line(
        format!("低库存档单价 = 按 max(短期, 长期供货天数) = {supply} 天查档"),
        &Figure::sourced(rate, &source).with(&package.weight.refs),
        "USD/件",
    );
    count
        .times(&Figure::input(rate))?
        .divided_by(&Figure::input(units))
}

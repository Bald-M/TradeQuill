//! 头程按外箱计抛，整批选档、收附加费，再按装箱总件数分摊。
use chrono::Days;
use rust_decimal::Decimal;
use serde::Deserialize;

use crate::{units::CM3_PER_M3, Currency, ParamKey, ParamRef, ParamSnapshot};

use super::{detail::*, Billed, Carton, CostInput, Freight, Product, Season};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Limits {
    max_lb: Rate,
    max_units: u32,
    max_side_in: Rate,
}

pub(crate) fn check_cartons(
    cartons: &[Carton],
    params: &ParamSnapshot,
    detail: &mut Detail,
) -> Result<(u32, Vec<String>)> {
    let (limits, source): (Limits, _) = table(params, "cost_rule", "carton_limits")?;
    if limits.max_lb.0.is_zero() || limits.max_side_in.0.is_zero() || limits.max_units == 0 {
        return Err(bad(&source, "单箱限重、件数与最长边须为正"));
    }
    if cartons.is_empty() {
        return Err(invalid("cartons", "至少提供一箱货物"));
    }
    let mut warnings = Vec::new();
    let mut units = 0u32;
    for (index, carton) in cartons.iter().enumerate() {
        let dims = carton.dimensions;
        let sides = [dims.length, dims.width, dims.height];
        if carton.count == 0
            || carton.units == 0
            || sides.iter().any(|s| s.cm() <= Decimal::ZERO)
            || carton.gross_weight.g() <= Decimal::ZERO
        {
            return Err(invalid("cartons", "箱数、每箱件数、三边、毛重须为正"));
        }
        units = carton
            .units
            .checked_mul(carton.count)
            .and_then(|n| units.checked_add(n))
            .ok_or_else(|| invalid("cartons", "总件数过大"))?;
        for (label, actual, max, unit) in [
            ("毛重", carton.gross_weight.pounds(), limits.max_lb.0, "lb"),
            ("件数", carton.units.into(), limits.max_units.into(), "件"),
            (
                "最长边",
                dims.length.max(dims.width).max(dims.height).inches(),
                limits.max_side_in.0,
                "in",
            ),
        ] {
            let name = format!("第 {} 组单箱{label}", index + 1);
            detail.line(
                format!("{name}（上限 {max} {unit}）"),
                &Figure::sourced(actual, &source),
                unit,
            );
            if actual > max {
                warnings.push(format!("{name} {actual} {unit} 超出上限 {max} {unit}"));
            }
        }
    }
    detail.line("总件数 = Σ 箱数 × 每箱件数", &Figure::input(units), "件");
    Ok((units, warnings))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Billing {
    Kg { divisor_cm3: Rate },
    ActualKg,
    M3,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Band {
    from: Rate,
    rate: Rate,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Quote {
    billing: Billing,
    minimum: Rate,
    bands: Vec<Band>,
    currency: String,
    extra_flat: Rate,
    extra_per_carton: Rate,
    extra_rate: Rate,
    transit_days: u32,
    tax_included: bool,
}

pub(super) fn validate_quote(value: &serde_json::Value) -> std::result::Result<(), &'static str> {
    let q = Quote::deserialize(value)
        .map_err(|_| "请检查头程计费方式、非负十进制单价和附加费、时效及包税选项。")?;
    if !matches!(q.currency.as_str(), "USD" | "CNY") || q.transit_days == 0 || q.transit_days > 3650
    {
        return Err("币种须为 CNY 或 USD，时效须为 1–3650 整天。");
    }
    if matches!(q.billing, Billing::Kg { divisor_cm3 } if divisor_cm3.0.is_zero()) {
        return Err("体积重除数须为正。");
    }
    if q.bands.is_empty()
        || q.bands.len() > 100
        || !ascending(&q.bands, |b| b.from)
        || q.bands[0].from > q.minimum
        || q.bands.iter().any(|b| b.rate.0.is_zero())
    {
        return Err("请填写 1–100 个单价为正的递增档位，首档须覆盖最低计费量。");
    }
    Ok(())
}

fn quote(channel: &str, season: Season, params: &ParamSnapshot) -> Result<(Quote, ParamRef)> {
    table(
        params,
        "freight_quote",
        &format!("{channel}/{}", season.key()),
    )
}

/// 报价的时效。时效有误的报价不能拿来排期。
pub(crate) fn transit_days(
    channel: &str,
    season: Season,
    params: &ParamSnapshot,
) -> Result<(u32, ParamRef)> {
    let (q, source) = quote(channel, season, params)?;
    if !(1..=3650).contains(&q.transit_days) {
        return Err(bad(&source, "时效须为 1–3650 整天"));
    }
    Ok((q.transit_days, source))
}

/// 一批货在某张报价下的计费量和起运量，供检查使用。
pub(crate) struct Terms {
    /// 与起运量比较之前的计费量。
    pub measured: Decimal,
    pub minimum: Decimal,
    pub unit: &'static str,
    pub source: ParamRef,
}

pub(crate) fn terms(
    cartons: &[Carton],
    channel: &str,
    season: Season,
    quotes: &ParamSnapshot,
    params: &ParamSnapshot,
) -> Result<Terms> {
    let (q, source) = quote(channel, season, quotes)?;
    let (measured, _, unit) = measure(cartons, &q, &source, &mut Detail::quiet(params)?)?;
    Ok(Terms {
        measured,
        minimum: q.minimum.0,
        unit,
        source,
    })
}

/// 返回与起运量比较前后的计费量和单位。
fn measure(
    cartons: &[Carton],
    quote: &Quote,
    source: &ParamRef,
    detail: &mut Detail,
) -> Result<(Decimal, Figure, &'static str)> {
    // 同一张报价共用除数。先累计分子再换算，避免循环小数把整批计费量压到降价档以下。
    let (divisor, unit) = match quote.billing {
        Billing::ActualKg => (Decimal::ONE, "kg"),
        Billing::Kg { divisor_cm3 } if divisor_cm3.0.is_zero() => {
            return Err(bad(source, "体积重除数必须为正"));
        }
        Billing::Kg { divisor_cm3 } => (divisor_cm3.0, "kg"),
        Billing::M3 => (CM3_PER_M3, "m³"),
    };
    let mut numerator = Decimal::ZERO;
    for (index, carton) in cartons.iter().enumerate() {
        let dims = carton.dimensions;
        let volume = || {
            checked(
                checked(dims.length.cm().checked_mul(dims.width.cm()))?
                    .checked_mul(dims.height.cm()),
            )
        };
        let actual = carton.gross_weight.kg();
        let (scaled, formula) = match quote.billing {
            Billing::ActualKg => (actual, "实重（不计抛）".to_string()),
            Billing::Kg { .. } => (
                checked(actual.checked_mul(divisor))?.max(volume()?),
                format!("max({actual}, 外箱体积(cm³) ÷ {divisor})"),
            ),
            Billing::M3 => (volume()?, "外箱体积(cm³) ÷ 每立方米立方厘米数".into()),
        };
        let batch = checked(scaled.checked_mul(carton.count.into()))?;
        numerator = checked(numerator.checked_add(batch))?;
        detail.line(
            format!(
                "第 {} 组计费量 = {formula} × {} 箱",
                index + 1,
                carton.count
            ),
            &Figure::sourced(checked(batch.checked_div(divisor))?, source),
            unit,
        );
    }
    let sum = checked(numerator.checked_div(divisor))?;
    let billed = Figure::sourced(sum.max(quote.minimum.0), source);
    detail.line(
        format!("整批计费量 = max({sum}, 起运量 {})", quote.minimum.0),
        &billed,
        unit,
    );
    Ok((sum, billed, unit))
}

pub(super) struct Shipment {
    pub freight: Freight,
    pub per_unit: Figure,
    pub duty: Figure,
}

/// 报价取自 `quotes`，税率等其余参数取自 `params`。
pub(super) fn ship(
    input: &CostInput,
    units: u32,
    channel: &str,
    season: Season,
    quotes: &ParamSnapshot,
    params: &ParamSnapshot,
    detail: &mut Detail,
) -> Result<Shipment> {
    let (q, source) = quote(channel, season, quotes)?;
    let currency = match q.currency.as_str() {
        "CNY" => Currency::Cny,
        "USD" => Currency::Usd,
        _ => return Err(bad(&source, "头程报价币种须为 CNY 或 USD")),
    };
    let (_, billed, _) = measure(&input.cartons, &q, &source, detail)?;
    if !ascending(&q.bands, |b| b.from) {
        return Err(bad(&source, "头程档位起点须严格递增"));
    }
    let band = q
        .bands
        .iter()
        .rev()
        .find(|b| billed.value >= b.from.0)
        .ok_or_else(|| bad(&source, "没有覆盖计费量的头程报价档"))?;
    let price = Figure::sourced(band.rate.0, &source);
    // 各箱至少一件，箱数之和不超过已校验的总件数。
    let boxes: u32 = input.cartons.iter().map(|carton| carton.count).sum();
    let extras = Figure::sourced(q.extra_per_carton.0, &source)
        .times(&Figure::input(boxes))?
        .plus(&Figure::sourced(q.extra_flat.0, &source))?;
    let total = billed
        .times(&price)?
        .times(&Figure::input(checked(
            Decimal::ONE.checked_add(q.extra_rate.0),
        )?))?
        .plus(&extras)?;
    let per_unit = total.divided_by(&Figure::input(units))?;
    let arrival_on = input
        .ship_on
        .checked_add_days(Days::new(u64::from(q.transit_days)))
        .ok_or_else(|| bad(&source, "到仓日期超出可用范围"))?;
    detail.line(
        format!("到仓日 {arrival_on} = 计划发货日 + 报价时效"),
        &Figure::sourced(q.transit_days, &source),
        "天",
    );
    let freight = Freight {
        billable: match q.billing {
            Billing::M3 => Billed::M3(billed.value),
            _ => Billed::Kg(billed.value),
        },
        total: detail.money(
            &format!(
                "头程总额 = 计费量 × {}（{} 起）× (1 + {}) + {} × {boxes} 箱 + {}",
                price.value, band.from.0, q.extra_rate.0, q.extra_per_carton.0, q.extra_flat.0
            ),
            &total,
            currency,
        )?,
        per_unit: detail.money("单件头程 = 头程总额 ÷ 总件数", &per_unit, currency)?,
        transit_days: q.transit_days,
        arrival_on,
    };
    let duty = if q.tax_included {
        Figure::sourced(Decimal::ZERO, &source)
    } else {
        duty(&input.product, params, detail)?.with(&billed.refs)
    };
    Ok(Shipment {
        freight,
        per_unit,
        duty,
    })
}

fn duty(product: &Product, params: &ParamSnapshot, detail: &mut Detail) -> Result<Figure> {
    let declaration = product
        .customs
        .as_ref()
        .filter(|d| !d.hts.trim().is_empty() && d.value.amount > Decimal::ZERO)
        .ok_or_else(|| invalid("customs", "不包税渠道须提供 HTS 编码和正的单件申报货值"))?;
    let rate = number(params, ParamKey::new("duty_rate", &declaration.hts))?;
    detail.line("HTS 综合税率（含附加关税）", &rate, "比例");
    let mut value = Figure::input(declaration.value.amount);
    if declaration.value.currency == Currency::Cny {
        value = value.divided_by(&detail.fx)?;
    }
    value.times(&rate)
}

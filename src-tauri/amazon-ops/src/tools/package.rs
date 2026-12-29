//! 卖家精灵列表只用带包装的字段。商品本身的尺寸和重量不能替代发货数据。
use super::submit::{decimal, text, Fields};
use amazon_core::{Length, Weight};
use rust_decimal::Decimal;

fn positive(s: &str) -> Option<Decimal> {
    decimal(s.trim())
        .ok()
        .filter(|v| *v > Decimal::ZERO && *v <= Decimal::from(1_000_000_000))
}

fn grams(s: &str) -> Option<Decimal> {
    let (n, unit) = s.trim().rsplit_once(' ')?;
    let n = positive(n)?;
    Some(
        match unit {
            "pounds" | "pound" | "lb" => Weight::from_pounds(n),
            "ounces" | "ounce" | "oz" => Weight::from_ounces(n),
            "kg" | "kilograms" => Weight::from_kg(n),
            "g" | "grams" => Weight::from_g(n),
            _ => return None,
        }
        .g(),
    )
}

fn sides(s: &str) -> Option<[Decimal; 3]> {
    let (sizes, unit) = s.trim().rsplit_once(' ')?;
    let mut parts = sizes.split('x');
    let mut sides = [Decimal::ZERO; 3];
    for side in &mut sides {
        let n = positive(parts.next()?)?;
        *side = match unit {
            "inches" | "in" => Length::from_inches(n).cm(),
            "centimeters" | "cm" => n,
            _ => return None,
        };
    }
    parts.next().is_none().then_some(sides)
}

pub(super) fn measurements(item: &Fields<'_>) -> Vec<(&'static str, &'static str, Decimal)> {
    let mut metrics = Vec::new();
    if let Some(g) = text(item, "pkgWeight").and_then(|s| grams(&s)) {
        metrics.push(("weight", "g", g.normalize()));
    }
    if let Some(dims) = text(item, "pkgDimensions").and_then(|s| sides(&s)) {
        for (name, cm) in ["length", "width", "height"].into_iter().zip(dims) {
            metrics.push((name, "cm", cm.normalize()));
        }
    }
    metrics
}
